//! Test the water's direct Sun separately from its sky illumination on Metal.
#[cfg(target_os = "macos")]
use crate::support;

#[cfg(target_os = "macos")]
use crate::support::optics::{EXTENT, Rig, attach, camera, sun, water};
#[cfg(target_os = "macos")]
use thrum_render::atmosphere::SunOpticalDepth;

#[cfg(target_os = "macos")]
fn capture(gpu: &thrum_test_support::Gpu, tau: Option<f32>, optics: bool) -> Vec<[f32; 3]> {
    let provider = tau.map(|tau| {
        SunOpticalDepth::new(
            [2, 2],
            &[tau; 4],
            50.0,
            [-5000.0, -5000.0, 5000.0, 5000.0],
            0.01,
            1,
        )
        .expect("uniform stand-in optical depth")
    });
    let view = camera([0.0, 2.0, 0.0], [0.0, 0.1, 5.0], 1.15, 1.0 / 16384.0);
    let mut rig = Rig::new(gpu, &view, sun(2.0, 0.000_01), &[], provider);
    attach(&mut rig, water(None, optics));
    rig.scene_colour().1
}

thrum_test_support::macos_gpu_test! {
fn haze_at_the_horizon_covers_the_wet_part_of_one_pixel() {
    let Some(gpu) = thrum_test_support::gpu("water horizon", Some(wgpu::Backend::Metal)) else { return };
    let fov = 1.15_f32;
    let [width, height] = EXTENT.map(|n| n as usize);
    let half = (0.5 * fov).tan() / height as f32;
    // The central ray moves from 40 km to 2 km away. The wet part
    // of the footprint changes by less than a tenth of a pixel.
    let readings = [0.00005_f32, 0.001].map(|slope| {
        let pitch = half.atan() - slope.atan();
        let view = camera([0., 2., 0.], [0., 2. + pitch.tan() * 10., 10.], fov, 1. / 16384.);
        let mut rig = Rig::new(&gpu, &view, sun(2., 0.000_03), &[], None);
        let spectrum = thrum_sea_model::Spectrum {
            long: Vec::new(),
            cascades: [160., 37., 9.].map(|span| thrum_sea_model::Cascade::new(span, &[]).expect("no resolved swell")),
            tail_slope_variance: 0.02,
        };
        let profile = thrum_water::Profile {
            optics: Some(thrum_water::Optics::default()),
            ..Default::default()
        };
        attach(&mut rig, support::optics::water_with_spectrum(None, profile, spectrum));
        let (_, pixels) = rig.scene_colour();
        let centre = height / 2 * width + width / 2;
        let [sky, sea, near] = [centre - width, centre, centre + width].map(|i| pixels[i][1]);
        eprintln!("{} m central ray, green radiance {sky} / {sea} / {near}", 2. / slope);
        assert!(near > 0. && sky > 1.5 * near);
        (sea - near) / (sky - near)
    });
    assert!(readings.iter().all(|v| (0.0..0.2).contains(v)), "unfiltered haze: {readings:?}");
    assert!((readings[0] - readings[1]).abs() < 0.05, "horizon jumped: {readings:?}");
}
}

thrum_test_support::macos_gpu_test! {
fn cloud_factor_is_linear_in_direct_sun_and_keeps_sky_light() {
    let Some(gpu) = thrum_test_support::gpu("water cloud factor", Some(wgpu::Backend::Metal)) else { return };
    let absent = capture(&gpu, None, true);
    let clear = capture(&gpu, Some(0.0), true);
    let half = capture(&gpu, Some(std::f32::consts::LN_2), true);
    let shade = capture(&gpu, Some(16.0), true);
    // Exclude the far horizon beyond 32 km, where the cloud-capable sky uses
    // the scene's extended aerial path. At fixed scale all terms are linear.
    let start = (EXTENT[0] * (EXTENT[1] * 3/4)) as usize;
    assert_eq!(&absent[start..], &clear[start..]);
    let mut affected = 0;
    for ((clear, half), shade) in clear[start..].iter().zip(&half[start..]).zip(&shade[start..]) {
        for ((&clear, &half), &shade) in clear.iter().zip(half).zip(shade) {
            if clear - shade > 0.0003 {
                let actual = (half-shade)/(clear-shade);
                assert!((actual-0.5).abs() < 0.03, "attenuation must be applied once: {clear} {half} {shade}, fraction {actual}");
                assert!(shade > 0.0, "indirect sky light remains under shade");
                affected += 1;
            }
        }
    }
    assert!(affected > 100, "direct sunlight must contribute in the inspected region");
}
}

