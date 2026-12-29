use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::{Arc, Mutex},
};

use thrum_core::{
    Handle, StableId,
    profile::{Digest, StateEncode},
    sim::{
        Edit, EditWriter, GameRuntime, HistoryError, HistoryGame, SystemId, TickGame, WorldRead,
    },
};

use crate::{
    Data, Entity, Error, Event, PhaseClock, Result, Tick,
    data::DataWriter,
    names::registered,
    player::{FIRST_SEATS, SEAT_COUNT},
    run::input::TickInputs,
    save::params::SaveRequest,
    time::PhaseTicks,
};

pub(crate) mod image;
mod leases;
#[cfg(test)]
mod resource_tests;

pub(crate) trait Value: Any + Send + Sync {
    fn id(&self) -> TypeId;
    fn describe(&self) -> String;
    #[cfg(feature = "dev")]
    fn read_fields(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue;
    #[cfg(feature = "dev")]
    fn shape(&self) -> crate::ids::FieldValue;
    #[cfg(feature = "dev")]
    fn read_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> Result<crate::ids::FieldValue>;
    #[cfg(feature = "dev")]
    fn edit_field(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result;
    fn spatial(&self) -> bool;
    fn schema(&self) -> u128;
    /// The identity a recording gives the value, which outlives an edited comment.
    fn saved(&self) -> u128;
    /// Stable declaration used by the world digest and schema order.
    fn name(&self) -> &'static str;
    /// Diagnostic spelling retained for tools and game messages.
    fn label(&self) -> &'static str;
    fn former_schema(&self) -> u128;
    fn any(&self) -> &dyn Any;
    fn any_mut(&mut self) -> &mut dyn Any;
    fn copy_box(&self) -> Box<dyn Value>;
    fn copy_arc(&self) -> ValueRef;
    fn tracks_players(&self) -> bool;
    fn read_image_value(
        &self,
        reader: &mut thrum_core::profile::StateReader<'_>,
        content: &crate::content::Catalog,
        owner: Option<String>,
    ) -> std::result::Result<ValueRef, thrum_core::profile::StateDecodeError>;
    fn copy_to(&self, target: &mut dyn Value);
    fn encode_value(&self, digest: &mut Digest<'_>);
    fn visit_content_ids(&self, visit: &mut dyn FnMut(TypeId, u128, Option<&str>));
    fn equals(&self, other: &dyn Value) -> bool;
    fn update_players(&mut self, players: crate::Players<'_>, new_tick: bool);
}

impl<T: Data> Value for T {
    fn id(&self) -> TypeId {
        TypeId::of::<T>()
    }
    fn describe(&self) -> String {
        format!("{self:?}")
    }
    #[cfg(feature = "dev")]
    fn read_fields(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
        self.dev_read_in(layers)
    }
    #[cfg(feature = "dev")]
    fn shape(&self) -> crate::ids::FieldValue {
        T::dev_shape()
    }
    #[cfg(feature = "dev")]
    fn read_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> Result<crate::ids::FieldValue> {
        self.dev_field(field, layers)
    }
    #[cfg(feature = "dev")]
    fn edit_field(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result {
        self.dev_edit(field, value, content)
    }
    fn spatial(&self) -> bool {
        T::SPATIAL
    }
    fn schema(&self) -> u128 {
        T::SCHEMA_ID
    }
    fn saved(&self) -> u128 {
        T::SAVED_ID
    }
    fn name(&self) -> &'static str {
        T::SCHEMA
    }
    fn former_schema(&self) -> u128 {
        T::FORMER_SCHEMA_ID
    }
    fn label(&self) -> &'static str {
        registered::<T>()
    }
    fn any(&self) -> &dyn Any {
        self
    }
    fn any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn copy_arc(&self) -> ValueRef {
        Arc::new(self.clone())
    }
    fn tracks_players(&self) -> bool {
        T::TRACKS_PLAYERS
    }
    fn copy_box(&self) -> Box<dyn Value> {
        Box::new(self.clone())
    }
    fn read_image_value(
        &self,
        reader: &mut thrum_core::profile::StateReader<'_>,
        content: &crate::content::Catalog,
        owner: Option<String>,
    ) -> std::result::Result<ValueRef, thrum_core::profile::StateDecodeError> {
        use thrum_core::profile::StateDecodeError;
        reader.charge_allocation(size_of::<T>())?;
        let value = T::read(&mut crate::data::DataReader::checking_for(
            reader, content, owner,
        ))
        .map_err(|_| StateDecodeError::Invalid)?;
        Ok(Arc::new(value))
    }
    fn copy_to(&self, target: &mut dyn Value) {
        target
            .any_mut()
            .downcast_mut::<T>()
            .expect("same resource type")
            .clone_from(self);
    }
    fn equals(&self, other: &dyn Value) -> bool {
        other
            .any()
            .downcast_ref::<T>()
            .is_some_and(|other| self.same_encoding(other))
    }
    fn update_players(&mut self, players: crate::Players<'_>, new_tick: bool) {
        Data::update_players(self, players, new_tick);
    }
    fn encode_value(&self, digest: &mut Digest<'_>) {
        self.write(&mut DataWriter::new(digest));
    }
    fn visit_content_ids(&self, visit: &mut dyn FnMut(TypeId, u128, Option<&str>)) {
        self.write(&mut DataWriter::visiting_content_ids(
            &mut Digest::default(),
            visit,
        ));
    }
}

impl StateEncode for dyn Value + '_ {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.encode_value(digest);
    }
}

pub(crate) fn check_value(value: &dyn Value) -> Result {
    if value.is_finite() {
        Ok(())
    } else {
        Err(Error::refused(
            "T0308",
            value.label(),
            "the value contains a non-finite Num",
            "Supply a finite world value.",
        ))
    }
}

pub(crate) type DecodeValue =
    fn(&[u8], &crate::content::Catalog) -> std::result::Result<ValueRef, String>;

pub(crate) type ValueRef = Arc<dyn Value>;

#[derive(Clone)]
pub(crate) struct SceneIntent {
    /// None for input already admitted on a recording's own timeline.
    pub(crate) from: Option<crate::Player>,
    pub(crate) target: ValueRef,
    pub(crate) restore: Option<SaveRequest>,
}

impl From<ValueRef> for SceneIntent {
    fn from(target: ValueRef) -> Self {
        Self {
            from: None,
            target,
            restore: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct SceneValues(HashMap<TypeId, SceneRing>);

#[derive(Default)]
struct SceneRing {
    entries: Vec<ValueRef>,
    next: usize,
}

impl SceneValues {
    pub(crate) fn store<T: Data>(&mut self, value: T) -> ValueRef {
        let pool = self.0.entry(TypeId::of::<T>()).or_default();
        for _ in 0..pool.entries.len() {
            let index = pool.next;
            pool.next = (index + 1) % pool.entries.len();
            let entry = &mut pool.entries[index];
            if let Some(stored) = Arc::get_mut(entry) {
                *stored
                    .any_mut()
                    .downcast_mut::<T>()
                    .expect("typed scene value pool") = value;
                return Arc::clone(entry);
            }
        }
        let value: ValueRef = Arc::new(value);
        pool.entries.push(Arc::clone(&value));
        value
    }
}

use slot::ResourceSlot;

/// A successful check certifies a particular immutable payload. Keep both
/// private so even image and history code must edit through this boundary.
mod slot {
    use super::{Data, Error, Resources, Result, Value, ValueRef, check_value, leases::Pool};
    use std::{any::TypeId, sync::Arc};
    pub(super) struct ResourceSlot {
        value: ValueRef,
        pub(super) local: bool,
        pub(super) active: bool,
        // True only for a complete payload checked after its final edit.
        // Copies can inherit this fact only by sharing that same immutable Arc.
        verified: bool,
        // History and readers carry the value alone. Only a writer needs a pool.
        pool: Option<Box<Pool<dyn Value>>>,
    }

    impl ResourceSlot {
        pub(super) fn value(&self) -> &ValueRef {
            &self.value
        }

        pub(super) fn verified(&self) -> bool {
            self.verified
        }

        pub(super) fn snapshot(&self) -> Self {
            Self {
                verified: self.verified,
                active: self.active,
                ..Self::shared(Arc::clone(&self.value), self.local)
            }
        }

        pub(super) fn shared(value: ValueRef, local: bool) -> Self {
            Self {
                value,
                local,
                active: true,
                verified: false,
                pool: None,
            }
        }

        pub(super) fn share(&mut self, source: &Self) {
            self.active = source.active;
            self.verified = source.verified;
            if Arc::ptr_eq(&self.value, &source.value) {
                return;
            }
            let old = std::mem::replace(&mut self.value, Arc::clone(&source.value));
            if let Some(pool) = &mut self.pool {
                pool.release(old);
            }
        }

        /// Take a private value, optionally overwriting it in the same copy.
        pub(super) fn edit(&mut self, replace: Option<&dyn Value>) -> &mut dyn Value {
            self.verified = false;
            // A weak observer can still access a sole strong owner's allocation.
            if Arc::get_mut(&mut self.value).is_some() {
                let value = Arc::get_mut(&mut self.value).expect("private value");
                if let Some(source) = replace {
                    source.copy_to(value);
                }
                return value;
            }
            let pool = self.pool.get_or_insert_with(Box::default);
            let source = replace.unwrap_or(self.value.as_ref());
            let fresh = if let Some(mut slot) = pool.retired() {
                source.copy_to(Arc::get_mut(&mut slot).expect("retired value"));
                slot
            } else {
                source.copy_arc()
            };
            pool.install(&mut self.value, fresh);
            Arc::get_mut(&mut self.value).expect("unpublished value")
        }

        /// Move an owned payload into the current slot or a free one. Return
        /// the previous payload so the next rule can reuse its buffers.
        pub(super) fn store<T: Data>(&mut self, value: T) -> Option<T> {
            fn exchange<T: Data>(place: &mut dyn Value, value: T) -> T {
                let target = place.any_mut().downcast_mut::<T>().expect("resource slot");
                std::mem::replace(target, value)
            }

            self.verified = false;
            if let Some(place) = Arc::get_mut(&mut self.value) {
                return Some(exchange(place, value));
            }
            let pool = self.pool.get_or_insert_with(Box::default);
            let (fresh, previous): (ValueRef, Option<T>) = if let Some(mut slot) = pool.retired() {
                let place = Arc::get_mut(&mut slot).expect("retired resource");
                let previous = exchange(place, value);
                (slot, Some(previous))
            } else {
                (Arc::new(value), None)
            };
            pool.install(&mut self.value, fresh);
            previous
        }
    }

    impl Resources {
        /// Validate the exact value being published. A refusal leaves the
        /// current value, including any outstanding snapshots, unchanged.
        pub(crate) fn commit_rule<T: Data>(&mut self, value: T) -> Result<Option<T>> {
            check_value(&value)?;
            let slot = self
                .0
                .iter_mut()
                .find(|slot| slot.active && slot.value.id() == TypeId::of::<T>())
                .ok_or_else(|| Error::invalid(value.label(), "resource is not active"))?;
            let previous = slot.store(value);
            slot.verified = true;
            Ok(previous)
        }
    }

    #[cfg(test)]
    mod pool_tests {
        impl super::ResourceSlot {
            pub(in super::super) fn retired_count(&self) -> Option<usize> {
                self.pool.as_ref().map(|pool| pool.len())
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Resources(Vec<ResourceSlot>, crate::ids::Epoch);

impl crate::ids::Epoch {
    pub(crate) fn schema(self, value: &dyn Value) -> u128 {
        match self {
            Self::Canonical => value.schema(),
            Self::Original => value.former_schema(),
        }
    }

    fn name(self, value: &dyn Value) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Canonical => std::borrow::Cow::Borrowed(value.name()),
            Self::Original => crate::names::presented(value.label()),
        }
    }
}

impl Clone for Resources {
    fn clone(&self) -> Self {
        let mut result = Self::default();
        result.clone_from(self);
        result
    }

    fn clone_from(&mut self, source: &Self) {
        if self.1 != source.1 {
            *self = Self::new(source.1);
        }
        // A running scene keeps its slot order. History copies and the
        // candidate take this linear path, even with inactive local slots.
        if self.0.len() == source.0.len()
            && self
                .0
                .iter()
                .zip(&source.0)
                .all(|(a, b)| a.local == b.local && a.value().id() == b.value().id())
        {
            for (slot, from) in self.0.iter_mut().zip(&source.0) {
                slot.share(from);
            }
            return;
        }
        for slot in &mut self.0 {
            slot.active = false;
        }
        for from in source.active() {
            if let Some(slot) = self
                .0
                .iter_mut()
                .find(|slot| slot.local == from.local && slot.value().id() == from.value().id())
            {
                slot.share(from);
            } else {
                self.0.push(from.snapshot());
            }
        }
        self.sort_slots();
    }
}

impl Resources {
    pub(crate) const fn new(epoch: crate::ids::Epoch) -> Self {
        Self(Vec::new(), epoch)
    }

    pub(crate) const fn epoch(&self) -> crate::ids::Epoch {
        self.1
    }

    pub(crate) fn update_players(&mut self, roster: &crate::player::Roster, new_tick: bool) {
        for slot in &mut self.0 {
            if slot.active && slot.value().tracks_players() {
                slot.edit(None)
                    .update_players(crate::Players(roster), new_tick);
            }
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&dyn Value, bool)> {
        self.active()
            .map(|slot| (slot.value().as_ref(), slot.local))
    }

    fn encode_pending(&self, digest: &mut Digest<'_>) {
        for slot in self.active().filter(|slot| !slot.verified()) {
            slot.value().encode_value(digest);
        }
    }

    fn active(&self) -> impl Iterator<Item = &ResourceSlot> {
        self.0.iter().filter(|slot| slot.active)
    }

    #[cfg(any(feature = "dev", feature = "multiplayer"))]
    pub(crate) fn value(&self, kind: TypeId) -> Option<&dyn Value> {
        self.active()
            .find(|slot| slot.value().id() == kind)
            .map(|slot| slot.value().as_ref())
    }

    pub(crate) fn get<T: Data>(&self) -> Option<&T> {
        self.active()
            .find_map(|slot| slot.value().any().downcast_ref())
    }

    pub(crate) fn shared<T: Data>(&self) -> Option<Arc<T>> {
        let slot = self
            .active()
            .find(|slot| slot.value().id() == TypeId::of::<T>())?;
        let any: Arc<dyn Any + Send + Sync> = Arc::<dyn Value>::clone(slot.value());
        any.downcast().ok()
    }

    pub(crate) fn get_mut<T: Data>(&mut self) -> Option<&mut T> {
        self.0
            .iter_mut()
            .find(|slot| slot.active && slot.value().id() == TypeId::of::<T>())
            .and_then(|slot| slot.edit(None).any_mut().downcast_mut())
    }

    pub(crate) fn replace<T: Data>(&mut self, value: T) {
        if let Some(slot) = self
            .0
            .iter_mut()
            .find(|slot| slot.active && slot.value().id() == TypeId::of::<T>())
        {
            drop(slot.store(value));
        }
    }

    pub(crate) fn update(&mut self, value: &dyn Value) -> Result {
        let slot = self
            .0
            .iter_mut()
            .find(|slot| slot.active && slot.value().id() == value.id())
            .ok_or_else(|| Error::invalid(value.label(), "resource is not active"))?;
        slot.edit(Some(value));
        Ok(())
    }

    pub(crate) fn install(&mut self, value: &dyn Value, local: bool) {
        if let Some(slot) = self
            .0
            .iter_mut()
            .find(|slot| slot.value().id() == value.id() && slot.local == local)
        {
            slot.edit(Some(value));
            slot.active = true;
        } else {
            self.0.push(ResourceSlot::shared(value.copy_arc(), local));
            self.sort_slots();
        }
    }

    fn sort_slots(&mut self) {
        let epoch = self.epoch();
        self.0.sort_unstable_by_key(|slot| {
            let value = slot.value().as_ref();
            (epoch.name(value), epoch.schema(value), !slot.local)
        });
    }

    pub(crate) fn types(&self) -> Vec<TypeId> {
        self.active().map(|slot| slot.value().id()).collect()
    }

    pub(crate) fn remove_scene(&mut self) {
        for slot in &mut self.0 {
            slot.active &= !slot.local;
        }
    }

    fn encode(&self, digest: &mut Digest<'_>) {
        (self.active().count() as u64).encode(digest);
        for slot in self.active() {
            let name = self.epoch().name(slot.value().as_ref());
            (name.len() as u64).encode(digest);
            digest.bytes(name.as_bytes());
            slot.local.encode(digest);
            slot.value().encode_value(digest);
        }
    }
}

impl PartialEq for Resources {
    fn eq(&self, other: &Self) -> bool {
        let mut other = other.active();
        self.active().all(|slot| {
            other.next().is_some_and(|rhs| {
                slot.local == rhs.local
                    && (Arc::ptr_eq(slot.value(), rhs.value())
                        || slot.value().equals(rhs.value().as_ref()))
            })
        }) && other.next().is_none()
    }
}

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
        registered::<E>()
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

#[derive(Clone)]
pub(crate) enum Transition {
    Scene(usize, ValueRef),
    Phase(usize),
}

impl PartialEq for Transition {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Scene(index, value), Self::Scene(rhs, other)) => {
                index == rhs && value.equals(other.as_ref())
            }
            (Self::Phase(index), Self::Phase(rhs)) => index == rhs,
            _ => false,
        }
    }
}

impl Transition {
    fn encode(&self, digest: &mut Digest<'_>) {
        match self {
            Self::Scene(index, value) => {
                0_u8.encode(digest);
                (*index as u64).encode(digest);
                value.encode_value(digest);
            }
            Self::Phase(index) => {
                1_u8.encode(digest);
                (*index as u64).encode(digest);
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct SceneValue(pub(crate) ValueRef);

impl PartialEq for SceneValue {
    fn eq(&self, other: &Self) -> bool {
        self.0.equals(other.0.as_ref())
    }
}

/// What one admitted pause request says: its sender's own part of the pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseAsk {
    /// The switch `Pause`, `TestGame::pause` and the dev link work.
    Switch(bool),
    /// The sender's pausing modal holds, or has let go.
    Hold(bool),
}

/// One pause request with the player it is admitted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PauseRequest {
    pub(crate) player: crate::Player,
    pub(crate) ask: PauseAsk,
}

impl PauseRequest {
    /// How a trace names this request.
    #[cfg_attr(
        not(all(
            feature = "dev",
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only input traces name requests")
    )]
    pub(crate) fn describe(self) -> String {
        let ask = match self.ask {
            PauseAsk::Switch(true) => "switch on",
            PauseAsk::Switch(false) => "switch off",
            PauseAsk::Hold(true) => "modal holds",
            PauseAsk::Hold(false) => "modal lets go",
        };
        format!("{ask} by player {}", self.player.index())
    }
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct PauseState {
    pub(crate) game_tick: u64,
    /// Who turned the switch on, while it is on.
    pub(crate) by: Option<crate::Player>,
    /// Each player whose pausing modal is open, in the order they took hold.
    pub(crate) holds: Vec<crate::Player>,
    pub(crate) waiting_joins: Vec<crate::Player>,
    /// The ticks still to stand still for a blow, after this one.
    pub(crate) still: u16,
    /// This tick stood still for a blow.
    pub(crate) stood: bool,
}

impl PauseState {
    /// Whether the rules wait in this tick, for a pause or for a blow.
    pub(crate) fn waits(&self) -> bool {
        self.on() || self.stood
    }

    /// Begin a tick that nobody paused: it stands still while any of a blow's ticks are left.
    pub(crate) fn begin_tick(&mut self) {
        self.stood = self.still > 0;
        self.still = self.still.saturating_sub(1);
    }

    /// Whether the switch is on or any player holds.
    pub(crate) fn on(&self) -> bool {
        self.by.is_some() || !self.holds.is_empty()
    }

    /// Who turned the switch on, or else the player whose modal has held longest.
    pub(crate) fn who(&self) -> Option<crate::Player> {
        self.by.or_else(|| self.holds.first().copied())
    }

    /// Who the screen sees holding the game. `tool` is where the game's own switch would be while
    /// a tool has the switch.
    pub(crate) fn shown(&self, tool: Option<bool>) -> Option<crate::Player> {
        match tool {
            None => self.who(),
            Some(true) => Some(crate::Player::FIRST),
            Some(false) => self.holds.first().copied(),
        }
    }

    /// Apply one admitted request to the record as it stands. A request that
    /// says what the record already says changes nothing.
    pub(crate) fn apply(&mut self, request: PauseRequest) {
        match request.ask {
            PauseAsk::Switch(true) => {
                self.by.get_or_insert(request.player);
            }
            PauseAsk::Switch(false) => self.by = None,
            PauseAsk::Hold(true) => {
                if !self.holds.contains(&request.player) {
                    self.holds.push(request.player);
                }
            }
            PauseAsk::Hold(false) => self.release(request.player),
        }
    }

    /// End a player's hold without its screen.
    pub(crate) fn release(&mut self, player: crate::Player) {
        self.holds.retain(|holder| *holder != player);
    }
}

/// One entry of the current scene and the clock of its active phase.
#[derive(Default, PartialEq)]
pub(crate) struct ScenePhaseState {
    pub(crate) scene: usize,
    pub(crate) scene_value: Option<SceneValue>,
    pub(crate) scene_entered: u64,
    pub(crate) scene_entry: u64,
    pub(crate) phase: Option<usize>,
    pub(crate) phase_clock: PhaseTicks,
}

/// Seat generations, sampled inputs and arrivals in admission order.
#[derive(Default, PartialEq)]
pub(crate) struct RosterState {
    pub(crate) roster: crate::player::Roster,
    pub(crate) input: crate::input::frame::Maps,
    pub(crate) away: crate::Away,
    pub(crate) entry_characters: Vec<crate::CharacterSpawned>,
}

/// The current parents and the interpolation boundary of the last commit.
#[derive(Default, PartialEq)]
pub(crate) struct TransformHierarchy {
    pub(crate) tree: Arc<crate::entity::family::Tree>,
    /// Parents on the page preceding the current interpolation boundary.
    pub(crate) tree_before: Option<Arc<crate::entity::family::Tree>>,
    pub(crate) cuts: crate::entity::family::PoseCuts,
}

/// The recipes that specify the level, their bound products and the air.
#[derive(Default, PartialEq)]
pub(crate) struct EnvironmentState {
    pub(crate) space_cell: Option<crate::CellSize>,
    pub(crate) level: Arc<crate::level::Recipe>,
    pub(crate) level_built: crate::level::Derived,
    pub(crate) space3d: bool,
    #[cfg(not(thrum_flat))]
    pub(crate) level3d: crate::level3d::Held,
    pub(crate) air: Option<crate::weather::Air>,
}
impl Clone for EnvironmentState {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            space_cell,
            level,
            level_built,
            space3d,
            #[cfg(not(thrum_flat))]
            level3d,
            air,
        } = source;
        self.space_cell = *space_cell;
        self.level.clone_from(level);
        self.level_built.clone_from(level_built);
        self.space3d = *space3d;
        #[cfg(not(thrum_flat))]
        self.level3d.clone_from(level3d);
        self.air = *air;
    }
}

impl EnvironmentState {
    fn encode_digest(&self, digest: &mut Digest<'_>) {
        let Self {
            space_cell,
            level,
            level_built: _,
            space3d: _,
            #[cfg(not(thrum_flat))]
            level3d,
            air: _,
        } = self;
        if let Some(cell) = space_cell {
            cell.write(&mut DataWriter::new(digest));
        }
        if level.used() {
            level.encode(&mut DataWriter::new(digest));
        }
        #[cfg(not(thrum_flat))]
        if level3d.recipe.used() {
            level3d.encode(&mut DataWriter::new(digest));
        }
    }

    fn encode_air(&self, digest: &mut Digest<'_>) {
        // A game that never had weather digests as it did before there was any.
        if let Some(air) = &self.air {
            digest.bytes(b"thrum air");
            air.write(&mut DataWriter::new(digest));
        }
    }

    // The image header puts weather before the scene, while the
    // historical digest puts it after the scene clock.
    fn write_air(&self, sink: &mut Digest<'_>) {
        (1 + u16::from(self.air.is_some())).encode(sink);
        if let Some(air) = &self.air {
            air.write(&mut DataWriter::new(sink));
        }
    }
    fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            space_cell: _,
            level,
            level_built: _,
            space3d,
            #[cfg(not(thrum_flat))]
            level3d,
            air: _,
        } = self;
        level.encode(&mut DataWriter::new(sink));
        #[cfg(not(thrum_flat))]
        if *space3d {
            level3d.write_image(&mut DataWriter::new(sink));
        }
        #[cfg(thrum_flat)]
        let _ = space3d;
    }
    fn read_image(
        reader: &mut thrum_core::profile::StateReader<'_>,
        program: &crate::scene::Program,
        scene: usize,
        space_cell: Option<crate::CellSize>,
        air: Option<crate::weather::Air>,
    ) -> std::result::Result<Self, thrum_core::profile::StateDecodeError> {
        #[cfg(not(thrum_flat))]
        let (space3d, floor) = program.space3d(scene);
        #[cfg(thrum_flat)]
        let space3d = program.has_space3d(scene);
        let (tiles, limit) = program.level(scene);
        let level = Arc::new(crate::level::Recipe::read_image(
            reader,
            limit,
            &program.content,
        )?);
        let level_built = level.rebuild(tiles, &program.content)?;
        #[cfg(not(thrum_flat))]
        let level3d = if space3d {
            crate::level3d::Held::read_image(reader, limit, floor)?
        } else {
            crate::level3d::Recipe::default().hold(floor)?
        };
        Ok(Self {
            space_cell,
            level,
            level_built,
            space3d,
            #[cfg(not(thrum_flat))]
            level3d,
            air,
        })
    }
}

/// The root seed and the ordered counters of rule streams.
#[derive(Default, PartialEq)]
pub(crate) struct RandomStreams {
    pub(crate) seed: u64,
    pub(crate) random_runs: Vec<(&'static str, u64)>,
}

/// All non-column simulation state copied to history at a committed tick.
#[derive(Default, PartialEq)]
pub(crate) struct AuthorityState {
    pub(crate) restoring: Option<Arc<crate::game::save::Assembly>>,
    pub(crate) entry_counts: Option<EntryCounts>,
    pub(crate) resources: Resources,
    pub(crate) presentation: bool,
    pub(crate) pause: Option<PauseState>,
    pub(crate) commands: Vec<crate::input::command::Message>,
    pub(crate) offers: Arc<crate::input::offer::OfferBook>,
    pub(crate) held: Option<Transition>,
    pub(crate) next_entity: u128,
    pub(crate) stage: ScenePhaseState,
    pub(crate) players: RosterState,
    pub(crate) hierarchy: TransformHierarchy,
    pub(crate) environment: EnvironmentState,
    pub(crate) random: RandomStreams,
}

impl AuthorityState {
    pub(crate) fn seeded(seed: u64, resources: Resources) -> Self {
        Self {
            restoring: None,
            entry_counts: None,
            resources,
            presentation: false,
            pause: None,
            commands: Vec::new(),
            offers: Arc::default(),
            held: None,
            next_entity: 0,
            stage: ScenePhaseState::default(),
            players: RosterState::default(),
            hierarchy: TransformHierarchy::default(),
            environment: EnvironmentState::default(),
            random: RandomStreams {
                seed,
                random_runs: Vec::new(),
            },
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn for_controller(&self, player: crate::Player, entity: Entity) -> Self {
        let mut state = Self::seeded(self.random.seed, Resources::default());
        state.stage.clone_from(&self.stage);
        state.pause.clone_from(&self.pause);
        state.environment.level.clone_from(&self.environment.level);
        state
            .environment
            .level_built
            .clone_from(&self.environment.level_built);
        #[cfg(not(thrum_flat))]
        state
            .environment
            .level3d
            .clone_from(&self.environment.level3d);
        state.players.input = self.players.input.controller(player);
        state.presentation = true;
        state.hierarchy.cuts = self.hierarchy.cuts.only(entity);
        state
    }
}

impl Candidate {
    pub(crate) fn for_program(program: &crate::scene::Program, capacity: usize) -> Self {
        let staging = if program.prefabs.is_empty() {
            crate::prefab::staging::Staging::default()
        } else {
            crate::prefab::staging::Staging::new(&program.columns, capacity)
        };
        Self {
            staging: Arc::new(Mutex::new(staging)),
            ..Self::default()
        }
    }

    /// Put back the switch and holds a dev step set aside to run its tick.
    #[cfg(feature = "dev")]
    pub(crate) fn restore_stepped_pause(&mut self) {
        if let Some(pause) = &mut self.state.pause {
            let (by, holds) = self.stepped_pause.take().unwrap_or_default();
            pause.by = by.or(holds.is_empty().then_some(crate::Player::FIRST));
            pause.holds = holds;
        }
    }
}

impl AuthorityState {
    /// Whether the switch or a modal holds the game. The game's clock, its devices, its menus and
    /// the sounds on entities stand still with it.
    pub(crate) fn paused(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::on)
    }

    /// Whether the rules wait in this tick, for a pause or for a blow. What the rules moved, and
    /// every clock of theirs, stands still.
    pub(crate) fn rules_wait(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::waits)
    }

    /// Whether the rules will wait in the next tick, unless somebody asks for something else.
    pub(crate) fn rules_wait_next(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|pause| pause.on() || pause.still > 0)
    }

    /// Stand still for a blow, from the next tick on. The longest wins.
    pub(crate) fn stand_still(&mut self, ticks: u16, committed: u64) {
        if ticks == 0 {
            return;
        }
        let game_tick = self.tick_number(committed);
        let pause = self.pause.get_or_insert_with(|| PauseState {
            game_tick,
            ..PauseState::default()
        });
        pause.still = pause.still.max(ticks);
    }

    /// Whether the game would be paused once these requests are applied.
    pub(crate) fn paused_after(&self, requests: &[PauseRequest]) -> bool {
        if requests.is_empty() {
            return self.paused();
        }
        let mut pause = self.pause.clone().unwrap_or_default();
        for request in requests {
            pause.apply(*request);
        }
        pause.on()
    }

    /// Whether the world's record holds the pause for this player's modal.
    pub(crate) fn holds_pause(&self, player: crate::Player) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|pause| pause.holds.contains(&player))
    }

