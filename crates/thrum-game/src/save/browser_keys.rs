//! Browser preference keys used to be legal game slot names. Keep the
//! original key with its occupant, and use disjoint keys for new entries.
use crate::definition::save::SlotBytes;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(crate) struct Preference {
    previous: &'static str,
    current: &'static str,
    save: &'static str,
}

impl Preference {
    pub(crate) const SETTINGS: Self = Self {
        previous: "thrum-settings",
        current: "thrum.settings",
        save: "thrum-settings.save",
    };
    pub(crate) const BINDINGS: Self = Self {
        previous: "thrum-bindings",
        current: "thrum.bindings",
        save: "thrum-bindings.save",
    };

    const BOTH: [Self; 2] = [Self::SETTINGS, Self::BINDINGS];

    pub(super) fn key(self, stored: &BTreeMap<String, Option<SlotBytes>>) -> &'static str {
        if let Some(value) = stored.get(self.previous)
            && !value.as_ref().is_some_and(SlotBytes::has_header)
            && !stored.contains_key(self.current)
        {
            return self.previous;
        }
        self.current
    }
}

/// A fresh save never occupies either preference key.
pub(super) fn fresh(name: &str) -> &str {
    for pair in Preference::BOTH {
        if name == pair.previous {
            return pair.save;
        }
    }
    name
}

/// Return the portable slot for a key reported by the browser.
pub(super) fn logical(name: &str) -> &str {
    for pair in Preference::BOTH {
        if name == pair.save {
            return pair.previous;
        }
    }
    name
}

/// An old game slot carries its save header. The settings and bindings
/// kept under the same name were JSON. Neither needs to move during load.
pub(super) fn game_slot<'a>(name: &'a str, value: Option<&SlotBytes>) -> Option<&'a str> {
    if Preference::BOTH.iter().any(|pair| name == pair.previous)
        && !value.is_some_and(SlotBytes::has_header)
    {
        return None;
    }
    let slot = logical(name);
    crate::definition::save::is_slot(slot).then_some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Save;

    #[test]
    fn preferences_and_portable_saves_keep_their_own_browser_keys() {
        #[derive(Save)]
        struct Best(u32);

        for pair in [Preference::SETTINGS, Preference::BINDINGS] {
            let mut rows = BTreeMap::new();
            let slot = fresh(pair.previous);
            assert_ne!(pair.key(&rows), slot);
            assert_eq!(logical(slot), pair.previous);

            let preference = SlotBytes(b"{}".to_vec());
            rows.insert(pair.previous.into(), Some(preference.clone()));
            assert_eq!(pair.key(&rows), pair.previous);
            assert_ne!(pair.key(&rows), slot);
            assert_eq!(game_slot(pair.previous, Some(&preference)), None);

            let save = SlotBytes::encode(&Best(12)).unwrap();
            assert_eq!(game_slot(slot, Some(&save)), Some(pair.previous));
            assert_eq!(game_slot(pair.previous, Some(&save)), Some(pair.previous));
            rows.insert(pair.previous.into(), Some(save));
            assert_ne!(pair.key(&rows), pair.previous);
            assert_eq!(game_slot(pair.key(&rows), Some(&preference)), None);
        }
    }
}
