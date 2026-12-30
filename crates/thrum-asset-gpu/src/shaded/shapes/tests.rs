//! The previous value of a shader belongs to the eye that submitted it.
use super::*;
use thrum_render::{
    contribution::{EffectTime, FeatureDraw, LampsReached, RenderFeature, SunLayers},
    hook::{HookValue, SurfacePicture, SurfaceShader, SurfaceShaders},
    synthetic::{ForwardObservationRequest, PreparedSynthetic, SyntheticScene},
};

#[test]
fn a_parked_shape_keeps_its_own_surface_clock_and_values() {
    let Some(thrum_test_support::Opened { device, queue, .. }) = thrum_test_support::open(
        "a_parked_shape_keeps_its_own_surface_clock_and_values",
        None,
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let file = r"
struct Inputs { lift: f32, }
const REACH = 1.0;
fn move_surface(sample: PointSample) -> vec3<f32> {
    return sample.normal * inputs.lift * sin(thrum.time);
}
fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
    let shaders = SurfaceShaders::new(vec![SurfaceShader::new("assets/move.wgsl", file).unwrap()]);
    let mut scene = SyntheticScene::grid(1).unwrap();
    scene.surfaces = Some(shaders.clone());
    let prepared =
        pollster::block_on(PreparedSynthetic::prepare(&device, &queue, 1, &scene)).unwrap();
    let mut shapes = ShadedShapes::default();
    let (surface, _) =
        prepared.scene_surface_with_observation(&queue, ForwardObservationRequest::NONE, &shapes);
    shapes.rebuild(&surface).unwrap();
    let mut parked = ShapeView::default();
    let picture = |shapes: &mut ShadedShapes, time: f32, commit: bool, new_first: bool| {
        shaders.show(SurfacePicture {
            time,
            scene_time: time * 2.,
            glow: [1.; 2],
        });
        shaders.give(
            0,
            &[HookValue {
                name: "lift",
                components: 1,
                value: [time, 0., 0., 0.],
            }],
        );
        let transform = Mat4::IDENTITY.to_cols_array_2d();
        let kept = ShadedRow {
            slot: 1,
            life: 1,
            material: 0,
            worn: Worn::default(),
            audience: u8::MAX,
            transform,
            casts_shadow: true,
            two_sided: false,
            mesh_box: [[-1.; 3], [1.; 3]],
            indices: 0..36,
            base_vertex: 0,
        };
        let rows = [
            ShadedRow {
                slot: 0,
                ..kept.clone()
            },
            kept,
        ];
        shapes.place_shaded(if new_first { &rows } else { &rows[1..] });
        shapes.place(&ContributionFrame {
            view_id: thrum_render::history::RenderViewId::PRIMARY,
            time: EffectTime {
                epoch: 1,
                timeline: 1,
                tick: 0,
                tick_duration: std::time::Duration::from_secs(1),
                alpha: 1.,
                display_phase: 1.,
                capture: !commit,
            },
            exposure_side: 0,
            environment: None,
            view_proj: transform,
            unjittered_view_proj: transform,
            sun_casters: None,
            sun_layers: SunLayers::default(),
            lamps: LampsReached::default(),
            render_extent: [64; 2],
            view_uniform_offset: 0,
            camera: [0.; 3],
            generation: 1,
            history_reset: false,
        });
        let held = shapes.held.as_ref().unwrap();
        let values = &held.values;
        // The last transform always belongs to slot 1. Its high word names
        // the pair of current and previous shader values read by the vertex.
        let row = held.data.last().unwrap()[0].to_bits() >> 16;
        let (data, width, before) = super::super::programs::inspection::recorded(values);
        let offset = usize::try_from(row).unwrap() * width + width / 2;
        let old = f32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap());
        let previous = before.time;
        shapes.submitted(commit);
        (previous, old)
    };
    picture(&mut shapes, 1., true, false);
    shapes.exchange_view(&mut parked);
    picture(&mut shapes, 2., true, false);
    shapes.exchange_view(&mut parked);
    assert_eq!(picture(&mut shapes, 3., false, false), (1., 1.));
    shapes.exchange_view(&mut parked);
    assert_eq!(picture(&mut shapes, 4., true, false), (2., 2.));
    shapes.exchange_view(&mut parked);
    assert_eq!(picture(&mut shapes, 5., true, false), (1., 1.));
    // A newcomer can wear the same material before the kept shape. Its
    // missing history must never replace that shape's previous input.
    assert_eq!(picture(&mut shapes, 6., true, true), (5., 5.));
}

#[test]
fn only_casters_missing_from_this_preparation_lose_their_old_bounds() {
    fn shape(slot: u32, casts: bool) -> Placed {
        let low = slot as f32;
        let bounds = ShadowBounds::new([low; 3], [low + 1.0; 3]).unwrap();
        Placed {
            row: ShadedRow {
                slot,
                life: 1,
                material: 0,
                worn: Worn::default(),
                audience: u8::MAX,
                transform: Mat4::IDENTITY.to_cols_array_2d(),
                casts_shadow: casts,
                two_sided: false,
                mesh_box: bounds.corners(),
                indices: 0..36,
                base_vertex: 0,
            },
            bounds,
            finish: Finish::WHOLE,
            secondary: [false; SecondaryViewSlot::MAX_COUNT],
            main: true,
            casts,
            swayed: None,
        }
    }

    let lost = |shapes: &ShadedShapes| {
        shapes
            .lost_casters()
            .map(|bounds| bounds.corners()[0][0])
            .collect::<Vec<_>>()
    };
    let mut shapes = ShadedShapes::default();
    shapes
        .placed
        .extend((0..4096).map(|slot| shape(slot, slot != 3)));
    shapes.submitted(true);
    assert_eq!(shapes.lost_casters().count(), 0);

    // Slot 0 leaves, 1 changes hands, 2 stops casting and 3 begins.
    shapes.clear_placed();
    for slot in (1..4096).rev() {
        let mut now = shape(slot, slot != 2);
        if slot == 1 {
            now.row.life += 1;
        }
        let previous = now.match_slot(&mut shapes.before, false);
        assert_eq!(previous.is_some(), slot != 1);
        shapes.placed.push(now);
    }
    let expected = shapes
        .before
        .keys()
        .filter(|&&slot| matches!(slot, 0 | 2))
        .map(|&slot| slot as f32)
        .collect::<Vec<_>>();
    assert_eq!(lost(&shapes), expected);
    shapes.submitted(false);
    assert_eq!(lost(&shapes), expected);
    let mut parked = ShapeView::default();
    shapes.exchange_view(&mut parked);
    assert_eq!(shapes.lost_casters().count(), 0);
    shapes.exchange_view(&mut parked);
    assert_eq!(lost(&shapes), expected);

    // A history reset replaces the one remaining caster and retires all others.
    shapes.clear_placed();
    let reset = shape(7, true);
    assert!(reset.match_slot(&mut shapes.before, true).is_none());
    shapes.placed.push(reset);
    assert_eq!(shapes.lost_casters().count(), 4094);

    // Empty preparation after a discard must retire that last caster too.
    shapes.clear_placed();
    assert_eq!(shapes.lost_casters().count(), 4095);
    shapes.submitted(true);
    assert_eq!(shapes.lost_casters().count(), 0);
}
