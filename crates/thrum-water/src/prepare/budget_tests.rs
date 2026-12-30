//! The river with a lake survey, reflections and rain costs more than the shore on its own.
use std::sync::{Arc, Mutex};
use thrum_render::{atmosphere::SunOpticalDepth, capabilities::DeviceContext, synthetic::Rain};
use thrum_sea_model::{Cascade, Component, Spectrum};
use thrum_test_support::frame::fixture::{Clock, QUERY_EXTENT, query_host, query_host_with};
use thrum_water_model::{
    Bed, Body, BodyKind, Chart, ChartSamples, FlowBands, FlowBandsProfile, FlowSample, Gauge, Map,
    Profile, River, Stage,
};

const WIDTH: usize = 17;
const SIZE: usize = WIDTH * WIDTH;
const STAGE: Stage = Stage {
    min: 0.,
    max: 0.,
    value: 0.,
};

fn bend() -> Map {
    let footprint: Vec<_> = (0..SIZE)
        .map(|i| (3..WIDTH - 3).contains(&(i % WIDTH)) && (3..WIDTH - 3).contains(&(i / WIDTH)))
        .collect();
    let bed = Bed::new(
        [-8.; 2],
        1.,
        [WIDTH; 2],
        footprint
            .iter()
            .map(|wet| if *wet { -3. } else { 4. })
            .collect(),
    )
    .expect("bed");
    let levels: Vec<_> = (0..SIZE)
        .map(|i| 0.6 - 0.007 * f64::from(u32::try_from(i / WIDTH).expect("row")))
        .collect();
    let currents = vec![[0., 1.4]; SIZE];
    let chart = Chart {
        levels: levels.clone(),
        currents: currents.clone(),
        footprint,
        ends: vec![],
    };
    let mut map = Map::prepare(
        bed,
        vec![Body {
            name: "reach".into(),
            kind: BodyKind::Chart(chart),
            stage: STAGE,
            level: 0.,
            fetch: 30_000.,
            gains: [1.; 4],
        }],
        Profile {
            margin_height: 0.8,
            swash_ratio: 0.7,
        },
    )
    .expect("water body");
    map.add_river(River {
        name: "bend".into(),
        gauges: vec![0.],
        gauge: Gauge::Stage(STAGE),
        charts: vec![ChartSamples {
            body: 0,
            samples: vec![FlowSample {
                levels,
                currents,
                loss: vec![0.; SIZE],
                gains: vec![[0.84, 0.96]; SIZE],
            }],
            wetting: vec![],
        }],
    })
    .expect("river");
    map.set_flow_bands(Some(
        FlowBands::new(FlowBandsProfile::default()).expect("flow bands"),
    ));
    let empty = thrum_water_model::LakeCut {
        id: 0,
        sill: f32::MAX,
        margin: f32::MAX,
        river: f32::NEG_INFINITY,
    };
    let mut cuts = vec![empty; SIZE];
    cuts[SIZE / 2] = thrum_water_model::LakeCut {
        id: 1,
        sill: 0.25,
        margin: 0.,
        river: 0.5,
    };
    map.install_lakes(cuts).expect("lake survey");
    map
}

#[test]
fn the_assembled_river_stays_under_the_first_picture_limit() {
    let (device, queue) = thrum_test_support::device_without_gpu();
    let caps = DeviceContext::capture_device(&device, 1);
    let [clear, wet] = [false, true].map(|weather| {
        let clock = Clock::new(false);
        let (mut host, _target) = if weather {
            query_host_with(&device, &queue, &caps, clock, QUERY_EXTENT, |scene, sky| {
                scene.sun_shadows = true;
                scene.sun_optical_depth =
                    Some(SunOpticalDepth::gpu_target([64, 64], 1).expect("cloud shadow"));
                scene.sky_overlay = true;
                scene.sun_path = Some(crate::caustics::provider());
                scene.rain = Some([0..1, 1..1]);
                scene.view = scene
                    .view
                    .with_rain(Some(Rain {
                        wet: 1.0,
                        falling: 0.6,
                        ..Rain::default()
                    }))
                    .expect("rain on the water");
                sky.with_view_volume().with_overlay_exposure_adaptation()
            })
        } else {
            query_host(&device, &queue, &caps, clock, QUERY_EXTENT)
        };
        assert_eq!(host.world().endpoint(0).tick, 0);
        let spectrum = Spectrum {
            long: vec![Component {
                amplitude: 0.18,
                wave_vector: [std::f64::consts::TAU / 24.0, std::f64::consts::TAU / 36.0],
                phase: 0.0,
            }],
            cascades: [160.0, 37.0, 9.0]
                .map(|length| Cascade::new(length, &[]).expect("quiet band")),
            tail_slope_variance: 0.000_06,
        };
        let map = Arc::new(Mutex::new(bend()));
        let profile = crate::Profile {
            optics: Some(crate::Optics::default()),
            scene_mirror: true,
            caustics: true,
            smallest_force_wavelength_m: Some(1_000.0),
            underwater: true,
            ..crate::Profile::default()
        };
        let mut water = crate::Water::mapped(map, spectrum, profile)
            .expect("wave sheet")
            .with_quality(crate::quality::Preset::High);
        let _contacts = water.enable_foam([7., 1.]).expect("foam");
        let report = water.report();
        host.set_scene_contribution(Box::new(water))
            .expect("surface");
        let evidence = report.lock().expect("water report");
        let count = evidence
            .river_operations
            .expect("the river viewed through the lens");
        assert!(
            (1..40_000).contains(&count),
            "river_fragment with weather={weather} has {count} operations"
        );
        count
    });
    eprintln!("river_fragment operations, clear {clear}, rain {wet}");
    assert!(
        wet > clear,
        "the rain fixture must exercise the extra lighting"
    );
}
