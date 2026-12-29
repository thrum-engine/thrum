//! Terrain visibility and chart composition in the forward pass.
use crate::{
    atmosphere::charts::{self, Lighting},
    shaders::wgsl,
};

/// The forward shader's aerial perspective: terrain-shadowed with the heights, clear without
/// them, or none without atmosphere lighting.
pub(super) fn aerial_source(
    atmosphere: bool,
    shadowed: bool,
    lighting: Lighting,
) -> std::borrow::Cow<'static, str> {
    if lighting == Lighting::OverlayAndHaze {
        let aerial = charts::aerial_source(lighting);
        let end = if shadowed {
            concat!(
                wgsl!("synthetic_aerial_visibility.wgsl"),
                wgsl!("synthetic_aerial_camera_shadowed.wgsl")
            )
        } else {
            wgsl!("synthetic_aerial_clear.wgsl")
        };
        return format!("{aerial}\n{end}").into();
    }
    clear_aerial_source(atmosphere, shadowed).into()
}

fn clear_aerial_source(atmosphere: bool, shadowed: bool) -> &'static str {
    match (atmosphere, shadowed) {
        (true, true) => concat!(
            wgsl!("synthetic_aerial.wgsl"),
            "\n",
            wgsl!("synthetic_aerial_visibility.wgsl"),
            wgsl!("synthetic_aerial_camera_shadowed.wgsl")
        ),
        (true, false) => concat!(
            wgsl!("synthetic_aerial.wgsl"),
            "\n",
            wgsl!("synthetic_aerial_clear.wgsl")
        ),
        _ => wgsl!("synthetic_plain.wgsl"),
    }
}
