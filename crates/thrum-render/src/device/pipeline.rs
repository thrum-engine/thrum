//! Pipelines as a device site returns them.

use std::{
    borrow::Cow,
    sync::{Arc, Weak},
};

use thrum_core::noted::{Notes, Work};

#[cfg(live_shaders)]
use super::live_shaders::LiveShaders;
#[cfg(not(target_arch = "wasm32"))]
use super::submission::SubmissionLease;
use super::{
    creation::{Compiler, CreationRegion, Ledger},
    pool::{DeviceGeneration, DevicePool},
    preparation_inputs::{Descriptor, Descriptors, PipelineInput},
    reuse::{Description, PipelineResidency, Session},
    submission::Setup,
};

/// The pipeline creation authority of one device generation. All clones share the
/// generation's ledger and, in development builds, the host's shader session.
/// It dereferences to the device for other resources.
#[derive(Clone)]
pub struct PipelineDevice {
    generation: Option<DeviceGeneration>,
    descriptors: Descriptors,
    recording: Weak<Session>,
    compiler: Compiler,
    setup: Setup,
    #[cfg(live_shaders)]
    shaders: LiveShaders,
}

impl PipelineDevice {
    pub(crate) fn mint(device: &wgpu::Device, generation: u64) -> Self {
        Self::new(Compiler::mint(device, generation))
    }

    /// A site for fixtures and callers with a raw device. Rewrapping never reaches
    /// the generation's ledger or follows another host's shader files.
    #[must_use]
    pub fn untracked(device: wgpu::Device) -> Self {
        Self::new(Compiler::untracked(device))
    }

