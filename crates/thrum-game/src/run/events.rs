//! Typed tick events and the ranges that answer an action immediately.
use crate::Event;
#[cfg(feature = "multiplayer")]
use crate::{Entity, data::DataWriter};
use std::any::{Any, TypeId};
#[cfg(feature = "multiplayer")]
use thrum_core::profile::Digest;

/// Which intervals within this tick answer a press or a command.
pub(crate) type Answer = (TypeId, std::ops::Range<usize>);

trait EventsBuffer: Send + Sync {
    #[cfg(feature = "dev")]
    fn read_new(
        &self,
        from: usize,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<serde_json::Value>;
    #[cfg(feature = "sound")]
    fn name(&self) -> &'static str;
    fn len(&self) -> usize;
    fn clear(&mut self);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn append(&mut self, other: &mut dyn EventsBuffer);
    fn copy_from(&mut self, other: &dyn EventsBuffer, skip: usize);
    fn select(&self, keep: &mut dyn FnMut(usize) -> bool) -> Box<dyn EventsBuffer>;
    #[cfg(feature = "multiplayer")]
    fn mark(&self, index: usize, who: &dyn Fn(Entity) -> u128) -> u64;
    fn clone_box(&self, skip: usize) -> Box<dyn EventsBuffer>;
}

impl<E: Event> EventsBuffer for Vec<E> {
    #[cfg(feature = "dev")]
    fn read_new(
        &self,
        from: usize,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<serde_json::Value> {
        self.iter()
            .skip(from)
            .map(|event| event.dev_read_in(layers))
            .collect()
    }
    #[cfg(feature = "sound")]
    fn name(&self) -> &'static str {
        crate::names::registered::<E>()
    }
    fn len(&self) -> usize {
        self.len()
    }
    fn clear(&mut self) {
        self.clear();
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn copy_from(&mut self, other: &dyn EventsBuffer, skip: usize) {
        let events = other
            .as_any()
            .downcast_ref::<Self>()
            .expect("same event type");
        events[skip..].clone_into(self);
    }
    fn select(&self, keep: &mut dyn FnMut(usize) -> bool) -> Box<dyn EventsBuffer> {
        Box::new(
            self.iter()
                .enumerate()
                .filter(|(index, _)| keep(*index))
                .map(|(_, event)| event.clone())
                .collect::<Vec<_>>(),
        )
    }
    #[cfg(feature = "multiplayer")]
    fn mark(&self, index: usize, who: &dyn Fn(Entity) -> u128) -> u64 {
        let mut digest = Digest::default();
        let mut writer = DataWriter::new(&mut digest);
        writer.who = Some(who);
        self[index].write(&mut writer);
        digest.finish()
    }
    fn clone_box(&self, skip: usize) -> Box<dyn EventsBuffer> {
        Box::new(self[skip..].to_vec())
    }
    fn append(&mut self, other: &mut dyn EventsBuffer) {
        self.append(
            other
                .as_any_mut()
                .downcast_mut::<Self>()
                .expect("same event type"),
        );
    }
}

#[derive(Default)]
pub(crate) struct EventBuffers(Vec<(TypeId, Box<dyn EventsBuffer>)>);

impl EventBuffers {
    #[cfg(feature = "dev")]
    pub(crate) fn emitted(
        &self,
        kind: TypeId,
        from: usize,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<serde_json::Value> {
        self.0
            .iter()
            .find(|(id, _)| *id == kind)
            .map_or_else(Vec::new, |(_, e)| e.read_new(from, layers))
    }
    /// The events to keep, asked of each by its type and its place in that type's buffer.
    pub(crate) fn select(&self, mut keep: impl FnMut(TypeId, usize) -> bool) -> Self {
        Self(
            self.0
                .iter()
                .map(|(kind, events)| (*kind, events.select(&mut |index| keep(*kind, index))))
                .collect(),
        )
    }

    /// Who and what one event is of, without its measures: where, how fast, how much. `who` says what an entity in it
    /// is called.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn mark(&self, kind: TypeId, index: usize, who: &dyn Fn(Entity) -> u128) -> u64 {
        let events = self.0.iter().find(|(id, _)| *id == kind);
        events.map_or(0, |(_, events)| events.mark(index, who))
    }

    pub(crate) fn lengths(&self) -> impl Iterator<Item = (TypeId, usize)> + '_ {
        self.0.iter().map(|(kind, events)| (*kind, events.len()))
    }

    /// Each type that has a buffer, its name and how many events are in it.
    #[cfg(feature = "sound")]
    pub(crate) fn named(&self) -> impl Iterator<Item = (TypeId, &'static str, usize)> + '_ {
        let all = self.0.iter();
        all.map(|(kind, events)| (*kind, events.name(), events.len()))
    }

    pub(crate) fn copy_events(&mut self, source: &Self, skip: impl Fn(TypeId) -> usize) {
        for (kind, target) in &mut self.0 {
            if let Some((_, events)) = source.0.iter().find(|(source, _)| source == kind) {
                target.copy_from(events.as_ref(), skip(*kind));
            } else {
                target.clear();
            }
        }
        for (kind, events) in &source.0 {
            let skip = skip(*kind);
            if events.len() > skip && !self.0.iter().any(|(target, _)| target == kind) {
                self.0.push((*kind, events.clone_box(skip)));
            }
        }
    }

    pub(crate) fn read<E: Event>(&self) -> &[E] {
        self.0
            .iter()
            .find(|(id, _)| *id == TypeId::of::<E>())
            .and_then(|(_, events)| events.as_any().downcast_ref::<Vec<E>>())
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn extend<E: Event>(&mut self, events: impl Iterator<Item = E>) {
        let id = TypeId::of::<E>();
        if let Some((_, buffer)) = self.0.iter_mut().find(|(known, _)| *known == id) {
            buffer
                .as_any_mut()
                .downcast_mut::<Vec<E>>()
                .expect("typed event buffer")
                .extend(events);
        } else {
            self.0.push((id, Box::new(events.collect::<Vec<E>>())));
        }
    }

    pub(crate) fn collect(&mut self, source: &mut Self) {
        let mut index = 0;
        while index < source.0.len() {
            let type_id = source.0[index].0;
            if let Some((_, buffer)) = self.0.iter_mut().find(|(id, _)| *id == type_id) {
                buffer.append(source.0[index].1.as_mut());
                index += 1;
            } else {
                self.0.push(source.0.swap_remove(index));
            }
        }
    }

    pub(crate) fn take<E: Event>(&mut self) -> Vec<E> {
        self.0
            .iter_mut()
            .find(|(id, _)| *id == TypeId::of::<E>())
            .and_then(|(_, buffer)| buffer.as_any_mut().downcast_mut::<Vec<E>>())
            .map_or_else(Vec::new, |buffer| {
                let mut events = Vec::with_capacity(buffer.len());
                events.append(buffer);
                events
            })
    }

    pub(crate) fn discard_prefix<E: Event>(&mut self, count: usize) {
        if count != 0
            && let Some(events) = self
                .0
                .iter_mut()
                .find_map(|(_, buffer)| buffer.as_any_mut().downcast_mut::<Vec<E>>())
        {
            events.drain(..count);
        }
    }

    pub(crate) fn clear(&mut self) {
        for (_, buffer) in &mut self.0 {
            buffer.clear();
        }
    }
}
