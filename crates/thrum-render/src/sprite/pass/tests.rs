use super::{GpuRect, GpuRow, GpuView};
use std::mem::{offset_of, size_of};
use wgpu::naga::{TypeInner, front::wgsl};

#[test]
fn sprite_abi_matches_wgsl_layout() {
    let module =
        wgsl::parse_str(&crate::shaders::FlatShader::Sprite.source()).expect("valid sprite WGSL");
    for (name, size, offsets) in [
        (
            "SpriteView",
            size_of::<GpuView>(),
            &[
                offset_of!(GpuView, clip_per_world),
                offset_of!(GpuView, centre_high),
                offset_of!(GpuView, centre_low),
                offset_of!(GpuView, alpha),
                offset_of!(GpuView, pixels_per_unit),
            ][..],
        ),
        (
            "SpriteRow",
            size_of::<GpuRow>(),
            &[
                offset_of!(GpuRow, current),
                offset_of!(GpuRow, previous),
                offset_of!(GpuRow, scales),
                offset_of!(GpuRow, rotation),
                offset_of!(GpuRow, rotation_delta),
                offset_of!(GpuRow, frame),
                offset_of!(GpuRow, sheet),
                offset_of!(GpuRow, tint),
                offset_of!(GpuRow, flash),
                offset_of!(GpuRow, additive),
                offset_of!(GpuRow, unlit),
                offset_of!(GpuRow, trim_from_pivot),
                offset_of!(GpuRow, picture_scale),
                offset_of!(GpuRow, picture_offset),
            ][..],
        ),
        (
            "SpriteFrameRecord",
            size_of::<GpuRect>(),
            &[
                offset_of!(GpuRect, origin),
                offset_of!(GpuRect, size),
                offset_of!(GpuRect, page),
                offset_of!(GpuRect, kind),
                offset_of!(GpuRect, tile),
                offset_of!(GpuRect, padding),
            ][..],
        ),
    ] {
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some(name))
            .expect("sprite ABI struct");
        let TypeInner::Struct { members, span } = &ty.inner else {
            panic!("sprite ABI type must be a struct");
        };
        assert_eq!(*span as usize, size, "{name} size");
        assert_eq!(
            members
                .iter()
                .map(|member| member.offset as usize)
                .collect::<Vec<_>>(),
            offsets,
            "{name} member offsets"
        );
    }
}

#[test]
fn sprite_row_admission_reports_the_actual_refusal() {
    use super::{RenderError, row_storage};

    let row_bytes = size_of::<GpuRow>() as u64;
    assert_eq!(row_storage(0, 1, row_bytes).unwrap(), (1, row_bytes));

    let empty = row_storage(0, 0, row_bytes).unwrap_err();
    assert!(matches!(empty, RenderError::EmptySpriteRowCapacity));
    assert_eq!(empty.to_string(), "Sprite scene requires at least one row");

    let storage = row_storage(1, 1, row_bytes).unwrap_err();
    assert!(matches!(storage, RenderError::SpriteRowStorageLimit));
    assert_eq!(
        storage.to_string(),
        "Sprite rows exceed device storage capacity"
    );

    let count = row_storage(u32::MAX, 1, u64::MAX).unwrap_err();
    assert!(matches!(count, RenderError::SpriteRowCapacity));
    assert_eq!(
        count.to_string(),
        "Sprite row count exceeds the supported range"
    );
}