    pub(crate) fn tick_number(&self, committed: u64) -> u64 {
        self.pause
            .as_ref()
            .map_or(committed, |pause| pause.game_tick)
    }

    pub(crate) fn shared_resource<T: Data>(&self) -> Option<Arc<T>> {
        if let Some(scene) = &self.stage.scene_value
            && scene.0.id() == TypeId::of::<T>()
        {
            let any: Arc<dyn Any + Send + Sync> = Arc::<dyn Value>::clone(&scene.0);
            return any.downcast().ok();
        }
        self.resources.shared()
    }

    pub(crate) fn resource<T: Data>(&self) -> Option<&T> {
        self.stage
            .scene_value
            .as_ref()
            .and_then(|scene| scene.0.any().downcast_ref())
            .or_else(|| self.resources.get::<T>())
    }

    #[cfg(feature = "dev")]
    pub(crate) fn dev_resources(&self) -> impl Iterator<Item = (&dyn Value, bool)> {
        let scene = self
            .stage
            .scene_value
            .as_ref()
            .map(|scene| scene.0.as_ref());
        scene
            .into_iter()
            .map(|value| (value, true))
            .chain(self.resources.active().filter_map(move |slot| {
                let value = slot.value().as_ref();
                scene
                    .is_none_or(|scene| scene.id() != value.id())
                    .then_some((value, false))
            }))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn dev_resource(&self, name: &str) -> Result<(&dyn Value, bool)> {
        let mut values = self
            .dev_resources()
            .filter(|(value, _)| crate::dev::names_match(value.label(), name));
        let found = values.next().ok_or_else(|| {
            let known = self.dev_resources().map(|(value, _)| value.label());
            crate::error::unknown_name("active resource", name, known)
        })?;
        if values.any(|(value, _)| value.id() != found.0.id()) {
            return Err(Error::invalid(
                name,
                "ambiguous resource, use its full name",
            ));
        }
        Ok(found)
    }

    pub(crate) fn count_random_run(&mut self, name: &str) -> u64 {
        let index = self
            .random
            .random_runs
            .binary_search_by_key(&crate::names::presented(name), |&(registered, _)| {
                crate::names::presented(registered)
            })
            .expect("registered Random function");
        let count = &mut self.random.random_runs[index].1;
        let previous = *count;
        *count = count.saturating_add(1);
        previous
    }

    pub(crate) fn clock(&self, tick: Tick) -> PhaseClock {
        PhaseClock::capture(self.stage.phase_clock, tick.rate)
    }
}

#[derive(Default)]
pub(crate) struct Requests {
    pub(crate) next: Option<Transition>,
    pub(crate) resume: Option<(usize, PhaseClock)>,
    pub(crate) level_order: u64,
    /// The ticks a blow asks the world to stand still.
    pub(crate) still: u16,
    pub(crate) error: Option<Error>,
}

// Rules borrow the same ordered directory. The candidate is its only owner
// again before a barrier edits it, so the backing buffer stays reusable.
pub(crate) use crate::ids::LiveDirectory;

/// Acceleration owned by a single world alongside its candidate. It
/// follows neither the authority into history nor a picture to a viewer.
#[derive(Default)]
pub(crate) struct DerivedCaches {
    pub(crate) space: Mutex<crate::space::SpaceRows>,
    #[cfg(not(thrum_flat))]
    pub(crate) space3d: Mutex<crate::space3d::SpaceRows>,
    pub(crate) level_cache: crate::level::Cache,
    #[cfg(not(thrum_flat))]
    pub(crate) level3d_cache: crate::level3d::Cache,
    pub(crate) hierarchy_rows: crate::rule::query::HierarchyRows,
    #[cfg(not(thrum_flat))]
    pub(crate) navigation: crate::walkers3d::NavCache,
}

#[cfg(not(thrum_flat))]
impl DerivedCaches {
    pub(crate) fn level_changed(
        &self,
        resources: &mut Resources,
        before: &crate::Level3d<'_>,
        after: &crate::Level3d<'_>,
    ) {
        if let Some(source) = resources.get::<crate::walkers3d::WalkersGround3d>() {
            let mut work = self.navigation.take(source);
            work.level_changed(before, after);
            resources.replace(self.navigation.finish(work));
        }
    }

