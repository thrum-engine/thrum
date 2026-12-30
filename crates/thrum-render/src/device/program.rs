//! One owned description for shader reload and immutable pipeline reuse.
//! A reload retains handles. A reusable description retains source and explicit layout data.

#[cfg(live_shaders)]
use super::creation::Compiler;

#[derive(PartialEq, Eq, Hash)]
struct Stage<S> {
    shader: S,
    entry: Option<String>,
    constants: Vec<(String, u64)>,
    zeroed: bool,
}

#[derive(PartialEq, Eq, Hash)]
struct Buffer {
    stride: wgpu::BufferAddress,
    step: wgpu::VertexStepMode,
    attributes: Vec<wgpu::VertexAttribute>,
}

type Targets = Vec<Option<wgpu::ColorTargetState>>;

/// State that vertex and mesh pipelines share.
#[derive(PartialEq, Eq, Hash)]
struct Raster<S> {
    primitive: wgpu::PrimitiveState,
    depth: Option<wgpu::DepthStencilState>,
    multisample: wgpu::MultisampleState,
    fragment: Option<(Stage<S>, Targets)>,
    multiview: Option<std::num::NonZeroU32>,
}

#[derive(PartialEq, Eq, Hash)]
enum Kind<S> {
    Render(Stage<S>, Vec<Option<Buffer>>, Raster<S>),
    Mesh(Option<Stage<S>>, Stage<S>, Raster<S>),
    Compute(Stage<S>),
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct Program<S, L> {
    pub(super) label: String,
    layout: Option<L>,
    cache: Option<wgpu::PipelineCache>,
    kind: Kind<S>,
}

/// What a recipe makes.
#[derive(Clone)]
pub(super) enum Made {
    Render(wgpu::RenderPipeline),
    Compute(wgpu::ComputePipeline),
}

/// A borrowed stage of any descriptor.
type StageOf<'a> = (
    &'a wgpu::ShaderModule,
    Option<&'a str>,
    &'a wgpu::PipelineCompilationOptions<'a>,
);

fn stage<S>(
    (module, entry, options): StageOf<'_>,
    find: &impl Fn(&wgpu::ShaderModule) -> S,
) -> Stage<S> {
    Stage {
        shader: find(module),
        entry: entry.map(str::to_owned),
        constants: options
            .constants
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.to_bits()))
            .collect(),
        zeroed: options.zero_initialize_workgroup_memory,
    }
}

fn fragment<S>(
    state: Option<&wgpu::FragmentState<'_>>,
    find: &impl Fn(&wgpu::ShaderModule) -> S,
) -> Option<(Stage<S>, Targets)> {
    state.map(|state| {
        (
            stage(
                (state.module, state.entry_point, &state.compilation_options),
                find,
            ),
            state.targets.to_vec(),
        )
    })
}

impl<S, L> Program<S, L> {
    pub(super) fn render(
        desc: &wgpu::RenderPipelineDescriptor<'_>,
        find: impl Fn(&wgpu::ShaderModule) -> S,
        layout: Option<L>,
    ) -> Self {
        let vertex = &desc.vertex;
        let buffers = vertex.buffers.iter().map(|buffer| {
            buffer.as_ref().map(|buffer| Buffer {
                stride: buffer.array_stride,
                step: buffer.step_mode,
                attributes: buffer.attributes.to_vec(),
            })
        });
        let kind = Kind::Render(
            stage(
                (
                    vertex.module,
                    vertex.entry_point,
                    &vertex.compilation_options,
                ),
                &find,
            ),
            buffers.collect(),
            Raster {
                primitive: desc.primitive,
                depth: desc.depth_stencil.clone(),
                multisample: desc.multisample,
                fragment: fragment(desc.fragment.as_ref(), &find),
                multiview: desc.multiview_mask,
            },
        );
        Self::new(desc.label, layout, desc.cache, kind)
    }

    pub(super) fn mesh(
        desc: &wgpu::MeshPipelineDescriptor<'_>,
        find: impl Fn(&wgpu::ShaderModule) -> S,
        layout: Option<L>,
    ) -> Self {
        let mesh = &desc.mesh;
        let task = desc.task.as_ref().map(|task| {
            stage(
                (task.module, task.entry_point, &task.compilation_options),
                &find,
            )
        });
        let kind = Kind::Mesh(
            task,
            stage(
                (mesh.module, mesh.entry_point, &mesh.compilation_options),
                &find,
            ),
            Raster {
                primitive: desc.primitive,
                depth: desc.depth_stencil.clone(),
                multisample: desc.multisample,
                fragment: fragment(desc.fragment.as_ref(), &find),
                multiview: desc.multiview,
            },
        );
        Self::new(desc.label, layout, desc.cache, kind)
    }

    pub(super) fn compute(
        desc: &wgpu::ComputePipelineDescriptor<'_>,
        find: impl Fn(&wgpu::ShaderModule) -> S,
        layout: Option<L>,
    ) -> Self {
        let kind = Kind::Compute(stage(
            (desc.module, desc.entry_point, &desc.compilation_options),
            &find,
        ));
        Self::new(desc.label, layout, desc.cache, kind)
    }

    fn new(
        label: Option<&str>,
        layout: Option<L>,
        cache: Option<&wgpu::PipelineCache>,
        kind: Kind<S>,
    ) -> Self {
        Self {
            label: label.unwrap_or("unnamed pipeline").to_owned(),
            layout,
            cache: cache.cloned(),
            kind,
        }
    }

