//! The name that a layer was made with.
//!
//! A layer is a hash, and a rule compares it and never reads it. Whoever makes the game wants the name. Only a
//! game built with `dev` keeps any: those in its source, which `rules_module!` lists while it compiles, and
//! those of its data files.

#[cfg(feature = "dev")]
use std::{
    collections::BTreeMap,
    sync::{PoisonError, RwLock},
};

#[cfg(feature = "dev")]
use crate::Layer;

#[cfg(feature = "dev")]
static NAMES: RwLock<BTreeMap<Layer, String>> = RwLock::new(BTreeMap::new());

/// Know the layers of these names from now on.
///
/// ```
/// thrum::__derive::name_layers(&["walls"]);
/// ```
#[doc(hidden)]
#[cfg_attr(
    not(feature = "dev"),
    expect(unused_variables, reason = "a finished game names no layer")
)]
pub fn name_layers(names: &[&str]) {
    #[cfg(feature = "dev")]
    for name in names {
        let layer = Layer::new(name);
        let known = NAMES.read().unwrap_or_else(PoisonError::into_inner);
        if !known.contains_key(&layer) {
            drop(known);
            let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
            names.insert(layer, (*name).to_owned());
        }
    }
}

#[cfg(feature = "dev")]
impl Layer {
    /// The name it was made with, or the start of its hash where nothing says it.
    pub(crate) fn word(self) -> String {
        let known = NAMES.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(name) = known.get(&self) {
            return name.clone();
        }
        if self == Self::new("default") {
            return "default".to_owned();
        }
        format!("unnamed {:08x}", self.0 >> 96)
    }

    pub(super) fn of_word(value: &crate::ids::FieldValue) -> crate::Result<Self> {
        let name: String = crate::dev::scalar(&[], value)?;
        if name.starts_with("unnamed ") {
            let why = "expected the name of a layer, as `Layer::new` has it";
            return Err(crate::Error::invalid("layer", why));
        }
        name_layers(&[&name]);
        Ok(Self::new(&name))
    }
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::Data as _;

    #[test]
    fn a_tool_reads_a_layer_by_its_name() {
        // What a world's digest and a save hold of a layer has nothing to do with its name.
        assert_eq!(Layer::SCHEMA, "thrum::Layer");
        assert_eq!(Layer::FORMER_SCHEMA, "thrum::space::Layer(u128)");
        let walls = Layer::new("the walls of this test");
        assert!(walls.word().starts_with("unnamed "), "{}", walls.word());
        assert!(
            Layer::dev_decode(
                &walls.dev_read(),
                &crate::ids::prefab::PrefabNames::default()
            )
            .is_err()
        );
        name_layers(&["the walls of this test"]);
        assert_eq!(walls.dev_read(), "the walls of this test");
        assert_eq!(
            Layer::dev_decode(
                &walls.dev_read(),
                &crate::ids::prefab::PrefabNames::default()
            )
            .unwrap(),
            walls
        );
        assert_eq!(Layer::new("default").word(), "default");
    }
}