    pub(crate) fn ground(
        &self,
        resources: &Resources,
        level: &crate::Level3d<'_>,
    ) -> Option<crate::walkers3d::GroundWork> {
        let source = resources.get::<crate::walkers3d::WalkersGround3d>()?;
        Some(self.navigation.snapshot(source, level))
    }
}
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag records an independent fact about the tick being built"
)]
pub(crate) struct Candidate {
    pub(crate) shapes: crate::entity::ShapeEdits,
    pub(crate) notes: thrum_core::noted::Notes,
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(feature = "dev")]
    pub(crate) trace: Option<Box<crate::scene::RuleTrace>>,
    pub(crate) execution: crate::rule::ExecutionScratch,
    pub(crate) state: AuthorityState,
    pub(crate) derived: DerivedCaches,
    pub(crate) content: Arc<crate::content::Catalog>,
    pub(crate) tiles: Arc<crate::Tileset>,
    pub(crate) level_limit: usize,
    pub(crate) glyphs: Vec<(crate::Placed, u64)>,
    pub(crate) replaced_glyphs: Vec<(u64, std::collections::BTreeSet<u128>)>,
    pub(crate) placed: Option<crate::Placed>,
    pub(crate) asked: Option<crate::Asked>,
    pub(crate) deal_names: Arc<[(&'static str, TypeId)]>,
    pub(crate) events: EventBuffers,
    /// The rule that runs has read a press, or a command, that came in with this tick.
    pub(crate) answers: std::sync::atomic::AtomicBool,
    /// The events sent by rules that had, which the screen reads at once.
    pub(crate) answered: Vec<Answer>,
    #[cfg(feature = "multiplayer")]
    pub(crate) control_emissions: Option<Vec<EmissionRange>>,
    /// What this tick made, on a machine that may play it again.
    #[cfg(feature = "multiplayer")]
    pub(crate) newborns: Option<crate::game::multiplayer::prediction::births::Newborns>,
    pub(crate) carried_arrivals: usize,
    pub(crate) outgoing_events: Vec<(TypeId, usize)>,
    pub(crate) offer_notices: Vec<crate::input::offer::OfferNotice>,
    // The pause under which this tick admitted input, even if a scene
    // transition releases it before all the tick's rules have run.
    pub(crate) admission_paused: Option<bool>,
    // The switch and holds a dev step set aside to run its tick.
    #[cfg(feature = "dev")]
    pub(crate) stepped_pause: Option<(Option<crate::Player>, Vec<crate::Player>)>,
    pub(crate) requests: Arc<Mutex<Requests>>,
    pub(crate) transition: Option<Transition>,
    pub(crate) resumed: bool,
    pub(crate) restored: Option<crate::save::params::RestoredValue>,
    pub(crate) save_requests: Vec<SaveRequest>,
    pub(crate) entities: LiveDirectory,
    pub(crate) entities_valid: bool,
    /// The world and its count of lives that `entities` lists, if it lists a whole world.
    pub(crate) entities_at: Option<(u64, u64)>,
    pub(crate) changed_entities: Vec<Entity>,
    // Whether this rule boundary has a world edit staged, so the runtime's
    // barrier (`after_rule_edits`) will check `changed_entities`. A rule that
    // changes only the family tree stages none, and the SDK checks it itself.
    pub(crate) staged_world_edits: bool,
    pub(crate) spawned_entities: Vec<Entity>,
    pub(crate) retired_entities: Vec<Entity>,
    /// Where each entity that went in this tick last stood, for the game's own screen.
    pub(crate) departed: Vec<(Entity, crate::Transform3d)>,
    pub(crate) spawns: Vec<crate::entity::Birth>,
    pub(crate) prefabs: Arc<crate::prefab::Catalog>,
    pub(crate) staging: Arc<Mutex<crate::prefab::staging::Staging>>,
    pub(crate) staged_spawns: bool,
    pub(crate) changes: Vec<Box<dyn crate::entity::QueuedComponent>>,
    pub(crate) values: Arc<Mutex<SceneValues>>,
    pub(crate) edit_pool: Arc<Mutex<crate::entity::EditPool>>,
    pub(crate) player_edits: Vec<crate::player::PlayerEdit>,
    pub(crate) reserved_seats: [bool; SEAT_COUNT],
    pub(crate) seat_limit: Option<usize>,
}

impl Candidate {
    /// List the living entities, unless the list already is the world's.
    pub(crate) fn list_entities(&mut self, world: &WorldRead<'_>) {
        if std::mem::replace(&mut self.entities_valid, true) {
            return;
        }
        let now = Some((world.instance(), world.lives()));
        if self.entities_at != now {
            let entities = Arc::get_mut(&mut self.entities).expect("directory loans ended");
            collect_entities(world, entities);
            self.derived.hierarchy_rows.invalidate();
            self.entities_at = now;
        }
    }

    /// Whether the list of entities is all of the world's. It is not while the entities of the
    /// scene that ends are on their way out.
    pub(crate) fn lists_world(&self, world: &WorldRead<'_>) -> bool {
        self.entities_at == Some((world.instance(), world.lives()))
    }

    pub(crate) fn end_motion(&mut self) {
        self.derived
            .space
            .get_mut()
            .expect("motion scratch")
            .end_motion();
        #[cfg(not(thrum_flat))]
        self.derived
            .space3d
            .get_mut()
            .expect("motion scratch")
            .end_motion();
    }

    /// Whether this tick keeps the paths transforms take: for a space that asks after them, or
    /// for a picture that must not draw across a cut.
    pub(crate) const fn tracks_paths(&self) -> bool {
        self.state.environment.space_cell.is_some()
            || self.state.environment.space3d
            || self.state.presentation
    }

    /// Forget the built levels of ticks the game can no longer go back to.
    pub(crate) fn discard_levels_before(&mut self, oldest: u64) {
        self.derived.level_cache.discard_before(oldest);
        #[cfg(not(thrum_flat))]
        self.derived.level3d_cache.discard_before(oldest);
    }

    /// What is made from here on is this rule's work, for one player if the rule runs once for each.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            unused_variables,
            clippy::unused_self,
            reason = "only a match plays a tick again"
        )
    )]
    pub(crate) const fn made_by(&mut self, rule: usize, player: Option<crate::Player>) {
        #[cfg(feature = "multiplayer")]
        if let Some(newborns) = &mut self.newborns {
            newborns.maker = crate::game::multiplayer::prediction::births::Maker { rule, player };
        }
    }

    /// A rule reads what a player did in this tick: what it sends is an answer that a hand waits for.
    pub(crate) fn hear_a_hand(&self) {
        self.answers
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the calls since the last question read what a player did.
    pub(crate) fn heard_a_hand(&mut self) -> bool {
        std::mem::take(self.answers.get_mut())
    }

    /// Keep what a rule sent, and that it answers a hand if it does.
    pub(crate) fn send_events<E: Event>(&mut self, events: &mut Vec<E>) {
        if *self.answers.get_mut() && !events.is_empty() {
            let from = self.events.read::<E>().len();
            let answer = (TypeId::of::<E>(), from..from + events.len());
            self.answered.push(answer);
        }
        self.events.extend(events.drain(..));
    }

    fn recycle_edits(&mut self) {
        if !self.spawns.is_empty() || !self.changes.is_empty() {
            let mut pool = self.edit_pool.lock().expect("structural edit pool");
            for spawn in self.spawns.drain(..) {
                spawn.recycle(&mut pool);
            }
            pool.components.append(&mut self.changes);
        }
    }
}

