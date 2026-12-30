//! What a game registered for its saves. No storage or running session is needed to decode one.
use crate::{
    Error, Loaded, Resource, Result, SaveType, Slot,
    definition::save::SlotBytes,
    names::{registered, type_name},
};
use std::{
    any::{Any, TypeId},
    sync::Arc,
};
#[derive(Clone, Copy)]
pub(crate) struct SaveRequest {
    pub(crate) kind: TypeId,
    pub(crate) name: &'static str,
    pub(crate) slot: Slot,
}

impl SaveRequest {
    pub(crate) fn for_type<T: SaveType>(slot: Slot) -> Self {
        Self {
            kind: TypeId::of::<T>(),
            name: registered::<T>(),
            slot,
        }
    }
}

pub(crate) type RestoredValue = Arc<dyn Any + Send + Sync>;
pub(crate) fn initial<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
) -> (T, Option<String>) {
    match bytes.map(|value| value.read::<T>(content)) {
        Some(Loaded::Ready(value)) => (value, None),
        Some(Loaded::Failed(why)) => (T::default(), Some(why)),
        Some(Loaded::Newer { version }) => (
            T::default(),
            Some(format!(
                "a newer version of the game wrote it, save version {version}"
            )),
        ),
        Some(Loaded::Missing | Loaded::Loading) | None => (T::default(), None),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Decoder {
    kind: TypeId,
    pub(crate) name: &'static str,
    #[cfg(feature = "multiplayer")]
    pub(crate) layout: u128,
    pub(crate) max: usize,
    pub(crate) read: fn(
        &SlotBytes,
        &crate::content::Catalog,
        &crate::prefab::Catalog,
        crate::Tick,
    ) -> Result<RestoredValue>,
}

impl Decoder {
    pub(crate) const fn kind(self) -> TypeId {
        self.kind
    }

    pub(crate) fn of<T: SaveType>() -> Self {
        Self {
            kind: TypeId::of::<T>(),
            name: registered::<T>(),
            #[cfg(feature = "multiplayer")]
            layout: T::LAYOUT,
            max: T::MAX_BYTES + crate::definition::save::HEADER_BYTES,
            read: |bytes, content, prefabs, tick| match bytes.read_at::<T>(
                content,
                Some(prefabs),
                tick,
            ) {
                Loaded::Ready(value) => Ok(Arc::new(value)),
                Loaded::Newer { version } => Err(Error::invalid(
                    type_name::<T>(),
                    format!("newer save version {version}"),
                )),
                Loaded::Failed(why) => Err(Error::invalid(type_name::<T>(), why)),
                _ => Err(Error::invalid(type_name::<T>(), "save is unavailable")),
            },
        }
    }
}

/// Captures and the lobby describe one ordered set of saves. Live requests
/// use the Rust type, recordings the published name and matches the index.
#[derive(Default)]
pub(crate) struct Decoders(Vec<Decoder>);

impl Decoders {
    /// A lobby may continue a type already registered by a capture.
    /// Return whether this call added its position on the wire.
    pub(crate) fn register(&mut self, decoder: Decoder) -> Result<bool> {
        if self.for_type(decoder.kind).is_some() {
            return Ok(false);
        }
        let name = crate::names::presented(decoder.name);
        if self.named(&name).is_some() {
            return Err(Error::invalid(
                name,
                "two save types record with this name. Give the saves distinct names.",
            ));
        }
        self.0.push(decoder);
        Ok(true)
    }

    pub(crate) fn for_type(&self, kind: TypeId) -> Option<Decoder> {
        self.0.iter().find(|entry| entry.kind == kind).copied()
    }

    pub(crate) fn named(&self, name: &str) -> Option<Decoder> {
        self.0
            .iter()
            .find(|entry| crate::names::presented(entry.name) == name)
            .copied()
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn ordered(&self) -> &[Decoder] {
        &self.0
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn wire(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        self.0.iter().map(|decoder| (decoder.name, decoder.max))
    }
}
