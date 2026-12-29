//! Detached preparation of the textures and bindings sized by the render extent.

#[cfg(not(target_arch = "wasm32"))]
use super::{HISTORY_TEXTURE_OWNER, TRACE_TEXTURE_OWNER};
use super::{
    Layer, prepare, temporal,
    trace_group::{TraceBindings, TraceGroups},
};
#[cfg(not(target_arch = "wasm32"))]
use thrum_render::{
    contribution::EffectGraph,
    graph::{ResourceDescriptor, ResourceScope},
};

pub(super) struct Bindings {
    pub(super) trace: TraceBindings,
    pub(super) compose_layout: wgpu::BindGroupLayout,
}

pub(crate) struct Inputs {
    trace: TraceBindings,
    compose_layout: wgpu::BindGroupLayout,
    resolve_layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    exposure: [wgpu::Buffer; 2],
    extent: [u32; 2],
    per_pixel_stops: bool,
}

pub(crate) struct Targets {
    fresh: [wgpu::Texture; 2],
    trace: TraceGroups,
    compose: wgpu::BindGroup,
    resolve: temporal::Targets,
}

impl Layer {
    pub(crate) fn resize_inputs(&self, extent: [u32; 2]) -> Inputs {
        let size = self.textures[0].size();
        Inputs {
            trace: self.resize_bindings.trace.clone(),
            compose_layout: self.resize_bindings.compose_layout.clone(),
            resolve_layout: self.temporal.layout.clone(),
            params: self.params.clone(),
            exposure: self.temporal.exposure.clone(),
            per_pixel_stops: self.stops.per_pixel(),
            extent: [
                extent[0].max(2 * size.width),
                extent[1].max(2 * size.height),
            ],
        }
    }
}

impl Inputs {
    pub(crate) fn prepare(self, device: &wgpu::Device) -> Targets {
        let fresh = prepare::transport_textures(device, self.extent, self.per_pixel_stops);
        let compose = temporal::compose_group(device, &self.params, &fresh, &self.compose_layout);
        let resolve = temporal::Targets::new(
            device,
            &self.params,
            &fresh,
            &self.compose_layout,
            &self.resolve_layout,
            &self.exposure,
            None,
            self.per_pixel_stops,
        );
        let trace = self.trace.bind(device, &fresh, &resolve);
        Targets {
            fresh,
            trace,
            compose,
            resolve,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Targets {
    pub(crate) fn update_graph(&self, graph: &mut EffectGraph) {
        // The bindings and subresource accesses are unchanged. Only the
        // descriptors for the trace outputs and the two history pairs grow.
        for (descriptor, scope) in &mut graph.resources {
            let (owner, first, textures) = match *scope {
                ResourceScope::Persistent { owner, .. } => {
                    (owner, TRACE_TEXTURE_OWNER, &self.fresh)
                }
                ResourceScope::History { owner, .. } => {
                    (owner, HISTORY_TEXTURE_OWNER, &self.resolve.textures[0])
                }
                _ => continue,
            };
            for (index, texture) in textures.iter().enumerate() {
                if owner == first + index as u64 {
                    *descriptor = ResourceDescriptor::of_texture(texture);
                }
            }
        }
    }

    pub(crate) fn resource_bytes(&self) -> Vec<(String, u64)> {
        super::target_bytes(&self.fresh, &self.resolve.textures)
    }

    pub(crate) fn install(self, layer: &mut Layer) {
        layer.textures = self.fresh;
        layer.trace_groups = self.trace;
        layer.compose_group = self.compose;
        layer.temporal.targets = self.resolve;
        layer.invalidate();
    }
}

/// Each camera resolves into its own two sides. The weather, pipelines,
/// density field and lighting tables outlive every camera.
pub(crate) struct View {
    targets: Targets,
    fields: [wgpu::BindGroup; 2],
    environment: super::EnvironmentProducts,
    clock: thrum_render::contribution::EffectState,
    refresh: super::refresh::RefreshCycle,
    committed: Option<super::LayerSample>,
    pending: Option<super::LayerSample>,
    ordinal: u32,
    stride: u32,
    render_extent: [u32; 2],
}

impl View {
    pub(crate) fn create(
        layer: &Layer,
        surface: &super::SceneSurface<'_>,
    ) -> Result<Box<Self>, thrum_render::runtime::FrameError> {
        let environment = surface.camera_environment(&layer.environment)?;
        let mut inputs = layer.resize_inputs([1; 2]);
        inputs.exposure.clone_from(environment.exposure_buffers());
        let fields = layer
            .field_bindings
            .field_groups(surface.device, &inputs.exposure);
        let mut clock = thrum_render::contribution::EffectState::new(2);
        clock.rebuild(surface.generation, 1);
        Ok(Box::new(Self {
            fields,
            environment,
            targets: inputs.prepare(surface.device),
            clock,
            refresh: super::refresh::RefreshCycle::default(),
            committed: None,
            pending: None,
            ordinal: 0,
            stride: 1,
            render_extent: layer.render_extent,
        }))
    }
    pub(crate) fn exchange(&mut self, layer: &mut Layer) {
        use std::mem::swap;
        swap(&mut self.targets.fresh, &mut layer.textures);
        swap(&mut self.targets.trace, &mut layer.trace_groups);
        swap(&mut self.targets.compose, &mut layer.compose_group);
        swap(&mut self.targets.resolve, &mut layer.temporal.targets);
        swap(&mut self.fields, &mut layer.field_group);
        swap(&mut self.environment, &mut layer.environment);
        swap(&mut self.clock, &mut layer.temporal.clock);
        swap(&mut self.refresh, &mut layer.refresh);
        swap(&mut self.committed, &mut layer.committed);
        swap(&mut self.pending, &mut layer.pending);
        swap(&mut self.ordinal, &mut layer.ordinal);
        swap(&mut self.stride, &mut layer.trace_stride);
        swap(&mut self.render_extent, &mut layer.render_extent);
    }
}
