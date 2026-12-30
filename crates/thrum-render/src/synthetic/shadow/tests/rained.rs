//! Where the rain reaches: what the light step reads against what was drawn along the drops.

use super::nested::{box_at, observe_using, receiver_observer, scene};
use super::*;
use crate::contribution::SunLayerKey;
use crate::synthetic::Rain;

const STANDING: [std::ops::Range<u32>; 2] = [0..1, 3..4];

fn rain(lean: f32) -> Rain {
    Rain {
        from: [lean, 1.0, 0.0],
        wet: 1.0,
        falling: 0.6,
        seconds: 3.0,
        ..Rain::default()
    }
}

/// A walker, a crate that somebody carries and, last, a roof over level ground.
fn yard(lean: f32) -> crate::synthetic::SyntheticScene {
    let mut yard = scene(4);
    yard.instances[0] = box_at(0, Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 1.0, 200.0));
    yard.instances[1] = box_at(1, Vec3::new(-8.0, 3.0, -8.0), Vec3::new(4.0, 0.2, 4.0));
    yard.instances[2] = box_at(2, Vec3::new(-8.0, 1.0, 8.0), Vec3::splat(1.0));
    yard.instances[3] = box_at(3, Vec3::new(8.0, 3.0, -8.0), Vec3::new(6.0, 0.2, 6.0));
    yard.rain = Some(STANDING);
    yard.view = yard.view.with_rain(Some(rain(lean))).unwrap();
    yard
}

#[test]
fn a_roof_of_the_level_keeps_the_rain_off_and_a_walker_does_not_gpu() {
    let Some((device, queue)) = observer::device("where the rain reaches", None) else {
        return;
    };
    for sun_shadows in [true, false] {
        let open = |lean: f32, points: &[Vec3]| {
            let source = receiver_observer(
                points,
                "result[id.x] = rain_reach(receiver.position, vec3(0.0, 1.0, 0.0)).open
                + 0.0 * mapped_sun_visibility(vec3(0.0), receiver);",
            );
            let source = format!(
                "{}\n{}\n{source}",
                crate::shaders::wgsl!("synthetic/forward/rain_rings.wgsl"),
                crate::shaders::wgsl!("synthetic/forward/rain.wgsl")
            );
            let mut scene = yard(lean);
            scene.sun_shadows = sun_shadows;
            observe_using(
                &device,
                &queue,
                &scene,
                Vec3::new(0.3, 0.8, 0.2).normalize(),
                &observer::pipeline(&device, &source),
                u32::try_from(points.len()).unwrap(),
            )
        };
        let ground = |x: f32, z: f32| Vec3::new(x, 0.0, z);
        let under_the_roof = ground(8.0, -8.0);
        let on_the_roof = Vec3::new(8.0, 3.1, -8.0);
        let points = [
            ground(0.0, 4.0),
            under_the_roof,
            on_the_roof,
            // Under what a walker holds up, and beyond where anything is looked at.
            ground(-8.0, -8.0),
            ground(90.0, 0.0),
        ];
        assert_eq!(open(0.0, &points), [1.0, 0.0, 1.0, 1.0, 1.0]);
        // The rain comes from the right at 45 degrees and blows three metres in under the eaves.
        let blown = open(
            1.0,
            &[ground(9.5, -8.0), ground(6.5, -8.0), ground(3.0, -8.0)],
        );
        assert_eq!(blown, [1.0, 0.0, 0.0]);
    }
}

