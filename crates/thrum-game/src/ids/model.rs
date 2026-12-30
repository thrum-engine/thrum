//! A model file carries either its literal name or its compiled key and
//! source. Both fit in the original 32 bytes. Neither a dylib address nor a
//! file name enters a save or a digest.
use super::schema_id;
#[cfg(not(thrum_flat))]
use crate::ids::scenery::ScenerySource;
#[derive(Clone, Copy)]
pub(crate) enum Name {
    Literal(&'static str),
    Key([u8; 16]),
    #[cfg(not(thrum_flat))]
    Linked([u8; 16], &'static ScenerySource),
}

const _: () = assert!(size_of::<Name>() <= 32);

impl Name {
    #[cfg(not(thrum_flat))]
    pub(crate) const fn linked(id: u128, source: &'static ScenerySource) -> Self {
        Self::Linked(id.to_le_bytes(), source)
    }

    pub(crate) fn resolved(
        id: u128,
        label: Option<&'static str>,
        #[cfg(not(thrum_flat))] source: Option<&'static ScenerySource>,
    ) -> Self {
        #[cfg(not(thrum_flat))]
        if let Some(source) = source {
            return Self::linked(id, source);
        }
        label.map_or_else(|| Self::Key(id.to_le_bytes()), Self::Literal)
    }

    pub(crate) const fn id(self) -> u128 {
        match self {
            Self::Literal(name) => schema_id(name, &[]),
            Self::Key(id) => u128::from_le_bytes(id),
            #[cfg(not(thrum_flat))]
            Self::Linked(id, _) => u128::from_le_bytes(id),
        }
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn solid(self) -> Option<&'static crate::ids::scenery::Solid> {
        let Self::Linked(id, source) = self else {
            return None;
        };
        source.solid(u128::from_le_bytes(id))
    }

    pub(crate) fn label(self) -> Option<&'static str> {
        match self {
            Self::Literal(name) => Some(name),
            Self::Key(_) => None,
            #[cfg(not(thrum_flat))]
            Self::Linked(..) => self.solid().map(|solid| solid.from.model.as_str()),
        }
    }
}

impl std::fmt::Debug for Name {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(label) = self.label() {
            out.write_str(label)
        } else {
            write!(out, "{:032x}", self.id())
        }
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

/// Display labels for wire keys. No candidate can add a label to a running
/// definition, including when both use the same Rust types.
pub(crate) struct Names(std::collections::BTreeMap<u128, &'static str>);

/// Soil names in the catalog order used by terrain materials and their wire labels.
#[cfg(not(thrum_flat))]
pub(crate) const SOILS: [&str; 6] = [
    "thrum/grass",
    "thrum/rock",
    "thrum/mud",
    "thrum/snow",
    "thrum/sand",
    "thrum/gravel",
];

impl Default for Names {
    fn default() -> Self {
        let mut names = Self::empty();
        #[cfg(thrum_flat)]
        let builtin = std::iter::empty::<&str>();
        #[cfg(not(thrum_flat))]
        let builtin = SOILS;
        for name in builtin {
            names.keep(schema_id(name, &[]), name);
        }
        names
    }
}

impl Names {
    pub(crate) fn empty() -> Self {
        Self(std::collections::BTreeMap::new())
    }
    pub(crate) fn keep(&mut self, id: u128, label: &'static str) {
        self.0.insert(id, label);
    }
    pub(crate) fn from_literals(words: &[(&'static str, &'static str)]) -> Self {
        let mut names = Self::default();
        for &(model, label) in words {
            let id = if model.is_empty() {
                schema_id(label, &[])
            } else {
                schema_id(label, &[schema_id(model, &[])])
            };
            names.keep(id, label);
        }
        names
    }
    pub(crate) fn of(&self, id: u128) -> Option<&'static str> {
        self.0.get(&id).copied()
    }
}

/// The small part of a simulated body that feeds a picture. The private
/// limb solver and its full fixed-size arrays never go into page columns.
#[cfg(not(thrum_flat))]
#[derive(Clone)]
pub(crate) struct BodyPose {
    pub(crate) handle: thrum_core::Handle,
    pub(crate) stable: u128,
    pub(crate) limbs: u128,
    pub(crate) label: Option<&'static str>,
    pub(crate) shown: Shown,
}

/// How a picture has somebody who may fall.
#[cfg(not(thrum_flat))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Shown {
    #[default]
    Up,
    /// The limbs in their order.
    Down(std::sync::Arc<[Lies]>),
    Rises {
        back: bool,
        seconds: f32,
    },
}

/// Where a limb is, as a picture reads it.
#[cfg(not(thrum_flat))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lies {
    pub(crate) at: [f32; 3],
    /// Its turn as X, Y, Z and W.
    pub(crate) turn: [f32; 4],
    /// Its speed and its spin.
    pub(crate) goes: [[f32; 3]; 2],
}