#[cfg(feature = "dev")]
pub(crate) trait ComponentEdit: Send + Sync {
    fn apply(&self, entity: Entity, changes: &mut crate::entity::Changes);
}

#[cfg(feature = "dev")]
pub(crate) struct SetComponent<T>(pub(crate) T);

#[cfg(feature = "dev")]
impl<T: Data> ComponentEdit for SetComponent<T> {
    fn apply(&self, entity: Entity, changes: &mut crate::entity::Changes) {
        changes.dev_set(entity, self.0.clone());
    }
}

#[cfg(feature = "dev")]
#[derive(Clone)]
pub(crate) enum WorldEdit {
    Component(Entity, Arc<dyn ComponentEdit>, Vec<String>),
    Resource(ValueRef, Vec<String>),
    Spawn(Arc<crate::prefab::Prepared>),
    Despawn(Entity),
}

#[cfg(feature = "dev")]
impl WorldEdit {
    pub(crate) fn layer_names(&self) -> &[String] {
        match self {
            Self::Component(_, _, layers) | Self::Resource(_, layers) => layers,
            Self::Spawn(_) | Self::Despawn(_) => &[],
        }
    }
}

pub(crate) enum Operation {
    Tick,
    Start(usize, ValueRef),
    Transition(Transition),
    Manual(crate::rule::Invocation<()>),
    #[cfg(feature = "dev")]
    Edit(WorldEdit),
    /// Build the level that entering the running scene makes, and refuse the rest: the world stays
    /// as it was.
    #[cfg(feature = "dev")]
    Level(Arc<Mutex<Option<crate::level3d::Recipe>>>),
}

