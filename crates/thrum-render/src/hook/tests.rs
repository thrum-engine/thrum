use super::*;

const PLAIN: &str = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";

#[test]
fn a_thing_reads_its_own_value_over_everybodys() {
    let file = "struct Inputs { gone: f32, tint: vec3<f32> }
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.color = inputs.tint * inputs.gone;
    return surface;
}";
    let shaders = SurfaceShaders::new(vec![SurfaceShader::new("assets/a.wgsl", file).unwrap()]);
    shaders.give(
        0,
        &[
            HookValue {
                name: "gone",
                components: 1,
                value: [0.25, 0.0, 0.0, 0.0],
            },
            HookValue {
                name: "tint",
                components: 3,
                value: [1.0, 2.0, 3.0, 0.0],
            },
        ],
    );
    let floats = |worn: &Worn| -> [f32; 8] {
        let block = shaders.block(worn);
        std::array::from_fn(|at| f32::from_le_bytes(block[at * 4..at * 4 + 4].try_into().unwrap()))
    };
    let mut worn = Worn::default();
    assert_eq!(floats(&worn), [0.25, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 0.0]);
    worn.own[1] = (field_key("gone"), 0.75);
    // A vector and a field that the file has not are nobody's own.
    worn.own[2] = (field_key("tint"), 9.0);
    worn.own[3] = (field_key("level"), 9.0);
    assert_eq!(floats(&worn), [0.75, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 0.0]);
}

#[test]
fn a_row_changes_its_part_with_what_it_wears() {
    let cut = "fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.there = sample.uv.x > 0.5;
    return surface;
}";
    let read = |file| SurfaceShader::new("assets/a.wgsl", file).unwrap();
    let shaders = SurfaceShaders::new(vec![read(PLAIN), read(cut)]);
    let (first, parts) = shaders.parts(None).unwrap();
    assert!(parts.is_empty() && shaders.parts(Some(first)).is_none());
    let worn = |shader| {
        Some(Worn {
            shader,
            ..Worn::default()
        })
    };
    shaders.wear(1, worn(0));
    shaders.wear(2, worn(1));
    let (second, parts) = shaders.parts(Some(first)).unwrap();
    assert_eq!(parts, [Part::Plain, Part::Lit, Part::Shaped]);
    // Its own values change nothing of where it is drawn.
    let mut own = worn(1).unwrap();
    own.own[0] = (field_key("gone"), 0.5);
    shaders.wear(2, Some(own));
    assert!(shaders.parts(Some(second)).is_none());
    shaders.install(vec![read(PLAIN), read(PLAIN)]);
    assert_eq!(shaders.parts(Some(second)).unwrap().1[2], Part::Lit);
}

#[test]
fn the_checker_reserves_the_display_and_sprite_globals() {
    use crate::sprite::SpriteShader;
    use thrum_shader_check::{TAKEN_PICTURE, TAKEN_SPRITE, declared_in};
    for (expected, source) in [
        (
            TAKEN_PICTURE,
            crate::synthetic::display::made::source(None, true),
        ),
        (TAKEN_SPRITE, SpriteShader::compose_lit("")),
    ] {
        let names = declared_in(&source);
        assert_eq!(
            names.iter().map(String::as_str).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn the_native_checker_and_the_composed_fragment_use_the_same_interface() {
    let own = "struct Inputs { amount:f32 } fn shade_picture(s:PictureSample) -> vec3f {return s.color + thrum_picture(s.uv)*inputs.amount;}";
    let picture = PictureShader::new("screen", own).unwrap();
    let sprite=crate::sprite::SpriteShader::new("sheet","struct Inputs { amount:f32 } fn shade_sprite(s: SpriteSample) -> vec4f {return s.color * inputs.amount;}").unwrap();
    for text in [
        crate::synthetic::display::made::source(Some(&picture), true),
        crate::synthetic::display::made::source(Some(&picture), false),
        sprite.source().to_owned(),
        sprite.lit_source(),
    ] {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let module = wgsl::parse_str(&text).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
        for (entry, weight) in thrum_shader_check::weight::weigh_module(&module) {
            assert!(weight.total < 40_000, "{entry} {weight}");
        }
    }
}
