//! Composition of the reflected and indirect light in the forward pass.
use crate::{light_group as slots, render_config::ChartBindings};

/// The march, with the kept frame's exposure read from where the light group has it.
pub(in crate::synthetic) fn march_source(charts: ChartBindings) -> String {
    format!(
        "{}{}\n@group(1) @binding({binding}) var<{space}> reflection_exposure: vec4<f32>;\n",
        crate::shaders::wgsl!("synthetic/screen_reflection/kept.wgsl"),
        crate::shaders::wgsl!("synthetic/screen_reflection/march.wgsl"),
        binding = slots::REFLECTION_EXPOSURE,
        space = charts.space(slots::REFLECTION_EXPOSURE),
    )
}

/// Compose screen-space reflections into the forward shader's light step,
/// inside `indirect_radiance` and `ambient_indirect`, with no occlusion loss
/// on a reflection hit and keeping one environment evaluation.
pub(super) fn compose_reflections(mut source: String, charts: ChartBindings) -> String {
    source.push('\n');
    source.push_str(&march_source(charts));
    source.push_str(crate::shaders::wgsl!("synthetic/forward/reflected.wgsl"));
    source
}
