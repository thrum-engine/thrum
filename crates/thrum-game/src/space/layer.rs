//! Developer labels for the hash a layer carries in worlds, digests and saves.
use crate::{
    Layer,
    ids::layer::{EditNames, LayerNames},
};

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