#[cfg(target_os = "macos")]
fn foam_capture(gpu: &thrum_test_support::Gpu, tau: f32, foam: bool) -> Vec<[f32; 3]> {
    use std::time::Duration;
    use support::Fixture;
    use thrum_render::{runtime::CaptureLimits, synthetic::CaptureSource};
    use thrum_scene_kit::sky::{Camera, ContentStatus, Controls, FixtureScene, Look};
    use thrum_water::foam::Hull;

    let mut water = water(Some((-1000.0, [-2.0; 2], 4.0)), true);
    let births = foam.then(|| water.enable_foam([5.0, 0.0]).expect("foam on mapped water"));
    let report = water.report();
    let field = SunOpticalDepth::new(
        [2, 2],
        &[tau; 4],
        50.0,
        [-5000.0, -5000.0, 5000.0, 5000.0],
        0.01,
        1,
    )
    .expect("uniform field");
    let game = FixtureScene::new(
        Controls::new(),
        Camera::look_at([0.0, 2.0, 0.0], [0.0, 0.0, 5.0], 65.0),
        |_, sky| {
            sky.sun_elevation_degrees = 68.0;
            sky.sun_azimuth_degrees = 90.0;
        },
    )
    .with_look(Look::reference())
    .with_ground(None)
    .with_sun_optical_depth(field)
    .with_tick_duration(Duration::from_nanos(16_666_667))
    .expect("step")
    .with_fixed_update_endpoint(move |tick, _| {
        if let Some(births) = &births {
            births.post(
                tick.tick,
                [Hull {
                    place: [0.0, 3.0],
                    forward: [0.0, 1.0],
                    extent: [1.8, 0.65],
                    velocity: [0.0, 8.0],
                    drag_power: 30_000.0,
                }],
            );
        }
    })
    .with_contribution(Box::new(water), || ContentStatus::Drawn(1));
    let mut fixture = Fixture::from_game(gpu, EXTENT, game, report);
    for tick in 0..32 {
        fixture.frame_without_timings(f64::from(tick) / 60.0);
    }
    fixture
        .host
        .enable_submitted_capture_from(1, CaptureLimits::default(), CaptureSource::SceneLinear)
        .expect("scene-linear tap");
    fixture.frame_without_timings(32.0 / 60.0);
    let image =
        thrum_test_support::wait::until("foam shade readback", Duration::from_secs(30), || {
            fixture.device.poll(wgpu::PollType::Poll).expect("device");
            fixture.host.try_submitted_image().expect("image")
        });
    let exposure = f32::from_bits(image.exposure_gpu_words.expect("exposure provenance")[0]);
    image
        .rgba
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| {
            std::array::from_fn(|channel| {
                let lane = 2 * channel;
                support::half_value(u16::from_le_bytes([p[lane], p[lane + 1]])) / exposure
            })
        })
        .collect()
}

thrum_test_support::macos_gpu_test! {
fn the_foam_residual_at_half_sun_keeps_its_sky_term() {
    let Some(gpu) = thrum_test_support::gpu("lit whitewater", Some(wgpu::Backend::Metal)) else { return };
    let [lit, half, shaded] = [0.0, std::f32::consts::LN_2, 16.0].map(|tau| {
        let bare = foam_capture(&gpu, tau, false);
        let foam = foam_capture(&gpu, tau, true);
        foam.into_iter().zip(bare).map(|(foam, bare)| foam[0]-bare[0]).collect::<Vec<_>>()
    });
    let mut changed = 0;
    for ((&lit, &half), &shaded) in lit.iter().zip(&half).zip(&shaded) {
        if lit - shaded > 500.0 && shaded > 50.0 {
            let fraction = (half-shaded)/(lit-shaded);
            assert!((fraction - 0.5).abs() < 0.055, "whitewater path factor {fraction}: {lit} {half} {shaded}");
            changed += 1;
        }
    }
    assert!(changed > 40, "whitewater surplus under the sky and Sun in {changed} pixels");
}
}
