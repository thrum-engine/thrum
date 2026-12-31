use super::super::view::exposure::checked_display_gain;
use super::super::*;

impl PreparedSynthetic {
    /// Prepare with each slot's mesh row selected: the bucket route.
    pub(in crate::synthetic) async fn prepare_selected(
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        scene: &SyntheticScene,
        slots: Vec<mesh_arena::MeshId>,
    ) -> Result<Self, RenderError> {
        let lighting = FrameLighting::Diagnostic(SyntheticLight::default());
        let selection = MeshSelection {
            slots,
            aloft: Vec::new(),
        };
        Self::prepare_with_meshes(
            capabilities,
            queue,
            scene,
            lighting,
            1.0,
            Some(selection),
            None,
        )
        .await
    }
}

#[test]
fn exposure_refuses_invalid_input_and_derived_gain() {
    for exposure in [
        0.0,
        -1.0,
        f32::NAN,
        f32::INFINITY,
        f32::MAX,
        f32::from_bits(1),
    ] {
        assert!(matches!(
            checked_display_gain(exposure),
            Err(RenderError::InvalidExposure)
        ));
    }
    for exposure in [0.25, 1.0] {
        assert_eq!(
            checked_display_gain(exposure).unwrap().to_bits(),
            (exposure * 1024.0).to_bits()
        );
    }
}

#[test]
fn light_preparation_normalizes_extremes_and_refuses_bad_sources() {
    for direction in [[f32::MAX, 0.0, 0.0], [f32::MIN_POSITIVE, 0.0, 0.0]] {
        let bytes = SyntheticLight {
            direction_to_light: direction,
            ..Default::default()
        }
        .pack()
        .unwrap();
        assert_eq!(bytes.direction_to_light, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(bytes.irradiance[3], 0.0);
    }
    for direction in [[0.0; 3], [f32::NAN, 0.0, 1.0], [f32::INFINITY, 0.0, 1.0]] {
        assert!(matches!(
            SyntheticLight {
                direction_to_light: direction,
                ..Default::default()
            }
            .pack(),
            Err(RenderError::InvalidLighting)
        ));
    }
    for value in [-1.0, f32::NAN, f32::INFINITY, 10_001.0] {
        assert!(matches!(
            SyntheticLight {
                irradiance: [value; 3],
                ..Default::default()
            }
            .pack(),
            Err(RenderError::InvalidLighting)
        ));
    }
    assert!(
        SyntheticLight {
            irradiance: [0.0; 3],
            ..Default::default()
        }
        .pack()
        .is_ok()
    );
}

#[test]
fn photometric_pack_preserves_units_and_counts_presentation_clamps() {
    let source = PhotometricEnvironment {
        toward_sun: [0.0, 1.0, 0.0],
        sun_lux: 100_000.0,
        sun_colour: [1.0; 3],
        ambient_lux: [1000.0; 3],
        background_radiance: [2.0, 3.0, 4.0],
    };
    let (light, background, clamps) = source.pack().unwrap();
    assert_eq!(clamps, 0);
    assert_eq!(light.irradiance[0], 100_000.0);
    assert_eq!(light.ambient_irradiance[0], 1000.0);
    assert_eq!(background.r, 2.0 / 1024.0);
    let (_, _, clamps) = PhotometricEnvironment {
        sun_lux: 20_000_000.0,
        ..source
    }
    .pack()
    .unwrap();
    assert_eq!(clamps, 3);
    assert!(matches!(
        PhotometricEnvironment {
            ambient_lux: [f64::NAN, 0.0, 0.0],
            ..source
        }
        .pack(),
        Err(RenderError::InvalidLighting)
    ));
    assert!(
        PhotometricEnvironment {
            sun_colour: [
                0.088_462_886_047_803_61,
                0.060_368_322_438_510_39,
                12.991_930_293_881_085,
            ],
            ..source
        }
        .pack()
        .is_ok()
    );
}
