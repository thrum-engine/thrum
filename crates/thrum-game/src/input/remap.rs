//! A player's saved bindings, look settings and pending rumble pulses.

use crate::{
    Error, Result,
    input::{
        bindings::{Device, FieldBinding, WHEEL},
        keys::side,
        pad::{RumblePulse, source_device},
    },
};
use std::cell::RefCell;

/// A player's own look settings for one `Heading` or `Aim`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LookSetting {
    pub(crate) field: String,
    pub(crate) sensitivity: f64,
    pub(crate) invert_x: bool,
    #[serde(default)]
    pub(crate) invert_y: bool,
    /// The heading this setting continues from, in degrees, and the raw turn it was taken at.
    #[serde(skip)]
    pub(crate) base: Option<(f64, f64)>,
}

/// A player's bindings and look settings on this machine, kept across restarts.
#[derive(Default, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Remap {
    #[serde(default)]
    pub(crate) bindings: Vec<(String, Vec<String>)>,
    #[serde(default)]
    pub(crate) looks: Vec<LookSetting>,
    #[serde(skip)]
    pub(crate) changed: bool,
    #[serde(skip)]
    pub(crate) rumble: Vec<RumblePulse>,
}

impl Remap {
    pub(crate) fn is_plain(&self) -> bool {
        self.bindings.is_empty() && self.looks.is_empty()
    }

    /// The same controls for somebody else at this machine, whose pad shakes for them alone.
    pub(crate) fn shared(&self) -> Self {
        Self {
            bindings: self.bindings.clone(),
            looks: self.looks.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn binding(&self, field: &str) -> Option<&[String]> {
        self.bindings
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, sources)| sources.as_slice())
    }

    /// Match a field on the web's event path without making an owned key.
    #[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
    pub(crate) fn binding_for(&self, map: &str, field: &str) -> Option<&[String]> {
        if self.bindings.is_empty() {
            return None;
        }
        self.bindings
            .iter()
            .find(|(name, _)| {
                name.strip_suffix(field)
                    .and_then(|prefix| prefix.strip_suffix('.'))
                    .is_some_and(|saved| crate::names::presented_as(map, saved))
            })
            .map(|(_, sources)| sources.as_slice())
    }

    pub(crate) fn look(&self, field: &str) -> Option<&LookSetting> {
        self.looks.iter().find(|look| look.field == field)
    }

    /// Give an action one source on a device, in place of those it has there. Where two people share
    /// the keyboard, by `halves`, the one at the other half keeps theirs.
    pub(crate) fn bind(
        &mut self,
        key: String,
        field: &FieldBinding,
        (device, source): (Device, String),
        halves: bool,
    ) {
        let theirs = |other: &str| halves && device == Device::Keys && side(other) != side(&source);
        let current: Vec<String> = self.binding(&key).map_or_else(
            || field.bindings.iter().map(ToString::to_string).collect(),
            <[String]>::to_vec,
        );
        let mut next: Vec<String> = current
            .into_iter()
            .filter(|other| {
                source_device(other) != Some(device)
                    || theirs(other)
                    // Keys for a zoom are beside the wheel, which has nothing better to do.
                    || other == WHEEL
            })
            .collect();
        next.push(source);
        if self.binding(&key) == Some(next.as_slice()) {
            return;
        }
        self.bindings.retain(|(name, _)| *name != key);
        self.bindings.push((key, next));
        self.changed = true;
    }

    /// Go back to the game's own bindings and looks.
    pub(crate) fn reset(&mut self) {
        if !self.is_plain() {
            self.bindings.clear();
            self.looks.clear();
            self.changed = true;
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let mut remap: Self = serde_json::from_slice(bytes)
            .map_err(|error| Error::invalid("bindings", error.to_string()))?;
        remap
            .looks
            .retain(|look| look.sensitivity.is_finite() && look.sensitivity > 0.0);
        Ok(remap)
    }
}

#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(crate) fn clear_pulses(remap: &RefCell<Remap>) {
    remap.borrow_mut().rumble.clear();
}

/// Take the rumble pulses sent since the last call.
pub(crate) fn take_rumble(remap: &RefCell<Remap>) -> Vec<RumblePulse> {
    std::mem::take(&mut remap.borrow_mut().rumble)
}
