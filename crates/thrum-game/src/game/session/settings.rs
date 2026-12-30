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
    reply: Option<u64>,
    group: Shared,
    fields: Vec<(String, SettingValue)>,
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
        let mut current = batch
            .iter()
            .rev()
            .filter_map(Sample::admitted_shared_setting)
            .find(|value| value.id() == self.group.kind)
            .cloned();
        for (field, value) in &self.fields {
            current = Some((self.group.edit)(world, current.as_slice(), field, *value)?);
        }
        let value = current.expect("one field starts a setting request");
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
    /// One pending value per screen field. Keep the screen ahead of tool
    /// requests, as before, and use one wire slot per group on this tick.
    pub(in crate::game) fn screen(&mut self, group: Shared, key: &str, value: SettingValue) {
        let first_tool = self
            .waiting
            .iter()
            .take_while(|r| r.reply.is_none())
            .count();
        if let Some(request) = self
            .waiting
            .iter_mut()
            .take(first_tool)
            .find(|r| r.group.kind == group.kind)
        {
            if let Some((_, last)) = request.fields.iter_mut().find(|(name, _)| name == key) {
                *last = value;
            } else {
                request.fields.push((key.to_owned(), value));
            }
            return;
        }
        self.waiting.insert(
            first_tool,
            Request {
                reply: None,
                group,
                fields: vec![(key.to_owned(), value)],
            },
        );
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn queue(
        &mut self,
        group: Shared,
        field: &str,
        value: SettingValue,
        reply: u64,
    ) {
        self.waiting.push_back(Request {
            reply: Some(reply),
            group,
            fields: vec![(field.to_owned(), value)],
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
    ) -> Vec<(Option<u64>, Error)> {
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
                        reply: request.reply,
                    });
                }
                Err(why) => refused.push((request.reply, why)),
            }
        }
        refused
    }

    pub(in crate::game) fn answer(&mut self) -> Option<u64> {
        self.sent.pop_front()?.reply
    }

    #[cfg(any(feature = "dev", thrum_play))]
    pub(in crate::game) fn abandon(&mut self) -> impl Iterator<Item = u64> {
        self.sent
            .drain(..)
            .filter_map(|sent| sent.reply)
            .chain(self.waiting.drain(..).filter_map(|request| request.reply))
    }
}
