//! A low Sun casts one refracted shadow in the bed and the water above it.
#[cfg(target_os = "macos")]
use crate::support;

#[cfg(target_os = "macos")]
const STATIONS: [f32; 12] = [
    -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0, -17.0,
];

thrum_test_support::macos_gpu_test! {
fn the_refracted_shadow_agrees_at_the_window_centre() {
    check_refracted_shadow(0.02);
}
}

thrum_test_support::macos_gpu_test! {
fn the_refracted_shadow_agrees_in_the_window_fade() {
    check_refracted_shadow(8.0);
}
}

thrum_test_support::macos_gpu_test! {
fn the_refracted_shadow_agrees_outside_the_window() {
    check_refracted_shadow(11.0);
}
}

thrum_test_support::macos_gpu_test! {
fn a_cast_shadow_widens_over_deep_water_and_stays_close_under_a_sunk_panel() {
    use support::optics::{EXTENT, Panel, Rig, attach, camera, water_configured};
    use thrum_render::{atmosphere::AtmosphereFrame, synthetic::FrameLighting};
    use thrum_water::Profile;

    let Some(gpu) = thrum_test_support::gpu("submerged penumbra", Some(wgpu::Backend::Metal)) else {
        return;
    };
    let light = FrameLighting::Atmosphere(
        AtmosphereFrame::new([0.002, 1.0, 0.003], 80_000.0, [1.0; 3], 1.0, 1).unwrap(),
    );
    let row = |depth: f32, gap: Option<f32>| {
        let view = camera([0., 0.53 - depth, 0.], [0., -depth, 0.001], 1.34, 1.);
        let bed = Panel {
            centre: [0., -depth - 0.02, 0.],
            half_size: [3., 0.02, 3.],
            radiant: false,
        };
        let plate = Panel {
            centre: [0., gap.unwrap_or_default() - depth, 0.],
            half_size: [0.24, 0.02, 3.],
            radiant: false,
        };
        let water = water_configured(None, Profile { caustics: true, ..Profile::default() });
        let panels = [bed, plate];
        let mut rig = Rig::with_scene(
            support::device(&gpu.fresh_adapter()),
            &view,
            light,
            if gap.is_some() { &panels } else { &panels[..1] },
            None,
            EXTENT,
            |scene| {
                scene.sun_shadows = true;
                scene.sun_path = water.sun_path_provider();
            },
        );
        attach(&mut rig, water);
        let width = EXTENT[0] as usize;
        let y = EXTENT[1] as usize / 2;
        let (_, image) = rig.scene_colour();
        image[y * width..(y + 1) * width].iter().map(|p| p[1]).collect::<Vec<_>>()
    };
    let width = |depth: f32, gap| {
        let lit = row(depth, None);
        let dark = row(depth, Some(gap));
        let middle = dark.len() / 2;
        let loss = 1. - dark[middle] / lit[middle];
        let edges = dark.iter().zip(&lit)
            .map(|(a, b)| (1. - a / b) / loss)
            .filter(|&v| v > 0.2 && v < 0.8)
            .count();
        eprintln!("depth {depth} m, blocker gap {gap} m: centre loss {loss:.3}, partial coverage at {edges} pixels");
        assert!(loss > 0.18, "no shadow on the bed");
        edges
    };
    let shallow = width(1.0, 1.2);
    let deep = width(6.0, 6.2);
    let close = width(6.0, 0.68);
    assert!(deep >= 2 * shallow + 2 && deep >= 2 * close + 2,
        "the same blocker covers {shallow}, {deep}, {close} edge pixels");
}
}