    /// Reuse requires a known layout and must not bypass a caller's driver cache.
    pub(super) fn explicit(&self) -> bool {
        self.layout.is_some() && self.cache.is_none()
    }

    pub(super) fn modules(&self) -> impl Iterator<Item = &S> {
        let (stages, raster) = match &self.kind {
            Kind::Render(vertex, _, raster) => ([Some(vertex), None], Some(raster)),
            Kind::Mesh(task, mesh, raster) => ([task.as_ref(), Some(mesh)], Some(raster)),
            Kind::Compute(stage) => ([Some(stage), None], None),
        };
        let fragment = raster
            .and_then(|raster| raster.fragment.as_ref())
            .map(|(stage, _)| stage);
        stages
            .into_iter()
            .chain([fragment])
            .flatten()
            .map(|stage| &stage.shader)
    }
}

#[cfg(live_shaders)]
impl<S> Program<S, wgpu::PipelineLayout> {
    /// Whether the pipeline's layout comes from its shaders. Bind groups made for it fit no other
    /// pipeline, not even one with the same bindings.
    pub(super) fn has_its_own_layout(&self) -> bool {
        self.layout.is_none()
    }

    /// Create the pipeline against the caller’s accepted or proposed module versions.
    pub(super) fn remake(
        &self,
        site: &Compiler,
        version: &impl Fn(&S) -> wgpu::ShaderModule,
    ) -> Made {
        let label = Some(self.label.as_str());
        let (layout, cache) = (self.layout.as_ref(), self.cache.as_ref());
        match &self.kind {
            Kind::Compute(stage) => {
                stage.with(version, |(module, entry_point, compilation_options)| {
                    Made::Compute(site.create_compute(&wgpu::ComputePipelineDescriptor {
                        label,
                        layout,
                        module,
                        entry_point,
                        compilation_options,
                        cache,
                    }))
                })
            }
            Kind::Render(vertex, buffers, raster) => {
                let buffers: Vec<_> = buffers
                    .iter()
                    .map(|buffer| {
                        buffer.as_ref().map(|buffer| wgpu::VertexBufferLayout {
                            array_stride: buffer.stride,
                            step_mode: buffer.step,
                            attributes: &buffer.attributes,
                        })
                    })
                    .collect();
                vertex.with(version, |(module, entry_point, compilation_options)| {
                    raster.with(version, |fragment| {
                        Made::Render(site.create_render(&wgpu::RenderPipelineDescriptor {
                            label,
                            layout,
                            vertex: wgpu::VertexState {
                                module,
                                entry_point,
                                compilation_options,
                                buffers: &buffers,
                            },
                            primitive: raster.primitive,
                            depth_stencil: raster.depth.clone(),
                            multisample: raster.multisample,
                            fragment,
                            multiview_mask: raster.multiview,
                            cache,
                        }))
                    })
                })
            }
            Kind::Mesh(task, mesh, raster) => {
                let make = |task: Option<wgpu::TaskState<'_>>| {
                    mesh.with(version, |(module, entry_point, compilation_options)| {
                        raster.with(version, |fragment| {
                            Made::Render(site.create_mesh(&wgpu::MeshPipelineDescriptor {
                                label,
                                layout,
                                task: task.clone(),
                                mesh: wgpu::MeshState {
                                    module,
                                    entry_point,
                                    compilation_options,
                                },
                                primitive: raster.primitive,
                                depth_stencil: raster.depth.clone(),
                                multisample: raster.multisample,
                                fragment,
                                multiview: raster.multiview,
                                cache,
                            }))
                        })
                    })
                };
                match task {
                    None => make(None),
                    Some(task) => {
                        task.with(version, |(module, entry_point, compilation_options)| {
                            make(Some(wgpu::TaskState {
                                module,
                                entry_point,
                                compilation_options,
                            }))
                        })
                    }
                }
            }
        }
    }
}

#[cfg(live_shaders)]
impl<S> Stage<S> {
    /// Lend the stage as the parts of a wgpu descriptor.
    fn with<R>(
        &self,
        version: &impl Fn(&S) -> wgpu::ShaderModule,
        make: impl FnOnce(
            (
                &wgpu::ShaderModule,
                Option<&str>,
                wgpu::PipelineCompilationOptions<'_>,
            ),
        ) -> R,
    ) -> R {
        let constants: Vec<_> = self
            .constants
            .iter()
            .map(|(name, value)| (name.as_str(), f64::from_bits(*value)))
            .collect();
        let options = wgpu::PipelineCompilationOptions {
            constants: &constants,
            zero_initialize_workgroup_memory: self.zeroed,
        };
        let entry = self.entry.as_deref();
        make((&version(&self.shader), entry, options))
    }
}

#[cfg(live_shaders)]
impl<S> Raster<S> {
    fn with<R>(
        &self,
        version: &impl Fn(&S) -> wgpu::ShaderModule,
        make: impl FnOnce(Option<wgpu::FragmentState<'_>>) -> R,
    ) -> R {
        match &self.fragment {
            None => make(None),
            Some((stage, targets)) => {
                stage.with(version, |(module, entry_point, compilation_options)| {
                    make(Some(wgpu::FragmentState {
                        module,
                        entry_point,
                        compilation_options,
                        targets,
                    }))
                })
            }
        }
    }
}
