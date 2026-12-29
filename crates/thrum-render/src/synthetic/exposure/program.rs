//! Incident and world-light metering programs share the exposure record.
use crate::{render_config::CloudVariant, shaders::wgsl};

macro_rules! exposure_source {
    ($body:expr) => {
        concat!(
            wgsl!("directional_light.wgsl"),
            "\n",
            wgsl!("environment_light.wgsl"),
            "\n",
            $body,
        )
    };
}
pub(crate) const SHADER: &str = concat!(
    exposure_source!(wgsl!("synthetic/exposure.wgsl")),
    "\nfn incident_sun_factor() -> f32 { return 1.0; }"
);

pub(crate) fn ground_band_source(variant: CloudVariant) -> String {
    incident_sun_source(exposure_source!(wgsl!("synthetic/exposure.wgsl")), variant)
}

fn incident_sun_source(body: &str, variant: CloudVariant) -> String {
    let source = format!(
        "{}\n{}\n{}",
        body,
        wgsl!("records/observer.wgsl"),
        variant.sampling_source()
    );
    format!(
        "{source}\n@group(1) @binding(3) var<uniform> aerial_frame: Atmosphere;\n@group(1) @binding(4) var aerial_sampler: sampler;\nfn incident_sun_factor() -> f32 {{ return cloud_factor(aerial_frame.camera_altitude.xyz); }}"
    )
}

pub(crate) fn world_light_source(variant: CloudVariant) -> String {
    let body = exposure_source!(wgsl!(@exposure_body
        "                let adapted = adapt_world_light_ev(raw_ev, caught);\n                ev = adapted.x;\n                inverse = CAMERA_EXPOSURE_NORMALIZATION * exp2(ev);\n                flags = select(0u, WORLD_LIGHT_ADAPTING, adapted.y > 0.0);\n"));
    let source = if variant.present() {
        incident_sun_source(body, variant)
    } else {
        format!("{body}\nfn incident_sun_factor() -> f32 {{ return 1.0; }}")
    };
    format!("{source}\n{}", wgsl!("atmosphere/overlay_exposure.wgsl"))
}