pub(crate) struct Authority {
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(feature = "dev")]
    pub(crate) profile: Option<crate::dev::Profile>,
    pub(crate) state: AuthorityState,
    pub(crate) operation: Operation,
    pub(crate) program: Arc<crate::scene::Program>,
    pub(crate) bound: crate::scene::WorldBindings,
    pub(crate) inputs: TickInputs,
}

pub(crate) fn history_error(error: HistoryError<Error>) -> Error {
    match error {
        HistoryError::Tick(error) => operation_result(error),
        error => Error::refused(
            "T0505",
            "test history",
            error.to_string(),
            "Rewind within the retained interval of the current run.",
        ),
    }
}

impl HistoryGame for Authority {
    type HistoryState = AuthorityState;
    type HistoryRecord = TickInputs;
    type TickRequest = TickInputs;
    fn history_revision(&self) -> u64 {
        0
    }
    fn history_state(&self) -> &AuthorityState {
        &self.state
    }
    fn restore_history_state(&mut self, state: &AuthorityState) {
        self.state.clone_from(state);
    }
    fn new_history_record(&self) -> TickInputs {
        TickInputs::default()
    }
    fn record_history_tick(&self, request: &TickInputs, record: &mut TickInputs) {
        record.clone_from(request);
    }
    fn prepare_history_tick(
        &mut self,
        _: &GameRuntime<Self>,
        _: u64,
        record: &TickInputs,
    ) -> Result {
        self.inputs.clone_from(record);
        Ok(())
    }
}

