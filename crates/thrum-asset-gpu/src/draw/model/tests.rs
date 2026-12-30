//! Every model shader compiles on every vertex stage and scene.

use wgpu::naga;

use super::{CASTER, FORWARD, SECONDARY, SURFACE, joined};
use crate::skin::draw as skin;

#[test]
fn cooked_materials_fill_the_shader_fields_for_placements_and_model_copies() {
    use crate::{CookedMaterial, InstanceLook, MeshPlacement, SkinnedPlacement};
    use bytemuck::bytes_of;
    use thrum_asset::{AlphaMode, ModelMaterial};
    use thrum_render::abi::{MATERIAL_RECORD_WGSL, MaterialRecord};

    let check = |actual: crate::records::Material, expected: MaterialRecord| {
        thrum_test_support::records::packed(
            "MaterialRecord",
            MATERIAL_RECORD_WGSL,
            bytes_of(&actual),
            &[
                ("base", bytes_of(&expected.base_rgba)),
                ("emissive_cutoff", bytes_of(&expected.emissive_cutoff)),
                ("surface", bytes_of(&expected.surface)),
                ("flags", bytes_of(&expected.flags)),
                ("texture_layers", bytes_of(&expected.texture_layers)),
                ("transmission", bytes_of(&expected.transmission)),
            ],
        );
    };
    let rock = MeshPlacement::new("rock", "stone")
        .material(CookedMaterial {
            base_colour: [0.125, 0.25, 0.5, 0.75],
            roughness: 0.625,
            metalness: 0.875,
        })
        .occlusion(0.375)
        .transmission(0.4, [0.1, 0.2, 0.3]);
    let detail = rock
        .clone()
        .occlusion_texture("stone_ao")
        .detail_normal("strata")
        .detail_relief(4.0, 0.9);
    let placed = MaterialRecord {
        base_rgba: [0.125, 0.25, 0.5, 0.75],
        surface: [0.375, 0.625, 0.875, 0.9],
        flags: [1, 4.0_f32.to_bits(), 0, 0],
        transmission: [0.1, 0.2, 0.3, 0.4],
        ..MaterialRecord::default()
    };
    check(super::super::material_record(&detail), placed);
    let skin = SkinnedPlacement::new(rock.clone(), "skeleton", "walk");
    check(
        super::super::skin_material_record(&skin),
        MaterialRecord {
            surface: [0.375, 0.625, 0.875, 1.0],
            flags: [0; 4],
            ..placed
        },
    );

    let model = ModelMaterial {
        base_colour: [0.5, 0.75, 0.625, 0.875],
        emissive: [5.0, 6.0, 7.0],
        alpha: AlphaMode::Mask { cutoff: 0.35 },
        roughness: 0.5,
        metalness: 0.25,
        normal_map: Some("#0.normal".into()),
        normal_scale: 1.5,
        ..ModelMaterial::default()
    };
    let own = MaterialRecord {
        base_rgba: [0.0625, 0.1875, 0.3125, 0.65625],
        surface: [0.375, 0.3125, 0.21875, 1.5],
        emissive_cutoff: [5.0, 6.0, 7.0, 0.35],
        flags: [0; 4],
        ..placed
    };
    check(super::record(&rock, &model), own);
    check(
        super::look_record(&model, InstanceLook::Own([0.875, 0.5, 0.25])),
        MaterialRecord {
            base_rgba: [0.4375, 0.375, 0.15625, 0.875],
            surface: [1.0, 0.5, 0.25, 1.5],
            transmission: [1.0, 1.0, 1.0, 0.0],
            ..own
        },
    );
}

/// Rigid, then skinned from a palette, once per frame and from pose rows: `(textured,
/// preskinned)`.
const SKINS: [Option<(bool, bool)>; 4] = [
    None,
    Some((false, false)),
    Some((false, true)),
    Some((true, false)),
];

fn validate(name: &str, source: &str) {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
}

/// Compile a model on `scene` with one of the vertex stages, which `turn` picks.
pub(crate) fn validate_scene(name: &str, scene: &str, secondary: bool, turn: usize) {
    let skinned = SKINS[turn % SKINS.len()];
    let vertex = match skinned {
        None => crate::records::COOKED_SHADER.to_owned(),
        Some((textured, preskinned)) => skin::vertex_source(textured, preskinned),
    };
    let entries = if secondary { SECONDARY } else { FORWARD };
    validate(
        &format!("{name}, skin {skinned:?}"),
        &format!("{scene}\n{vertex}\n{SURFACE}\n{entries}"),
    );
}

/// The scene variants are met one by one where the material hooks are.
#[test]
fn model_shaders_compile_on_every_vertex_stage() {
    for name in ["Scene", "SecondaryScene"] {
        let scene = thrum_render::composed_source(name);
        for turn in 0..SKINS.len() {
            validate_scene(name, &scene, name == "SecondaryScene", turn);
        }
    }
    for skinned in SKINS {
        let (group, vertex) = match skinned {
            None => (
                "1",
                format!(
                    "{}\n{}",
                    include_str!("../../shadow.wgsl"),
                    include_str!("../../material/model_rigid_caster.wgsl")
                ),
            ),
            Some((textured, preskinned)) => (
                "2",
                format!(
                    "{}\n{}",
                    skin::caster_source(textured, preskinned),
                    skin::masked_caster_source(textured, preskinned)
                ),
            ),
        };
        validate(
            &format!("masked caster {skinned:?}"),
            &format!("const MODEL_GROUP: u32 = {group}u;\n{CASTER}\n{vertex}"),
        );
    }
}

/// Seventy-eight parts made 1,476 draws in nineteen Sun layers before their solid ones were joined.
#[test]
fn a_sun_layer_draws_a_models_solid_parts_as_one() {
    let part = |cutout, at: u32| (cutout, at * 30..at * 30 + 30, at..at + 1);
    let ranges = |parts: &[(bool, std::ops::Range<u32>, std::ops::Range<u32>)], casts| {
        joined(parts.iter().cloned(), casts)
            .map(|piece| (piece.part, piece.indices, piece.meshlets))
            .collect::<Vec<_>>()
    };
    let solid: Vec<_> = (0..78).map(|at| part(false, at)).collect();
    assert_eq!(ranges(&solid, true), [(0, 0..2_340, 0..78)]);
    assert_eq!(
        ranges(&solid, false).len(),
        78,
        "a camera sees each material"
    );
    // A cutout needs its own texels, and a gap in the buffer belongs to nobody.
    let mixed = [
        part(false, 0),
        part(false, 1),
        part(true, 2),
        part(false, 3),
        part(false, 5),
    ];
    assert_eq!(
        ranges(&mixed, true),
        [
            (0, 0..60, 0..2),
            (2, 60..90, 2..3),
            (3, 90..120, 3..4),
            (4, 150..180, 5..6),
        ]
    );
}
