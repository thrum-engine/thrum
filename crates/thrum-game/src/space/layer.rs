//! Developer labels for the hash a layer carries in worlds, digests and saves.
/// A stable name for a collision layer.
#[derive(thrum_derive::Data, Copy, Eq, Ord, PartialOrd)]
#[thrum_schema("thrum::Layer", "space")]
#[data(own_word)]
/// ```
/// use thrum::prelude::*;
/// const WALLS: Layer = Layer::new("walls");
/// assert_eq!(WALLS, Layer::new("walls"));
/// ```
pub struct Layer(u128);

impl Layer {
    /// Name a collision layer.
    /// ```
    /// use thrum::prelude::*;
    /// assert_ne!(Layer::new("walls"), Layer::new("coins"));
    /// ```
    pub const fn new(name: &str) -> Self {
        Self(crate::data::schema_id(name, &[]))
    }
}

#[cfg(feature = "dev")]
use crate::ids::layer::{EditNames, LayerNames};

#[cfg(feature = "dev")]
impl Layer {
    pub(crate) fn word(self, layers: &LayerNames) -> String {
        if let Some(name) = layers.get(self.0) {
            return name.to_owned();
        }
        if self == Self::new("default") {
            return "default".to_owned();
        }
        format!("unnamed {:08x}", self.0 >> 96)
    }

    pub(super) fn of_word(
        value: &crate::ids::FieldValue,
        edit: &mut EditNames<'_>,
    ) -> crate::Result<Self> {
        let name: String = crate::dev::scalar(&[], value)?;
        if name.starts_with("unnamed ") {
            let why = "expected the name of a layer, as `Layer::new` has it";
            return Err(crate::Error::invalid("layer", why));
        }
        let layer = Self::new(&name);
        edit.layers.push(name);
        Ok(layer)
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
        let mut layers = LayerNames::default();
        let prefabs = crate::ids::prefab::PrefabNames::default();
        let walls = Layer::new("the walls of this test");
        assert!(
            walls.word(&layers).starts_with("unnamed "),
            "{}",
            walls.word(&layers)
        );
        assert!(
            Layer::dev_decode(&walls.dev_read_in(&layers), &mut EditNames::new(&prefabs)).is_err()
        );
        layers.keep("the walls of this test");
        assert_eq!(walls.dev_read_in(&layers), "the walls of this test");
        assert_eq!(
            Layer::dev_decode(&walls.dev_read_in(&layers), &mut EditNames::new(&prefabs)).unwrap(),
            walls
        );
        assert_eq!(Layer::new("default").word(&layers), "default");
    }
}