impl TickGame for Authority {
    type Error = Error;
    type Candidate = Candidate;
    type ParallelOutput = ();

    #[cfg(feature = "dev")]
    fn starts_timeline(&self) -> bool {
        self.inputs.edit.is_some() && self.state.paused() && !self.inputs.time_step
    }

    fn reset_candidate(&self, candidate: &mut Candidate) {
        candidate.execution.begin();
        candidate.state.clone_from(&self.state);
        #[cfg(feature = "dev")]
        candidate.layers.clone_from(&self.layers);
        #[cfg(feature = "multiplayer")]
        if let Some(emissions) = &mut candidate.control_emissions {
            emissions.clear();
        }
        #[cfg(feature = "multiplayer")]
        if let Some(newborns) = &mut candidate.newborns {
            newborns.clear();
        }
        candidate.end_motion();
        let (tiles, level_limit) = self.program.level(candidate.state.stage.scene);
        candidate.tiles.clone_from(tiles);
        candidate.level_limit = level_limit;
        candidate.content.clone_from(&self.program.content);
        candidate.glyphs.clear();
        candidate.replaced_glyphs.clear();
        candidate.placed = None;
        candidate.asked = None;
        candidate
            .deal_names
            .clone_from(self.program.deals(candidate.state.stage.scene));
        candidate.prefabs.clone_from(&self.program.prefabs);
        candidate.staged_spawns = false;
        if !candidate.prefabs.is_empty() {
            candidate
                .staging
                .lock()
                .expect("prefab spawn staging")
                .clear();
        }
        candidate.events.clear();
        candidate.answered.clear();
        candidate.carried_arrivals = 0;
        candidate.outgoing_events.clear();
        candidate.offer_notices.clear();
        candidate.admission_paused = None;
        #[cfg(feature = "dev")]
        {
            candidate.stepped_pause = None;
        }
        *candidate.requests.lock().expect("requests lock") = Requests {
            next: if matches!(self.operation, Operation::Tick) {
                candidate.state.held.take()
            } else {
                None
            },
            ..Requests::default()
        };
        candidate.transition = None;
        candidate.resumed = false;
        candidate.restored = None;
        candidate.save_requests.clear();
        candidate.recycle_edits();
        candidate.shapes.clear();
        candidate.entities_valid = false;
        candidate.changed_entities.clear();
        candidate.staged_world_edits = false;
        candidate.departed.clear();
        candidate.spawned_entities.clear();
        candidate.retired_entities.clear();
        candidate.player_edits.clear();
    }

    fn profile_resource_encoding<'a>(
        &self,
        candidate: &'a Candidate,
    ) -> Option<&'a dyn StateEncode> {
        Some(&candidate.state)
    }

    fn has_rule_edits(&self, candidate: &Candidate) -> bool {
        candidate.shapes.pending()
    }

    fn settle_rule_edits(
        &self,
        barrier: &mut thrum_core::sim::RuleBarrier<'_>,
        candidate: &mut Candidate,
    ) -> Result {
        candidate.shapes.settle(
            barrier,
            self.rule_bindings(barrier.system_id()),
            &candidate.state.hierarchy.tree,
        )
    }

    fn after_rule_edits(
        &self,
        world: &WorldRead<'_>,
        candidate: &mut Candidate,
        tick: u64,
    ) -> Result {
        #[cfg(feature = "dev")]
        if let Some(mut trace) = candidate.trace.take() {
            trace.barrier(world, candidate, self.bindings());
            candidate.trace = Some(trace);
        }
        for &entity in &candidate.retired_entities {
            for seat in 0..SEAT_COUNT {
                if let Some(occupant) = candidate.state.players.roster.occupant(seat)
                    && occupant.character == Some(entity)
                {
                    candidate
                        .state
                        .players
                        .roster
                        .get_mut(occupant.player)
                        .expect("current player")
                        .character = None;
                }
            }
        }
        if candidate.entities_valid
            && (!candidate.retired_entities.is_empty() || !candidate.spawned_entities.is_empty())
        {
            let entities = Arc::get_mut(&mut candidate.entities).expect("directory loans ended");
            if !candidate.retired_entities.is_empty() {
                candidate.derived.hierarchy_rows.invalidate();
                candidate.retired_entities.sort_unstable();
                let mut gone = candidate.retired_entities.iter().peekable();
                entities.retain(|(id, _)| {
                    while gone.next_if(|&old| old < id).is_some() {}
                    gone.peek() != Some(&id)
                });
            }
            for &entity in &candidate.spawned_entities {
                let handle = world
                    .handle(entity.stable())
                    .expect("new life in tentative world");
                entities.push((entity, handle));
            }
        }
        candidate.entities_at = candidate
            .entities_valid
            .then(|| (world.instance(), world.lives()));
        if candidate.state.environment.space_cell.is_some()
            && !candidate.spawned_entities.is_empty()
        {
            let mut space = candidate.derived.space.lock().expect("space births");
            for &entity in &candidate.spawned_entities {
                let handle = world
                    .handle(entity.stable())
                    .expect("new life in tentative world");
                space.newborn(
                    world,
                    self.bindings(),
                    entity,
                    handle,
                    &candidate.state.hierarchy.tree,
                );
            }
        }
        #[cfg(not(thrum_flat))]
        if candidate.state.environment.space3d && !candidate.spawned_entities.is_empty() {
            let mut space = candidate.derived.space3d.lock().expect("space births");
            for &entity in &candidate.spawned_entities {
                let handle = world
                    .handle(entity.stable())
                    .expect("new life in tentative world");
                space.newborn(
                    world,
                    self.bindings(),
                    entity,
                    handle,
                    &candidate.state.hierarchy.tree,
                );
            }
        }
        candidate.retired_entities.clear();
        candidate.spawned_entities.clear();
        candidate.recycle_edits();
        if std::mem::take(&mut candidate.staged_spawns) {
            candidate
                .staging
                .lock()
                .expect("prefab spawn staging")
                .clear();
        }
        let result = self.program.validate_queries(
            world,
            &candidate.state,
            &candidate.changed_entities,
            &candidate.state.hierarchy.tree,
            tick,
        );
        candidate.changed_entities.clear();
        candidate.staged_world_edits = false;
        result
    }

    fn reset_parallel_output(&self, (): &mut ()) {}
    fn merge_parallel(
        &self,
        _: SystemId,
        (): &mut (),
        _: &mut Candidate,
        _: u64,
        _: &mut EditWriter<'_, Candidate>,
    ) {
    }

    fn apply(&mut self, _: &WorldRead<'_>, _: u64, candidate: &Candidate) {
        #[cfg(feature = "dev")]
        self.layers.clone_from(&candidate.layers);
        let before = Arc::clone(&self.state.hierarchy.tree);
        self.state.clone_from(&candidate.state);
        self.state.hierarchy.tree_before =
            (!Arc::ptr_eq(&before, &self.state.hierarchy.tree)).then_some(before);
        let mut space = candidate.derived.space.lock().expect("motion scratch");
        #[cfg(not(thrum_flat))]
        let mut space3d = candidate.derived.space3d.lock().expect("motion scratch");
        if self.state.presentation {
            self.state.hierarchy.cuts.gather(
                &self.state.hierarchy.tree,
                self.state.hierarchy.tree_before.as_deref(),
                |cuts| {
                    space.cuts(cuts);
                    #[cfg(not(thrum_flat))]
                    space3d.cuts(cuts);
                },
            );
        }
        space.end_motion();
        #[cfg(not(thrum_flat))]
        space3d.end_motion();
    }
}

