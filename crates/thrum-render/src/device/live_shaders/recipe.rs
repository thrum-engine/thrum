//! Resolve each retained shader against the current or proposed file contents.

use std::sync::Arc;

use super::watched::Module;
pub(super) use crate::device::program::Made;
use crate::device::{creation::Compiler, program::Program};

/// The shader of one stage: one that follows saves, or one the program made another way.
pub(super) enum Shader {
    Live(Arc<Module>),
    Fixed(wgpu::ShaderModule),
}

pub(super) type Recipe = Program<Shader, wgpu::PipelineLayout>;

impl Recipe {
    pub(super) fn shaders(&self) -> impl Iterator<Item = &Arc<Module>> {
        self.modules().filter_map(|shader| match shader {
            Shader::Live(module) => Some(module),
            Shader::Fixed(_) => None,
        })
    }

    pub(super) fn make(
        &self,
        site: &Compiler,
        version: &impl Fn(&Arc<Module>) -> wgpu::ShaderModule,
    ) -> Made {
        self.remake(site, &|shader| match shader {
            Shader::Live(module) => version(module),
            Shader::Fixed(module) => module.clone(),
        })
    }
}
