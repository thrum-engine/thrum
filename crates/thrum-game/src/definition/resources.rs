//! Declared resource values. Writers keep the only queues of recyclable
//! allocations. A snapshot holds the value and the proof of its last check.
use crate::{
    Data, Error, Result,
    data::value::{Value, ValueRef},
};
use std::{
    any::{Any, TypeId},
    borrow::Cow,
    collections::BTreeMap,
    sync::Arc,
};
use thrum_core::profile::{Digest, StateDecode, StateDecodeError, StateEncode, StateReader};

mod leases;
pub(crate) use leases::unobserved;

use slot::ResourceSlot;

/// A successful check certifies a particular immutable payload. Keep both
/// private so even image and history code must edit through this boundary.
mod slot {
    use super::leases::Pool;
    use crate::{
        Data, Error, Result,
        data::value::{Value, ValueRef, check_value},
    };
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

    impl ResourceSlot {
        /// Validate the exact value being published. A refusal leaves the
        /// current value, including any outstanding snapshots, unchanged.
        pub(super) fn commit<T: Data>(slots: &mut [Self], value: T) -> Result<Option<T>> {
            check_value(&value)?;
            let slot = slots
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

    fn name(self, value: &dyn Value) -> Cow<'static, str> {
        match self {
            Self::Canonical => Cow::Borrowed(value.name()),
            Self::Original => crate::names::presented(value.label()),
        }
    }
}

/// A world image identifies resources by slot order, schema and locality.
/// A reused slot from an earlier scene can win a tie in a different order
/// from the layout built for restore. Check globals and each scene separately.
pub(crate) struct ResourceLayout {
    epoch: crate::ids::Epoch,
    slots: BTreeMap<(Cow<'static, str>, u128), TypeId>,
}

impl ResourceLayout {
    pub(crate) fn declared(epoch: crate::ids::Epoch, values: &[ValueRef]) -> Result<Self> {
        let mut layout = Self {
            epoch,
            slots: BTreeMap::new(),
        };
        for value in values {
            let value = value.as_ref();
            layout.claim(
                value.id(),
                value.label(),
                epoch.name(value),
                epoch.schema(value),
            )?;
        }
        Ok(layout)
    }

    /// Check the type installed by a saved slot before opening any file.
    pub(crate) fn reserve<T: Data>(&mut self) -> Result {
        let label = crate::names::registered::<T>();
        let (name, schema) = match self.epoch {
            crate::ids::Epoch::Canonical => (Cow::Borrowed(T::SCHEMA), T::SCHEMA_ID),
            crate::ids::Epoch::Original => (crate::names::presented(label), T::FORMER_SCHEMA_ID),
        };
        self.claim(TypeId::of::<T>(), label, name, schema)
    }

