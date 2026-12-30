//! A setting request names one field. A match action carries its whole
//! group. Decide what the other fields mean as late as the wire permits.
use std::{any::TypeId, collections::VecDeque};

use crate::{
    Error, Result,
    input::frame::session::Sample,
    runtime::Resources,
    settings::{SettingValue, Shared},
};

struct Request {
    reply: u64,
    group: Shared,
    field: String,
    value: SettingValue,
}

struct Sent {
    group: TypeId,
    // A player's own screen sends the same actions without a tool reply.
    reply: Option<u64>,
}

#[derive(Default)]
pub(in crate::game) struct MatchSettings {
    waiting: VecDeque<Request>,
    sent: VecDeque<Sent>,
}

impl Request {
    fn sample(&self, world: &Resources, declared: &[Shared], batch: &[Sample]) -> Result<Sample> {
        // Earlier actions in this batch already have a definitive order.
        let prior = batch
            .iter()
            .rev()
            .filter_map(Sample::admitted_shared_setting)
            .find(|value| value.id() == self.group.kind)
            .map_or(&[][..], std::slice::from_ref);
        let value = (self.group.edit)(world, prior, &self.field, self.value)?;
        Sample::shared_setting(value.as_ref(), declared.iter().map(|entry| entry.name)).ok_or_else(
            || {
                Error::invalid(
                    self.group.name,
                    "this shared setting cannot fit in a match action",
                )
            },
        )
    }
}

impl MatchSettings {
    pub(in crate::game) fn queue(
        &mut self,
        group: Shared,
        field: &str,
        value: SettingValue,
        reply: u64,
    ) {
        self.waiting.push_back(Request {
            reply,
            group,
            field: field.to_owned(),
            value,
        });
    }

    /// The batch starts with the player's own orders. Record their place
    /// in the reply sequence even when a tool made no requests.
    pub(in crate::game) fn stage(
        &mut self,
        world: &Resources,
        declared: &[Shared],
        batch: &mut Vec<Sample>,
        limit: usize,
    ) -> Vec<(u64, Result)> {
        let previous = self.sent.len();
        self.sent.extend(
            batch
                .iter()
                .filter_map(Sample::admitted_shared_setting)
                .map(|value| Sent {
                    group: value.id(),
                    reply: None,
                }),
        );
        let mut refused = Vec::new();
        while batch.len() < limit {
            // An earlier batch may yet be refused. Wait for its decision
            // before copying any of its group into the next whole value.
            let Some(request) = self.waiting.pop_front_if(|request| {
                !self
                    .sent
                    .iter()
                    .take(previous)
                    .any(|sent| sent.group == request.group.kind)
            }) else {
                break;
            };
            match request.sample(world, declared, batch) {
                Ok(sample) => {
                    batch.push(sample);
                    self.sent.push_back(Sent {
                        group: request.group.kind,
                        reply: Some(request.reply),
                    });
                }
                Err(why) => refused.push((request.reply, Err(why))),
            }
        }
        refused
    }

    pub(in crate::game) fn answer(&mut self) -> Option<u64> {
        self.sent.pop_front()?.reply
    }

    pub(in crate::game) fn abandon(&mut self) -> impl Iterator<Item = u64> {
        self.sent
            .drain(..)
            .filter_map(|sent| sent.reply)
            .chain(self.waiting.drain(..).map(|request| request.reply))
    }
}