#[test]
fn covered_pixels_include_the_pixel_filter_margin() {
    use super::{coverage_at, pack};
    use crate::sprite::{
        EmbeddedSheet, SpriteRect, SpriteRow, SpriteSampling, SpriteScene, SpriteView,
    };

    let mut scene = SpriteScene::new(
        EmbeddedSheet {
            extent: [32; 2],
            rgba: vec![255; 32 * 32 * 4].into(),
            frames: [SpriteRect {
                origin: [0; 2],
                size: [32; 2],
            }]
            .into(),
            texels_per_unit: 1.0,
        },
        1,
    );
    let row = SpriteRow::new(0, [0.0; 2]);
    let gpu = pack(
        super::cooked::embedded(&scene, &[0], row).expect("embedded frame"),
        row,
        row.into(),
    );
    let view = SpriteView {
        centre: [0.0; 2],
        pixels_per_unit: 1.5,
    };
    assert_eq!(
        coverage_at(
            super::cooked::embedded(&scene, &[0], row).expect("embedded frame"),
            &gpu,
            view,
            [128; 2],
            1.0,
            true
        ),
        Some(52.0 * 52.0)
    );
    scene.sheets[0].sampling = SpriteSampling::Smooth;
    assert_eq!(
        coverage_at(
            super::cooked::embedded(&scene, &[0], row).expect("embedded frame"),
            &gpu,
            view,
            [128; 2],
            1.0,
            true
        ),
        Some(51.0 * 51.0)
    );
    scene.sheets[0].tiles.push(0);
    assert_eq!(
        coverage_at(
            super::cooked::embedded(&scene, &[0], row).expect("embedded frame"),
            &gpu,
            view,
            [128; 2],
            1.0,
            true
        ),
        Some(48.0 * 48.0)
    );
}

#[test]
fn identical_order_reuses_the_resident_buffer_on_a_new_tick() {
    let mut resident = Vec::new();
    for (order, expected) in [
        (&[2, 0, 3][..], 12),
        (&[2, 0, 3], 0),
        (&[], 0),
        (&[2, 0, 3], 0),
        (&[3, 0, 2], 12),
        (&[3, 2], 8),
    ] {
        let mut writes = 0;
        let bytes = super::upload_order(order, &mut resident, |bytes| {
            assert_eq!(bytemuck::cast_slice::<u32, u8>(order), bytes);
            writes += 1;
        });
        assert_eq!((writes, bytes), (usize::from(expected > 0), expected));
    }
}

pub(in crate::sprite) fn verify_shader_uploads(
    caps: &crate::capabilities::DeviceContext,
    queue: &wgpu::Queue,
    mut scene: super::SpriteScene,
) {
    use crate::{
        hook::HookValue,
        sprite::{SpritePictureShader, SpriteShader, graph::PreparedSprites},
    };
    let prepare = |scene| pollster::block_on(PreparedSprites::prepare(caps, queue, scene)).unwrap();
    assert!(prepare(scene.clone()).sprites.hooks.is_none());
    let shader = |prefix: &str, gain: &str| {
        SpriteShader::new(
            "values",
            &format!(
                "{prefix} fn shade_sprite(s:SpriteSample)->vec4f {{return s.color * {gain};}}"
            ),
        )
        .unwrap()
    };
    let inputs = "struct Inputs { level:f32 }";
    scene.set_shaders(vec![
        shader("", "1.0"),
        shader("", "thrum.scene_time"),
        shader(inputs, "inputs.level"),
        shader(inputs, "inputs.level * thrum.time"),
    ]);
    let mut prepared = prepare(scene.clone());
    let pass = &mut prepared.sprites;
    let mut upload = |slot, time, scene_time, level| {
        pass.select_shader(slot);
        let hooks = pass.hooks.as_mut().unwrap();
        assert_eq!(hooks.value_group().is_some(), matches!(slot, Some(1..)));
        hooks.upload(
            queue,
            SpritePictureShader {
                time,
                scene_time,
                inputs: &[HookValue {
                    name: "level",
                    components: 1,
                    value: [level, 0.0, 0.0, 0.0],
                }],
            },
            &scene,
        )
    };
    assert_eq!(upload(None, 1.0, 1.0, 0.5), 0);
    assert_eq!(upload(Some(0), 2.0, 2.0, 0.5), 0);
    assert_eq!(upload(Some(1), 3.0, 3.0, 0.5), 16);
    assert_eq!(upload(Some(1), 4.0, 3.0, 1.0), 0);
    assert_eq!(upload(Some(2), 5.0, 4.0, 0.5), 256);
    assert_eq!(upload(Some(2), 6.0, 5.0, 0.5), 0);
    assert_eq!(upload(Some(3), 7.0, 6.0, 0.5), 272);
    assert_eq!(upload(Some(3), 8.0, 7.0, 0.5), 16);
    assert_eq!(upload(None, 9.0, 8.0, 1.0), 0);
    assert_eq!(upload(Some(2), 10.0, 9.0, 1.0), 256);
}