    fn claim(
        &mut self,
        kind: TypeId,
        label: &'static str,
        name: Cow<'static, str>,
        schema: u128,
    ) -> Result {
        if self
            .slots
            .insert((name, schema), kind)
            .is_some_and(|known| known != kind)
        {
            return Err(Error::refused(
                "T0200",
                label,
                "two resource types share the same world image slot",
                "Give the resources distinct type names or declare them in different modules.",
            ));
        }
        Ok(())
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
    /// Check a completed write and install the exact validated value.
    pub(crate) fn commit_rule<T: Data>(&mut self, value: T) -> Result<Option<T>> {
        ResourceSlot::commit(&mut self.0, value)
    }

    /// Build an owned inspection result without keeping a recyclable allocation alive.
    #[cfg(any(test, feature = "dev"))]
    pub(crate) fn detached(&self) -> Self {
        Self(
            self.active()
                .map(|slot| ResourceSlot::shared(slot.value().copy_arc(), slot.local))
                .collect(),
            self.epoch(),
        )
    }

    pub(crate) const fn new(epoch: crate::ids::Epoch) -> Self {
        Self(Vec::new(), epoch)
    }

    pub(crate) const fn epoch(&self) -> crate::ids::Epoch {
        self.1
    }

    pub(crate) fn update_players(&mut self, roster: &crate::player::Roster, new_tick: bool) {
        let players = crate::Players(roster);
        for slot in &mut self.0 {
            if slot.active && slot.value().needs_player_update(players, new_tick) {
                slot.edit(None).update_players(players, new_tick);
            }
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&dyn Value, bool)> {
        self.active()
            .map(|slot| (slot.value().as_ref(), slot.local))
    }

    pub(crate) fn encode_pending(&self, digest: &mut Digest<'_>) {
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

    #[cfg(feature = "multiplayer")]
    pub(crate) fn edit_profile(
        &mut self,
        spec: &crate::definition::profile::Spec,
    ) -> Option<&mut dyn Value> {
        self.0
            .iter_mut()
            .find(|slot| slot.active && slot.value().id() == spec.kind())
            .map(|slot| slot.edit(None))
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

    pub(crate) fn encode(&self, digest: &mut Digest<'_>) {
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

impl Resources {
    /// The receiving program registers the same ordered providers when it
    /// starts. Names need not be cloned or resolved from untrusted input.
    pub(crate) fn write_image(&self, digest: &mut Digest<'_>) {
        (self.active().count() as u64).encode(digest);
        for slot in self.active() {
            self.epoch().schema(slot.value().as_ref()).encode(digest);
            slot.local.encode(digest);
            slot.value().encode_value(digest);
        }
    }

    pub(crate) fn read_image(
        layout: &Self,
        reader: &mut StateReader<'_>,
        content: &crate::content::Catalog,
    ) -> std::result::Result<Self, StateDecodeError> {
        let count = layout.active().count();
        if u64::decode(reader)? != count as u64 {
            return Err(StateDecodeError::Invalid);
        }
        reader.charge_allocation(
            count
                .checked_mul(size_of::<ResourceSlot>())
                .ok_or(StateDecodeError::Limit)?,
        )?;
        let mut active = Vec::with_capacity(count);
        for slot in layout.active() {
            if u128::decode(reader)? != layout.epoch().schema(slot.value().as_ref())
                || bool::decode(reader)? != slot.local
            {
                return Err(StateDecodeError::Invalid);
            }
            let owner = Some(format!("resource {}", slot.value().label()));
            let value = slot.value().read_image_value(reader, content, owner)?;
            active.push(ResourceSlot::shared(value, slot.local));
        }
        Ok(Self(active, layout.epoch()))
    }
}

/// A controller compiles this selection once for each scene. Positions
/// index only the local capture scratch, and never order simulation work.
#[cfg(feature = "multiplayer")]
#[derive(Default)]
pub(crate) struct Selection(Vec<TypeId>);

#[cfg(feature = "multiplayer")]
impl Selection {
    pub(crate) fn include(&mut self, kind: TypeId) {
        if let Err(index) = self.0.binary_search(&kind) {
            self.0.insert(index, kind);
        }
    }
}

#[cfg(feature = "multiplayer")]
impl Resources {
    /// Share the first active value of each requested kind. Controller
    /// writes detach through the ordinary resource edit boundary.
    pub(crate) fn project(&self, reads: &Selection) -> Self {
        let mut remaining = reads.0.len();
        if remaining == 0 {
            return Self::default();
        }
        let mut kept = vec![None; remaining];
        for slot in self.active() {
            if let Ok(index) = reads.0.binary_search(&slot.value().id())
                && kept[index].is_none()
            {
                kept[index] = Some(slot.value());
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        let mut values = Self::default();
        values.0.reserve(kept.len() - remaining);
        values.0.extend(
            kept.into_iter()
                .flatten()
                .map(|value| ResourceSlot::shared(Arc::clone(value), false)),
        );
        values.sort_slots();
        values
    }
}

#[cfg(test)]
mod pool_tests {
    impl super::Resources {
        pub(crate) fn retired_count(&self, index: usize) -> Option<usize> {
            self.0[index].retired_count()
        }
    }
}
