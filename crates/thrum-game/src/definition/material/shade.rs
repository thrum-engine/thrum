//! The surface shader that a material wears, and the values that one thing has of its own.
use crate::{Data, Num, ShaderInput};
use thrum_shader_check::{OWN_VALUES, field_key};

/// A surface shader of the game's, by its [`field_key`], and the values that go with this material.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::model::Shade", "frame::model::shade")]
pub(crate) struct Shade {
    pub(crate) shader: u32,
    pub(crate) own: [Given; OWN_VALUES],
}

/// What one field of a shader is: the field's [`field_key`], or zero for no field.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::model::Given", "frame::model::shade")]
pub(crate) struct Given {
    pub(crate) field: u32,
    pub(crate) value: Num,
}

impl Given {
    const NOTHING: Self = Self {
        field: 0,
        value: Num::ZERO,
    };
}

impl Shade {
    pub(crate) const fn new(shader: &str) -> Self {
        Self {
            shader: field_key(shader),
            own: [Given::NOTHING; OWN_VALUES],
        }
    }

    /// Give a field its value. A fifth field takes the place of the first.
    pub(crate) fn give(&mut self, field: u32, value: Num) {
        let place = |named| self.own.iter().position(|own| own.field == named);
        let slot = place(field).or_else(|| place(0)).unwrap_or_else(|| {
            self.own.rotate_left(1);
            OWN_VALUES - 1
        });
        self.own[slot] = Given { field, value };
    }

    /// This over another: its values, and the other's where both are of one shader.
    pub(crate) fn over(self, under: Option<Self>) -> Self {
        let Some(mut whole) = under.filter(|under| under.shader == self.shader) else {
            return self;
        };
        for own in self.own.into_iter().filter(|own| own.field != 0) {
            whole.give(own.field, own.value);
        }
        whole
    }

    /// One value of one field.
    pub(crate) fn of(input: ShaderInput<f32>, value: Num) -> Self {
        let mut shade = Self::new(input.shader());
        shade.give(field_key(input.field()), value);
        shade
    }
}

/// Surfaces that one of the game's own files makes.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        __derive::shader_input,
        Color,
        data::{DataReader, DataWriter},
        num,
    };
    use crate::{Material, ShaderAsset};
    use thrum_core::profile::{StateBytes, StateReader};

    const DISSOLVE: ShaderAsset = ShaderAsset::new("dissolve");

    fn field(name: &'static str) -> ShaderInput<f32> {
        shader_input("dissolve", name)
    }

    fn bytes(material: &Material) -> Vec<u8> {
        let mut bytes = StateBytes::new(Material::MAX_ENCODED_BYTES);
        bytes.record(|digest| material.write(&mut DataWriter::new(digest)));
        bytes.into_bytes().expect("room for a material")
    }

    /// These numbers are part of saved material rows, including in a headless game.
    #[test]
    fn a_saved_material_keeps_its_shader_and_field_numbers() {
        for (name, expected) in [
            ("dissolve", 0xd1a3_606a),
            ("effects/lava", 0xe52d_2128),
            ("", 0x811c_9dc5),
            ("matériau/青", 0xabc6_e4ed),
        ] {
            assert_eq!(Shade::new(name).shader, expected);
        }
        let shade = Shade::of(field("gone"), Num::ZERO);
        assert_eq!(shade.own.map(|given| given.field), [0x1f62_aaae, 0, 0, 0]);
    }

    #[test]
    fn a_value_names_its_shader_and_four_go_with_a_material() {
        let worn = Material::matte(Color::RED).with(field("gone"), 0.5);
        assert_eq!(
            worn,
            Material::matte(Color::RED)
                .shaded(DISSOLVE)
                .with(field("gone"), 0.5)
        );
        let again = worn.with(field("gone"), 0.7).shaded(DISSOLVE);
        let shade = again.cover.shade.expect("a shader");
        assert_eq!(
            (shade.own[0].field, shade.own[0].value),
            (field_key("gone"), num(0.7))
        );
        let many = ["a", "b", "c", "d"].map(field);
        let full = many
            .into_iter()
            .fold(worn, |worn, field| worn.with(field, 1));
        let shade = full.cover.shade.expect("a shader");
        assert_eq!(
            shade.own.map(|own| own.field),
            ["a", "b", "c", "d"].map(field_key)
        );
        let lava = again.shaded(ShaderAsset::new("lava")).cover.shade;
        assert_eq!(lava, Some(Shade::new("lava")));
    }

    /// The bytes of a world that has no such shader are those it had before there were any.
    #[test]
    fn a_material_with_no_shader_is_kept_as_it_always_was() {
        for plain in [
            Material::matte(Color::RED),
            Material::own(Color::WHITE),
            Material::brick(Color::RED).aged(0.5),
        ] {
            let kept = bytes(&plain);
            let shaded = plain.shaded(DISSOLVE).with(field("gone"), 0.25);
            let whole = bytes(&shaded);
            assert_eq!(whole.len(), kept.len() + Shade::MAX_ENCODED_BYTES);
            for (material, bytes) in [(plain, kept), (shaded, whole)] {
                let mut reader = StateReader::new(&bytes, bytes.len()).expect("a budget");
                let read = Material::read(&mut DataReader::new(&mut reader));
                assert_eq!(read.ok(), Some(material));
            }
        }
    }
}