    fn new(compiler: Compiler) -> Self {
        Self {
            generation: None,
            descriptors: Descriptors::default(),
            recording: Weak::new(),
            compiler,
            setup: Setup::default(),
            #[cfg(live_shaders)]
            shaders: LiveShaders::default(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bind_setup(&mut self, lease: impl SubmissionLease + Send + Sync + 'static) {
        self.setup = Setup::new(lease);
    }

    pub(crate) fn setup(&self) -> &Setup {
        &self.setup
    }

    /// Initialize private resources before their first use. While a platform
    /// has withdrawn permission the commands stay with this candidate. Its
    /// first accepted submission runs them before any readers.
    pub fn initialize(
        &self,
        queue: &wgpu::Queue,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Option<wgpu::SubmissionIndex> {
        self.setup.send(queue, commands, true)
    }

    /// Try work that needs its own completion receipt. A refused command is
    /// discarded so the caller can retry from the same source.
    pub fn try_submit(
        &self,
        queue: &wgpu::Queue,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Option<wgpu::SubmissionIndex> {
        self.setup.send(queue, commands, false)
    }

    pub(crate) fn for_pool(mut self, pool: &DevicePool) -> Self {
        self.generation = Some(pool.generation().clone());
        self
    }

    fn owns_pool(&self, pool: &DevicePool) -> bool {
        self.generation.as_ref() == Some(pool.generation()) && !pool.generation().is_retired()
    }

    /// May this site borrow or publish immutable output baked by a built-in shader?
    /// A hit skips shader creation, so a watched shader or a trial must bake
    /// again. The producer still checks its own inputs and waits for submission.
    #[must_use]
    pub fn can_share_baked_products(&self, pool: &DevicePool) -> bool {
        #[cfg(live_shaders)]
        if !self.shaders.can_share_baked_products() {
            return false;
        }
        self.owns_pool(pool)
    }

    /// Prepare a scene's immutable pipelines against its device pool. Use the
    /// returned site through the first draw. Drop the residency on any failure,
    /// or call [submitted](PipelineResidency::submitted) on success.
    /// A foreign pool or a site created outside a device context always takes
    /// the ordinary build path.
    #[must_use]
    pub fn prepare_pipelines(&self, pool: &DevicePool) -> (Self, PipelineResidency) {
        let mut site = self.clone();
        site.recording = Weak::new();
        if !self.owns_pool(pool) {
            return (site, PipelineResidency::default());
        }
        #[cfg(live_shaders)]
        if !self.shaders.can_reuse() {
            return (site, PipelineResidency::default());
        }
        let (residency, recording) = PipelineResidency::begin(pool);
        site.recording = recording;
        (site, residency)
    }

    fn session(&self) -> Option<Arc<Session>> {
        let session = self.recording.upgrade()?;
        #[cfg(live_shaders)]
        if !self.shaders.can_reuse() {
            return None;
        }
        Some(session)
    }

    /// Shader saves, trial edits and reloads for this host.
    #[cfg(live_shaders)]
    #[must_use]
    pub fn shaders(&self) -> &LiveShaders {
        &self.shaders
    }

    #[cfg(live_shaders)]
    pub(crate) fn follow_shaders(&mut self, shaders: &LiveShaders) {
        self.shaders.clone_from(shaders);
    }

    #[cfg(native_pinned_metal)]
    pub(crate) fn set_metal_preparation(
        &mut self,
        preparation: Option<crate::capabilities::metallib::PipelinePreparation>,
    ) {
        self.compiler.set_metal_preparation(preparation);
    }

    #[cfg(native_pinned_metal)]
    pub(crate) fn metal_preparation(
        &self,
    ) -> Option<&crate::capabilities::metallib::PipelinePreparation> {
        self.compiler.metal_preparation()
    }

    #[cfg(native_pinned_metal)]
    pub(crate) fn pipeline_worker_scope(
        &self,
    ) -> Option<(super::creation::CreationPhase, &'static str)> {
        self.compiler.pipeline_worker_scope()
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(crate) fn native_prepared(&self, counted: bool, elapsed: std::time::Duration) {
        self.compiler.native_prepared(counted, elapsed);
    }

    /// Attribute this thread's pipeline builds to the transition until the region drops.
    pub fn transition(&self, label: &'static str) -> CreationRegion {
        self.compiler.transition(label)
    }

    pub(crate) fn ledger(&self) -> Ledger {
        self.compiler.ledger()
    }
}

impl std::ops::Deref for PipelineDevice {
    type Target = wgpu::Device;

    fn deref(&self) -> &Self::Target {
        &self.compiler
    }
}

impl std::fmt::Debug for PipelineDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.compiler, f)
    }
}

impl PipelineDevice {
    /// Route pipeline timings to this run across device replacements.
    pub fn follow(&self, run: &Notes) {
        self.compiler.observer().follow(run);
    }

    /// Say how long a pipeline took to somebody who wonders why a picture came late.
    fn build<T>(&self, label: wgpu::Label<'_>, run: impl FnOnce() -> T) -> T {
        let name = || Cow::Owned(label.unwrap_or("a pipeline without a name").to_owned());
        let notes = self.compiler.observer().current();
        notes.time(Work::Shader, name, run)
    }
}

/// A render pipeline made by [`PipelineDevice::render`] or [`PipelineDevice::mesh`].
#[cfg(not(live_shaders))]
pub type RenderPipeline = wgpu::RenderPipeline;
/// A compute pipeline made by [`PipelineDevice::compute`].
#[cfg(not(live_shaders))]
pub type ComputePipeline = wgpu::ComputePipeline;
/// A render pipeline made by [`PipelineDevice::render`] or [`PipelineDevice::mesh`].
/// It follows [shader reloads](crate::live_shaders).
#[cfg(live_shaders)]
pub type RenderPipeline = super::live_pipeline::Live<wgpu::RenderPipeline>;
/// A compute pipeline made by [`PipelineDevice::compute`].
/// It follows [shader reloads](crate::live_shaders).
#[cfg(live_shaders)]
pub type ComputePipeline = super::live_pipeline::Live<wgpu::ComputePipeline>;

impl PipelineDevice {
    /// Create a render pipeline, and record it where this build counts creations.
    #[inline]
    pub fn render(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> RenderPipeline {
        let build = || self.build(desc.label, || self.compiler.create_render(desc));
        let pipeline = if let Some(session) = self.session() {
            let key = Description::render(
                desc,
                |shader| self.descriptors.shader(shader),
                desc.layout
                    .and_then(|layout| self.descriptors.pipeline(layout)),
            );
            session.raster(key, build)
        } else {
            build()
        };
        #[cfg(live_shaders)]
        let pipeline = self.shaders.render(&self.compiler, desc, pipeline);
        pipeline
    }

    /// Create a compute pipeline, and record it where this build counts creations.
    #[inline]
    pub fn compute(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> ComputePipeline {
        let build = || self.build(desc.label, || self.compiler.create_compute(desc));
        let pipeline = if let Some(session) = self.session() {
            let key = Description::compute(
                desc,
                |shader| self.descriptors.shader(shader),
                desc.layout
                    .and_then(|layout| self.descriptors.pipeline(layout)),
            );
            session.compute(key, build)
        } else {
            build()
        };
        #[cfg(live_shaders)]
        let pipeline = self.shaders.compute(&self.compiler, desc, pipeline);
        pipeline
    }

    /// Create a mesh pipeline, and record it where this build counts creations.
    #[inline]
    pub fn mesh(&self, desc: &wgpu::MeshPipelineDescriptor<'_>) -> RenderPipeline {
        let build = || self.build(desc.label, || self.compiler.create_mesh(desc));
        let pipeline = if let Some(session) = self.session() {
            let key = Description::mesh(
                desc,
                |shader| self.descriptors.shader(shader),
                desc.layout
                    .and_then(|layout| self.descriptors.pipeline(layout)),
            );
            session.raster(key, build)
        } else {
            build()
        };
        #[cfg(live_shaders)]
        let pipeline = self.shaders.mesh(&self.compiler, desc, pipeline);
        pipeline
    }
}

impl PipelineDevice {
    /// Create a shader module and remember its WGSL identity during Metal preparation.
    pub fn create_shader_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule> {
        #[cfg(live_shaders)]
        return self
            .shaders
            .module(&self.compiler, desc, |desc| self.described_module(desc));
        #[cfg(not(live_shaders))]
        self.described_module(desc)
    }

    fn described_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule> {
        let source = if self.recording.strong_count() != 0
            && let wgpu::ShaderSource::Wgsl(source) = &desc.source
        {
            Some(Arc::from(source.as_ref()))
        } else {
            None
        };
        let module = self.compiler.create_module(desc);
        if let Some(source) = source {
            module.described(&self.descriptors, Descriptor::Shader(source))
        } else {
            module
        }
    }
}

impl PipelineDevice {
    /// Create a bind group layout for use in a pipeline layout.
    pub fn create_bind_group_layout(
        &self,
        desc: &wgpu::BindGroupLayoutDescriptor<'_>,
    ) -> PipelineInput<wgpu::BindGroupLayout> {
        let layout = wgpu::Device::create_bind_group_layout(self, desc);
        #[cfg(native_pinned_metal)]
        let input = if let Some(preparation) = self.metal_preparation() {
            preparation.bindings(layout, desc.entries)
        } else {
            PipelineInput::raw(layout)
        };
        #[cfg(not(native_pinned_metal))]
        let input = PipelineInput::raw(layout);
        if self.generation.is_some() {
            input.described(
                &self.descriptors,
                Descriptor::Bindings(Arc::from(desc.entries)),
            )
        } else {
            input
        }
    }

    /// Create a pipeline layout. Each explicit group must carry its descriptor
    /// metadata for the layout to have a Metal stage key.
    pub fn create_pipeline_layout(
        &self,
        desc: &wgpu::PipelineLayoutDescriptor<'_>,
    ) -> PipelineInput<wgpu::PipelineLayout> {
        let layout = wgpu::Device::create_pipeline_layout(self, desc);
        #[cfg(native_pinned_metal)]
        let input = if let Some(preparation) = self.metal_preparation() {
            preparation.layout(layout, desc)
        } else {
            PipelineInput::raw(layout)
        };
        #[cfg(not(native_pinned_metal))]
        let input = PipelineInput::raw(layout);
        if self.recording.strong_count() != 0
            && let Some(data) = self.descriptors.layout(desc)
        {
            input.described(&self.descriptors, Descriptor::Pipeline(Arc::new(data)))
        } else {
            input
        }
    }
}