#[test]
fn the_fitted_weather_reaches_each_shader_field_without_changing_the_sky() {
    use crate::abi::{ENVIRONMENT_LIGHT_WGSL, light::EnvironmentLight};
    use bytemuck::bytes_of;
    use thrum_test_support::records::packed;

    let storm = Rain {
        from: [0.4, 1.0, -0.2],
        wet: 0.11,
        falling: 0.22,
        seconds: 47.0,
        temperature: -3.0,
        snow: 0.33,
        ice: 0.44,
        melt: 0.55,
        dust: 0.66,
        detail: 2.0,
        wind: [7.0, -8.0],
        travel: [19.0, 20.0],
        flash: [21.0, 22.0, 23.0, 0.77],
        shelter_active: true,
    };
    let view = SyntheticView::default().with_rain(Some(storm)).unwrap();
    let mut inputs = fit_inputs(&view, (&[], None), Vec3::Y);
    inputs.rain = Some(Rained {
        standing: Standing::new(&STANDING),
        now: view.rain(),
    });
    let weather = inputs.fit(None).unwrap().weather;

    // The atmosphere writes the prefix on the GPU. Give each coefficient a
    // different value before applying the same CPU upload as a rainy frame.
    let mut next = 30.0_f32;
    let sky = EnvironmentLight {
        horizontal_irradiance: [101.0, 102.0, 103.0, 1.0],
        sky_diffuse: std::array::from_fn(|_| {
            std::array::from_fn(|_| {
                next += 1.0;
                next
            })
        }),
        weather: bytemuck::Zeroable::zeroed(),
    };
    let mut frame = sky;
    bytemuck::bytes_of_mut(&mut frame)[usize::try_from(crate::abi::light::SKY_BYTES).unwrap()..]
        .copy_from_slice(bytes_of(&weather));
    packed(
        "EnvironmentLight",
        ENVIRONMENT_LIGHT_WGSL,
        bytes_of(&frame),
        &[
            (
                "horizontal_irradiance",
                bytes_of(&sky.horizontal_irradiance),
            ),
            ("sky_diffuse", bytes_of(&sky.sky_diffuse)),
            ("weather", bytes_of(&weather)),
        ],
    );

    let toward = storm.toward();
    let shelter = Raster {
        size: SHADOW_RAIN_SIZE,
        ..Raster::cascade(0, 32.0)
    }
    .fit(inputs.receivers.shelter.center, toward, None, inputs.store)
    .unwrap();
    packed(
        "WeatherFrame",
        ENVIRONMENT_LIGHT_WGSL,
        bytes_of(&frame.weather),
        &[
            ("rain_view_proj", bytes_of(&shelter.matrix.to_cols_array())),
            (
                "rain_metrics",
                bytes_of(&shelter.metrics(32.0, inputs.store)),
            ),
            ("rain_from", bytes_of(&toward.extend(0.66).to_array())),
            ("rain_state", bytes_of(&[0.11_f32, 0.22, 47.0, -3.0])),
            ("weather_surface", bytes_of(&[0.33_f32, 0.44, 0.55, 2.0])),
            ("weather_wind", bytes_of(&[7.0_f32, -8.0, 19.0, 20.0])),
            ("weather_flash", bytes_of(&storm.flash)),
        ],
    );
}

#[test]
fn a_scene_draws_what_stands_in_the_rain_only_while_it_is_wet() {
    let wet = yard(0.4);
    let fit = |view: &SyntheticView| {
        let mut inputs = fit_inputs(view, (&wet.instances, None), Vec3::Y);
        inputs.rain = Some(Rained {
            standing: Standing::new(&STANDING),
            now: view.rain(),
        });
        inputs.fit(None).unwrap()
    };
    let raining = fit(&wet.view);
    let raster = raining.sheets(false)[kept::RAINED].unwrap();
    // A drop's way through the view is a point.
    let from = Vec3::new(0.4, 1.0, 0.0);
    let way = raster.matrix.transform_vector3(from);
    assert!(way.truncate().length() < 1e-6 && way.z > 0.0, "{way}");
    let keys: Vec<_> = raining
        .main_layers(false)
        .as_slice()
        .iter()
        .map(|layer| layer.key)
        .collect();
    assert_eq!(keys, [SunLayerKey::Height, SunLayerKey::Rain]);
    let dry = fit(&wet.view.with_rain(None).unwrap());
    assert!(dry.sheets(true)[kept::RAINED].is_none());
    assert_eq!(dry.matrices, raining.matrices);
}
