//! The same full sky on the layout validator and on Metal at WebGPU limits.
#[cfg(target_os = "macos")]
use crate::support;

#[test]
#[cfg(target_os = "macos")]
fn weather_and_sun_path_work_with_default_limits() {
    support::conformance("weather_and_sun_path_work_with_default_limits", true);
    sky_trace_with_placed_volumes_and_ground_fog();
}

#[test]
#[cfg(target_os = "macos")]
fn sun_path_is_continuous_with_default_limits() {
    support::sun_continuity("sun_path_is_continuous_with_default_limits", true);
}

// The game's ground selections trace the sky with placed volumes and ground
// fog together: the widest set of cloud trace bindings. WebGPU's portable
// device allows eight storage buffers a stage; one more fails the trace's
// pipeline layout with a validation error, as main did after WP46.
#[cfg(target_os = "macos")]
fn sky_trace_with_placed_volumes_and_ground_fog() {
    let Some(gpu) = thrum_test_support::open(
        "cloud trace at portable limits",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    assert_eq!(
        gpu.device.limits().max_storage_buffers_per_shader_stage,
        wgpu::Limits::default().max_storage_buffers_per_shader_stage,
        "the portable device keeps WebGPU's storage-buffer limit"
    );
    let fixture = sky_with_fog();
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let sun = [0.5_f32.cos(), 0.5_f32.sin(), 0.0];
    let (_host, input) = pollster::block_on(fixture.submit(&gpu, [25.0, 40.0], true, true, sun));
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "cloud trace at portable limits: {error:?}");
    let sky = input.sky_products().expect("the sky trace ran");
    assert!(
        sky.rejected_blocks.is_some(),
        "and land keeps its stops between refreshes, though the ground takes bindings"
    );
    assert!(input.ground_product().is_some(), "the ground fog ran");
}

/// The shape library, sky trace and ground fog are all present at preparation.
/// Texture uploads and a submitted observation are covered by the Metal test.
#[test]
fn ground_fog_and_placed_shapes_share_a_portable_sky_with_woods() {
    use thrum_asset_gpu::{
        ProductLease,
        wood::{Wood, WoodFeed},
    };
    use thrum_render::contribution::FeatureTable;
    use thrum_test_support::frame::fixture::{Clock, check_portable_layouts, query_host_with};

    let fixture = sky_with_fog();
    let shade = fixture.shade(ProductLease::default(), [25.0, 40.0], true);
    check_portable_layouts(|device, queue, caps| {
        let (mut host, _target) = query_host_with(
            device,
            queue,
            caps,
            Clock::new(false),
            crate::placed_fixture::RENDER,
            |scene, sky| {
                scene.sun_shadows = true;
                scene.sun_optical_depth = Some(shade.provider().expect("ground band target"));
                sky.with_view_volume_medium(1)
            },
        );
        let wood = Wood::new(WoodFeed::default());
        let both = FeatureTable::new(vec![Box::new(shade), Box::new(wood)]);
        host.set_scene_contribution(Box::new(both))
            .expect("weather and wood");
    });
}

fn sky_with_fog() -> crate::placed_fixture::Fixture {
    use crate::placed_fixture::Fixture;
    use std::sync::Arc;
    use thrum_cloud_model::{Affinity, Fog, Ground, GroundProfile, Surface, SurfacePoint};

    let nodes = vec![
        SurfacePoint {
            ground: 0.0,
            water: None,
        };
        17 * 3
    ];
    let surface = Surface::new([-320.0, -80.0], [17, 3], 40.0, 3000.0, &nodes).expect("surface");
    let fog = Ground::new(
        GroundProfile {
            shore_margin: 40.0,
            calm: [2.0, 8.0],
            twilight: [-6.0, 10.0],
            cooling_seconds: 10_800.0,
            warming_seconds: 3600.0,
        },
        vec![Fog {
            liquid_water: 0.000_016,
            droplet_radius: 10e-6,
            depth: 64.0,
            depression: 0.0,
            softness: 12.0,
            pooling: 0.0,
            drifting: false,
            affinity: Affinity::Any,
            centre: [0.0, 0.0],
            radius: [85.0, 100.0],
            noise: 0.0,
            noise_scale: 30.0,
            radiative: false,
        }],
    )
    .expect("fog table");
    let mut fixture = Fixture::new();
    // At kind 1 the fixture reads the last pair. Sixteen 1025-float rows
    // cross the portable uniform limit even though the storage table fits.
    let types = &mut fixture.config.types;
    types.resize(16, types[0]);
    types[14].droplet_radius = 8e-6;
    types[15].droplet_radius = 12e-6;
    fixture.ground = Some(thrum_clouds::GroundConfig {
        surface: Arc::new(surface),
        fog: Arc::new(fog),
    });
    fixture
}