// Keep the three camera positions separate so the workspace gate can time each one.
#[cfg(target_os = "macos")]
fn check_refracted_shadow(offset: f32) {
    use support::optics::{EXTENT, Panel, Rig, attach, camera, water_configured};
    use thrum_render::{atmosphere::AtmosphereFrame, synthetic::FrameLighting};
    use thrum_test_support::readback::{Mip, texture};
    use thrum_water::{Optics, Profile};

    let Some(gpu) = thrum_test_support::gpu("refracted Sun shadow", Some(wgpu::Backend::Metal))
    else {
        return;
    };
    let angle = 20.0_f32.to_radians();
    let direction = [angle.cos(), angle.sin(), 0.0];
    let light = FrameLighting::Atmosphere(
        AtmosphereFrame::new(direction, 80_000.0, [1.0; 3], 1.0, 1).expect("low Sun lighting"),
    );
    let view_at = |x| camera([x, -5.75, offset], [x, -6.0, 0.0], 0.65, 1.0);
    let bed = Panel {
        centre: [-7.0, -6.02, 0.0],
        half_size: [28.0, 0.02, 12.0],
        radiant: false,
    };
    let caster = Panel {
        centre: [0.0, 0.25, 0.0],
        half_size: [1.25, 0.1, 12.0],
        radiant: false,
    };
    let render = |caster_on, divisor: Option<u32>| {
        let shafts = divisor.is_some();
        let mut water = water_configured(
            None,
            Profile {
                caustics: true,
                shafts,
                optics: shafts.then_some(Optics::default()),
                underwater: shafts,
                deep_scatter: [0.025, 0.075, 0.13],
                ..Profile::default()
            },
        );
        let witness = water.tap_shafts();
        // The camera passes beneath this second panel on the same flat bed.
        // Its shadow is clear of the above-water panel's entire footprint.
        let submerged = Panel {
            centre: [4.0, -5.4, 0.0],
            half_size: [0.22, 0.02, 12.0],
            radiant: false,
        };
        let panels = [bed, caster, submerged];
        let mut rig = Rig::with_scene(
            support::device(&gpu.fresh_adapter()),
            &view_at(STATIONS[0]),
            light,
            if caster_on { &panels } else { &panels[..1] },
            None,
            EXTENT,
            |scene| {
                scene.sun_shadows = true;
                scene.sun_path = water.sun_path_provider();
            },
        );
        attach(&mut rig, water);
        rig.host
            .set_quality_knob("water.caustic_cell_scale", 3)
            .expect("caustic cell scale knob");
        rig.host
            .set_quality_knob("water.caustic_rungs", 5)
            .expect("caustic rungs knob");
        if let Some(divisor) = divisor {
            rig.host
                .set_quality_knob("water.shaft_resolution_divisor", divisor)
                .expect("shaft resolution divisor knob");
        }
        let mut station = |x| {
            rig.host.source_mut().view = view_at(x);
            if let Some(divisor) = divisor {
                let sample = rig.frame();
                let image = witness.texture().expect("submitted shaft texture");
                let [width, height] = sample.render_extent;
                let x = width.div_ceil(divisor).min(image.width()) / 2;
                let y = height.div_ceil(divisor).min(image.height()) / 2;
                let center = (u64::from(y) * u64::from(image.width()) + u64::from(x)) * 8;
                let bytes = texture(
                    &rig.device,
                    &rig.queue,
                    &image,
                    Mip::level(0),
                    center..center + 8,
                );
                support::half_value(u16::from_le_bytes([bytes[2], bytes[3]]))
            } else {
                let (_, color) = rig.scene_colour();
                let [width, height] = EXTENT;
                color[(height / 2 * width + width / 2) as usize][1]
            }
        };
        let bed = STATIONS.map(&mut station);
        if caster_on && !shafts {
            let air = submerged.centre[0] - 0.6 / angle.tan();
            let bent = submerged.centre[0] - 0.6 * (direction[0] / 1.333).asin().tan();
            let clear = station(5.0);
            let shade = station(bent);
            assert!(
                clear > 0.0 && shade < clear * 0.65,
                "no shade under water: {shade} vs {clear}"
            );
            for lit in [station(air), station(air.midpoint(bent))] {
                assert!(
                    (lit - clear).abs() < clear * 0.1,
                    "false air-ray shadow: {lit} vs {clear}"
                );
            }
        }
        bed
    };
    let (bed_x, bed_samples) = shadow_centre(render(false, None), render(true, None));
    let tolerance = 0.45;
    eprintln!("distances along bed: {STATIONS:?}");
    eprintln!("loss of direct light on bed: {bed_samples:?}");
    for divisor in [2, 4] {
        let (water_x, water_samples) =
            shadow_centre(render(false, Some(divisor)), render(true, Some(divisor)));
        eprintln!(
            "camera Z={offset} m, shaft divisor={divisor}, bed shadow x={bed_x:.3} m, signed water shadow x={water_x:.3} m, tolerance={tolerance} m"
        );
        eprintln!("loss of scattered light over bed: {water_samples:?}");
        assert!(
            (bed_x - water_x).abs() < tolerance,
            "bed and water shadows diverged at divisor {divisor}"
        );
    }
}

#[cfg(target_os = "macos")]
fn shadow_centre(clear: [f32; 12], shadow: [f32; 12]) -> (f32, [f32; 12]) {
    let differences = std::array::from_fn(|index| clear[index] - shadow[index]);
    let strongest = differences.into_iter().fold(0.0, f32::max);
    assert!(strongest > 0.0001, "no submitted shadow: {differences:?}");
    // The bed extends beyond the near refracted view. If its vertices are
    // clamped at the depth planes it can shadow itself, then become brighter
    // when an above-water panel takes its place in the map.
    assert!(
        differences.iter().all(|&loss| loss >= -0.1 * strongest),
        "adding a blocker brightened the path: {differences:?}"
    );
    assert!(
        differences[11].abs() < strongest * 0.1,
        "shadow followed the Sun's air ray"
    );
    let mut weighted = 0.0;
    let mut weight = 0.0;
    for (x, difference) in STATIONS.into_iter().zip(differences) {
        if difference > strongest * 0.5 {
            weighted += x * difference;
            weight += difference;
        }
    }
    assert!(
        weight > strongest * 1.5,
        "shadow occupies fewer than two stations"
    );
    (weighted / weight, differences)
}