pub(crate) fn collect_entities(world: &WorldRead<'_>, entities: &mut Vec<(Entity, Handle)>) {
    entities.clear();
    for slot in world.live_slots() {
        entities.push((Entity(slot.stable_id().0), slot.handle()));
    }
    world.look_at(entities.len());
    entities.sort_unstable_by_key(|&(entity, _)| entity);
}

pub(crate) fn despawn_all(
    permit: &thrum_core::sim::StructuralPermit,
    edits: &mut EditWriter<'_, Candidate>,
    world: &WorldRead<'_>,
    staged_world_edits: &mut bool,
) {
    for slot in world.live_slots() {
        *staged_world_edits = true;
        edits.push(Edit::despawn(permit, slot.handle()));
    }
}

pub(crate) fn spawn_edit(
    permit: &thrum_core::sim::StructuralPermit,
    edits: &mut EditWriter<'_, Candidate>,
    candidate: &mut Candidate,
    id: StableId,
    value: crate::entity::Birth,
) {
    let index = candidate.spawns.len();
    candidate.spawns.push(value);
    candidate.staged_world_edits = true;
    edits.push(Edit::spawn(
        permit,
        id,
        index,
        |candidate, index, writer| candidate.spawns[index].fill(writer, &candidate.staging),
    ));
}

pub(crate) fn operation_result(error: thrum_core::sim::TickError<Error>) -> Error {
    match error {
        thrum_core::sim::TickError::Game(error) => error,
        error => Error::refused(
            "T0308",
            "world transaction",
            error.to_string(),
            "Correct the rule or increase Game::max_entities(..).",
        ),
    }
}

/// Which intervals within this tick answer a press or a command.
pub(crate) type Answer = (TypeId, std::ops::Range<usize>);

/// One invocation's contributions to a control tick.
#[cfg(feature = "multiplayer")]
pub(crate) struct EmissionRange {
    pub(crate) player: crate::Player,
    pub(crate) invocation: usize,
    pub(crate) kind: TypeId,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

#[cfg(feature = "multiplayer")]
impl EmissionRange {
    pub(crate) fn record(
        ranges: &mut Vec<Self>,
        player: crate::Player,
        invocation: usize,
        before: &[(TypeId, usize)],
        events: &EventBuffers,
    ) {
        for (kind, end) in events.lengths() {
            let start = before
                .iter()
                .find(|(key, _)| *key == kind)
                .map_or(0, |(_, len)| *len);
            if start < end {
                ranges.push(Self {
                    player,
                    invocation,
                    kind,
                    start,
                    end,
                });
            }
        }
    }
}

/// Every non-column read made by a picture, sealed with its page. Only the
/// producer can refresh a free context. A reader never borrows the producer.
#[derive(Default)]
pub(crate) struct PublishedContext {
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(not(thrum_flat))]
    pub(crate) bodies: Vec<crate::ids::model::BodyPose>,
    pub(crate) resources: PublishedResources,
    pub(crate) stage: SceneHeader,
    pub(crate) players: PublishedRoster,
    pub(crate) pause: Option<PauseState>,
    pub(crate) hierarchy: TransformHierarchy,
    pub(crate) environment: EnvironmentState,
    pub(crate) offers: Arc<crate::input::offer::OfferBook>,
}

#[derive(Clone, Default)]
pub(crate) struct PublishedRoster {
    pub(crate) roster: crate::player::Roster,
    pub(crate) away: crate::Away,
}

#[derive(Default)]
pub(crate) struct PublishedResources {
    pub(crate) values: Resources,
    scene: Option<SceneValue>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct SceneHeader {
    pub(crate) scene: usize,
    pub(crate) scene_entry: u64,
    scene_entered: u64,
    pub(crate) phase: Option<usize>,
    phase_clock: PhaseTicks,
}

impl PublishedContext {
    fn refresh(&mut self, state: &AuthorityState) {
        self.resources.values.clone_from(&state.resources);
        self.resources.scene.clone_from(&state.stage.scene_value);
        let ScenePhaseState {
            scene,
            scene_entry,
            scene_entered,
            scene_value: _,
            phase,
            phase_clock,
        } = &state.stage;
        self.stage = SceneHeader {
            scene: *scene,
            scene_entry: *scene_entry,
            scene_entered: *scene_entered,
            phase: *phase,
            phase_clock: *phase_clock,
        };
        // Input maps and pending arrivals are private to the rules.
        self.players.roster.clone_from(&state.players.roster);
        self.players.away = state.players.away;
        self.pause.clone_from(&state.pause);
        self.hierarchy.clone_from(&state.hierarchy);
        self.environment.clone_from(&state.environment);
        self.offers.clone_from(&state.offers);
    }

    pub(crate) fn resource<T: Data>(&self) -> Option<&T> {
        self.resources
            .scene
            .as_ref()
            .and_then(|scene| scene.0.any().downcast_ref())
            .or_else(|| self.resources.values.get::<T>())
    }

    pub(crate) fn paused(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::on)
    }
    pub(crate) fn rules_wait(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::waits)
    }
    pub(crate) fn way_through(&self, alpha: f32) -> f32 {
        if self.pause.as_ref().is_some_and(|p| p.stood) {
            1.0
        } else {
            alpha
        }
    }
    pub(crate) fn shown_tick(&self, committed: u64, rate: u32) -> Tick {
        Tick {
            number: crate::TickNumber(self.pause.as_ref().map_or(committed, |p| p.game_tick)),
            rate,
            scene_entered: crate::TickNumber(self.stage.scene_entered),
            phase_time: self.stage.phase_clock.time(rate),
        }
    }
    pub(crate) fn clock(&self, tick: Tick) -> PhaseClock {
        PhaseClock::capture(self.stage.phase_clock, tick.rate)
    }

    #[cfg(any(test, feature = "dev"))]
    fn detach_owned(&self) -> Self {
        // Recreate slots, including the scene value. Even inactive slots must
        // never keep a writer's recyclable allocation alive.
        let mut values = Resources::new(self.resources.values.epoch());
        values.0.extend(
            self.resources
                .values
                .active()
                .map(|slot| ResourceSlot::shared(slot.value().copy_arc(), slot.local)),
        );
        Self {
            #[cfg(not(thrum_flat))]
            bodies: self.bodies.clone(),
            #[cfg(feature = "dev")]
            layers: self.layers.clone(),
            resources: PublishedResources {
                values,
                scene: self
                    .resources
                    .scene
                    .as_ref()
                    .map(|value| SceneValue(value.0.copy_arc())),
            },
            stage: self.stage,
            players: self.players.clone(),
            pause: self.pause.clone(),
            hierarchy: self.hierarchy.clone(),
            environment: self.environment.clone(),
            offers: Arc::clone(&self.offers),
        }
    }
}

#[derive(Clone)]
pub(crate) struct PublishedWorld {
    pub(crate) page: Arc<thrum_core::sim::PublicationPage>,
    pub(crate) context: Arc<PublishedContext>,
    pub(crate) confirmed_context: Option<Arc<PublishedContext>>,
}

impl PublishedWorld {
    #[cfg(any(test, feature = "dev"))]
    pub(crate) fn detach_owned(&self) -> Self {
        Self {
            page: Arc::new(self.page.detach_owned()),
            context: Arc::new(self.context.detach_owned()),
            confirmed_context: self
                .confirmed_context
                .as_ref()
                .map(|c| Arc::new(c.detach_owned())),
        }
    }
}

/// A free context is filled in place. The number in use is bounded by the
/// page leases, plus the optional last confirmed picture of a guest.
#[derive(Default)]
struct ContextPool(Vec<Arc<PublishedContext>>);

impl ContextPool {
    fn seal(
        &mut self,
        state: &AuthorityState,
        collect: impl FnOnce(&mut PublishedContext),
    ) -> Arc<PublishedContext> {
        let slot = if let Some(i) = leases::unobserved(self.0.iter_mut()) {
            &mut self.0[i]
        } else {
            self.0.push(Arc::default());
            self.0.last_mut().expect("a new context")
        };
        let context = Arc::get_mut(slot).expect("no reader");
        context.refresh(state);
        #[cfg(feature = "dev")]
        {
            context.layers = crate::ids::layer::LayerNames::default();
        }
        #[cfg(not(thrum_flat))]
        context.bodies.clear();
        collect(context);
        Arc::clone(slot)
    }
}

/// Callers choose which durable effects an endpoint may carry. In
/// particular a guest never takes ownership of a lazy checkpoint.
#[derive(Clone, Copy)]
pub(crate) struct CommitPolicy {
    pub(crate) checkpoints: bool,
    pub(crate) digest: bool,
}

