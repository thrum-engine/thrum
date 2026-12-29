//! Compile exact shader text, without enrolling a live recipe.

use super::{PipelineInput, creation::Compiler};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use crate::shaders::{counted_loops, covered_edges};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use std::borrow::Cow;

impl Compiler {
    /// Create a shader module from exactly the given text.
    pub(super) fn create_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule> {
        #[cfg(native_pinned_metal)]
        let preparation = self.metal_preparation();
        #[cfg(native_pinned_metal)]
        let source = preparation.and_then(|_| match &desc.source {
            wgpu::ShaderSource::Wgsl(source) => Some(blake3::hash(source.as_bytes())),
            _ => None,
        });
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let shader = self.create_metal_module(desc);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let shader = wgpu::Device::create_shader_module(self, desc);
        #[cfg(native_pinned_metal)]
        if let (Some(preparation), Some(source)) = (preparation, source) {
            return preparation.shader(shader, source);
        }
        PipelineInput::raw(shader)
    }

    /// Create a shader module from the text as it is written, whose lines a refusal can name.
    #[cfg(live_shaders)]
    pub(super) fn written_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> wgpu::ShaderModule {
        wgpu::Device::create_shader_module(self, desc)
    }

    /// Leave out what a shader does not need on Metal: the sample mask that keeps the edges of an
    /// opaque entry's triangles, which hides nothing behind it, and a count in loops that end anyway.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[expect(
        unsafe_code,
        reason = "wgpu takes a shader without its loop counts only on the caller's word"
    )]
    fn create_metal_module(&self, desc: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule {
        let wgpu::ShaderSource::Wgsl(source) = &desc.source else {
            return wgpu::Device::create_shader_module(self, desc);
        };
        // What doesn't parse is refused below, in its own words.
        let Ok(mut module) = wgpu::naga::front::wgsl::parse_str(source) else {
            return wgpu::Device::create_shader_module(self, desc);
        };
        let mut checks = wgpu::ShaderRuntimeChecks::checked();
        checks.force_loop_bounding = counted_loops::keep_counts(&module);
        let barycentrics = self
            .features()
            .contains(wgpu::Features::SHADER_BARYCENTRICS);
        let desc = if barycentrics && covered_edges::without_masks(&mut module) {
            wgpu::ShaderModuleDescriptor {
                label: desc.label,
                source: wgpu::ShaderSource::Naga(Cow::Owned(module)),
            }
        } else {
            desc
        };
        // SAFETY: Every check stays but the one that ends endless loops, and each loop here counts to a
        // bound or follows a ray query to its end.
        unsafe { self.create_shader_module_trusted(desc, checks) }
    }
}
