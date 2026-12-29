//! Device requests for the native and browser hosts.

use thrum_render::{look::Look, runtime::SceneKind};

pub(super) fn application(three_d: bool, look: &Look) -> thrum_app::HostApp {
    thrum_app::HostApp {
        scene: if three_d {
            SceneKind::ThreeD
        } else {
            SceneKind::TwoD
        },
        hardware: hardware(look),
        prefer_apple_tile_with: look.prefer_apple_tile_with().to_vec(),
        supports_edr: true,
    }
}

/// The optional hardware to open a game's device with.
fn hardware(look: &Look) -> Vec<thrum_render::capabilities::HardwareRequest> {
    #[cfg_attr(
        not(native_pinned_metal),
        expect(unused_mut, reason = "only pinned Metal asks for more")
    )]
    let mut requests = look.hardware_requests().to_vec();
    #[cfg(native_pinned_metal)]
    {
        use thrum_render::capabilities::{HardwareFeature, HardwareRequest};
        requests.extend(
            [
                HardwareFeature::MetalShaderPassthrough,
                HardwareFeature::MetalPipelineArchive,
            ]
            .map(|feature| HardwareRequest {
                feature,
                required: false,
            }),
        );
    }
    requests
}