/// Everything emitted by one successful tick. No receipt is constructed
/// until history has committed both the columns and the resources.
pub(crate) struct CommittedTickRecord {
    pub(crate) endpoint: thrum_core::sim::RuntimeEndpoint,
    pub(crate) digest: Option<u64>,
    pub(crate) fresh_emissions: EventBuffers,
    pub(crate) save_requests: Vec<SaveRequest>,
    pub(crate) pose_cuts: Vec<Entity>,
    pub(crate) published: Option<PublishedWorld>,
    pub(crate) entering: bool,
    pub(crate) answered: Vec<Answer>,
    pub(crate) departed: Vec<(Entity, crate::Transform3d)>,
    pub(crate) outgoing: Vec<(TypeId, usize)>,
    #[cfg(feature = "multiplayer")]
    pub(crate) control_emissions: Option<Vec<EmissionRange>>,
}

impl CommittedTickRecord {
    fn new(endpoint: thrum_core::sim::RuntimeEndpoint) -> Self {
        Self {
            endpoint,
            digest: None,
            published: None,
            entering: false,
            fresh_emissions: EventBuffers::default(),
            save_requests: Vec::new(),
            pose_cuts: Vec::new(),
            answered: Vec::new(),
            departed: Vec::new(),
            outgoing: Vec::new(),
            #[cfg(feature = "multiplayer")]
            control_emissions: None,
        }
    }

    /// The outgoing scene's emissions go to inboxes, but never to the
    /// incoming scene's frame functions.
    pub(crate) fn unseen_from(&self) -> impl Fn(TypeId) -> usize + '_ {
        move |kind| {
            self.outgoing
                .iter()
                .find(|(outgoing, _)| *outgoing == kind)
                .map_or(0, |(_, count)| *count)
        }
    }

    fn receive(&mut self, candidate: &mut Candidate, checkpoints: bool) {
        use std::mem::swap;
        self.entering = matches!(candidate.transition, Some(Transition::Scene(..)));
        swap(&mut self.fresh_emissions, &mut candidate.events);
        swap(&mut self.answered, &mut candidate.answered);
        swap(&mut self.departed, &mut candidate.departed);
        swap(&mut self.outgoing, &mut candidate.outgoing_events);
        if checkpoints {
            swap(&mut self.save_requests, &mut candidate.save_requests);
        }
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &mut candidate.control_emissions {
            swap(self.control_emissions.get_or_insert_with(Vec::new), ranges);
        } else {
            self.control_emissions = None;
        }
        // Entry has already announced these characters. The first running
        // tick carries them solely so the rules get to see them. Rebase all
        // offsets into the compacted buffer at the same boundary.
        let carried = std::mem::take(&mut candidate.carried_arrivals);
        if carried != 0 {
            self.fresh_emissions
                .discard_prefix::<crate::CharacterSpawned>(carried);
            let arrivals = TypeId::of::<crate::CharacterSpawned>();
            for (kind, range) in &mut self.answered {
                if *kind == arrivals {
                    range.start = range.start.saturating_sub(carried);
                    range.end = range.end.saturating_sub(carried);
                }
            }
            for (kind, count) in &mut self.outgoing {
                if *kind == arrivals {
                    *count = count.saturating_sub(carried);
                }
            }
            #[cfg(feature = "multiplayer")]
            for range in self.control_emissions.iter_mut().flatten() {
                if range.kind == arrivals {
                    range.start = range.start.saturating_sub(carried);
                    range.end = range.end.saturating_sub(carried);
                }
            }
        }
    }
}

/// A trip can return several ticks, including ticks without pictures.
/// Recycle the vectors, releasing any page lease immediately on consumption.
#[derive(Default)]
pub(crate) struct TripOutputs {
    ready: std::collections::VecDeque<CommittedTickRecord>,
    spare: Vec<CommittedTickRecord>,
    contexts: ContextPool,
}

impl TripOutputs {
    pub(crate) fn seal(
        &mut self,
        authority: &Authority,
        runtime: &GameRuntime<Authority>,
        page: Arc<thrum_core::sim::PublicationPage>,
    ) -> PublishedWorld {
        let context = self.contexts.seal(&authority.state, |context| {
            #[cfg(feature = "dev")]
            context.layers.clone_from(&authority.layers);
            #[cfg(not(thrum_flat))]
            authority.collect_bodies(runtime, &mut context.bodies, &page);
            #[cfg(thrum_flat)]
            let _ = (context, runtime);
        });
        PublishedWorld {
            page,
            context,
            confirmed_context: None,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn confirmed(&mut self, state: &AuthorityState) -> Arc<PublishedContext> {
        self.contexts.seal(state, |_| {})
    }

    pub(crate) fn pending(&self) -> usize {
        self.ready.len()
    }
    pub(crate) fn commit(
        &mut self,
        runtime: &GameRuntime<Authority>,
        authority: &Authority,
        candidate: &mut Candidate,
        publish: bool,
        policy: CommitPolicy,
    ) {
        let state = &authority.state;
        let endpoint = runtime.endpoint();
        let mut next = self
            .spare
            .pop()
            .unwrap_or_else(|| CommittedTickRecord::new(endpoint));
        next.endpoint = endpoint;
        next.published = publish
            .then(|| runtime.latest())
            .flatten()
            .filter(|page| page.id().tick == endpoint.tick())
            .map(|page| self.seal(authority, runtime, page));
        next.digest = policy.digest.then(|| {
            runtime
                .world_digest(state, |_, _| {})
                .expect("all SDK columns have canonical encoding")
        });
        state
            .hierarchy
            .cuts
            .identities()
            .clone_into(&mut next.pose_cuts);
        next.receive(candidate, policy.checkpoints);
        self.ready.push_back(next);
    }

    pub(crate) fn take(&mut self) -> CommittedTickRecord {
        self.ready
            .pop_front()
            .expect("only committed ticks have output")
    }

    pub(crate) fn recycle(&mut self, mut record: CommittedTickRecord) {
        record.published = None;
        record.fresh_emissions.clear();
        record.save_requests.clear();
        record.answered.clear();
        record.departed.clear();
        record.outgoing.clear();
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &mut record.control_emissions {
            ranges.clear();
        }
        self.spare.push(record);
    }
}

type SeatCounts = [u32; SEAT_COUNT];

/// Every seat's count in a record: the first four, and the rest once one of them has been used.
mod seat_counts {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    use super::{FIRST_SEATS, SEAT_COUNT, SeatCounts, used};

    pub(super) fn serialize<S: Serializer>(
        counts: &SeatCounts,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        counts[..used(counts)].serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<SeatCounts, D::Error> {
        let kept = Vec::<u32>::deserialize(deserializer)?;
        if kept.len() != FIRST_SEATS && kept.len() != SEAT_COUNT {
            return Err(D::Error::custom("a record counts four seats or all"));
        }
        let mut counts = SeatCounts::default();
        counts[..kept.len()].copy_from_slice(&kept);
        Ok(counts)
    }
}

/// How many seats a record of these counts names.
fn used(counts: &SeatCounts) -> usize {
    let further = counts[FIRST_SEATS..].iter().any(|count| *count != 0);
    if further { SEAT_COUNT } else { FIRST_SEATS }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EntryCounts {
    entity: u128,
    piece: u64,
    scene: u64,
    #[serde(with = "seat_counts")]
    stays: SeatCounts,
    /// Pieces of 3D levels. A record made before there were any holds none.
    #[serde(default)]
    piece3d: u64,
}

impl EntryCounts {
    pub(crate) fn at_entry(state: &AuthorityState) -> Self {
        Self {
            entity: state.next_entity,
            piece: state.environment.level.identity_count(),
            scene: state.stage.scene_entry,
            stays: state.players.roster.identity_counts(),
            #[cfg(not(thrum_flat))]
            piece3d: state.environment.level3d.recipe.identity_count(),
            #[cfg(thrum_flat)]
            piece3d: 0,
        }
    }

    /// Whether anybody had taken a seat past the first four.
    pub(crate) fn is_wide(&self) -> bool {
        used(&self.stays) > FIRST_SEATS
    }

    pub(crate) fn write_image(self, writer: &mut DataWriter<'_, '_>, space3d: bool) {
        let Self {
            entity,
            piece,
            scene,
            stays,
            piece3d,
        } = self;
        entity.write(writer);
        piece.write(writer);
        scene.write(writer);
        for stay in &stays[..used(&stays)] {
            stay.write(writer);
        }
        if space3d {
            piece3d.write(writer);
        }
    }

    pub(crate) fn restore(self, state: &mut AuthorityState) {
        state.entry_counts = Some(self);
        // Installation advances the count for the entry that is being rebuilt.
        state.stage.scene_entry = self.scene.saturating_sub(1);
        state.next_entity = self.entity;
        Arc::make_mut(&mut state.environment.level).restore_identity_count(self.piece);
        #[cfg(not(thrum_flat))]
        Arc::make_mut(&mut state.environment.level3d.recipe).restore_identity_count(self.piece3d);
        state.players.roster = crate::player::Roster::restarting(self.stays);
    }
}
