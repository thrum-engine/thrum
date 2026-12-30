//! One graph and resource identity for each scene variant. Day and night
//! each have a draw plan and a draw-with-readback plan. Binding all four
//! preserves the same capture layout and resource IDs.

use super::{
    camera_bloom, display::PreToneInput, marks, raytrace, screen_occlusion, secondary, surfaces,
    taau, temporal,
};
use crate::{
    error::RenderError,
    features::observation::{ForwardObservationMode, ForwardObservationSelection, IDENTITY_FORMAT},
    graph::{CompiledGraph, ResourceId},
    graph_record::{ExecutableGraph, RecordFamily},
    resources::{native::NativeGraph, readback::CaptureLayout},
};

pub(super) struct TargetResources {
    pub(super) secondary: Vec<secondary::Resources>,
    pub(super) native: Option<NativeGraph>,
    pub(super) refraction: Option<ResourceId>,
    pub(super) after_opaque_images: Vec<Vec<ResourceId>>,
    pub(super) soft_sun: Option<raytrace::soft::SoftResources>,
    pub(super) pre_tone: PreToneInput,
    pub(super) temporal: temporal::TemporalResources,
    pub(super) taau: Option<taau::TaauResources>,
    pub(super) depth: ResourceId,
    pub(super) scene: ResourceId,
    pub(super) motion: ResourceId,
    pub(super) reactive: ResourceId,
    pub(super) identity: Option<ResourceId>,
    pub(super) ambient_receiver: Option<ResourceId>,
    pub(super) surfaces: Option<surfaces::Resources>,
    pub(super) marks: Option<marks::Resources>,
    pub(super) screen_occlusion: Option<screen_occlusion::Resources>,
    pub(super) bloom: Option<camera_bloom::BloomResources>,
    pub(super) output: ResourceId,
    pub(super) shadow: Option<ResourceId>,
    /// The faces of the cubes round the lamps, where they are drawn.
    pub(super) lamp_faces: Option<ResourceId>,
    pub(super) air_shadow: Option<ResourceId>,
    /// Occlusion only: the private depth the prepass draws.
    pub(super) prepass_depth: Option<ResourceId>,
}

pub(super) struct SceneGraphs<G> {
    pub(super) scene: G,
    pub(super) readback: G,
}

pub(crate) type CompiledScene = ScenePlan<CompiledGraph>;

pub(crate) struct ScenePlan<G> {
    pub(super) capture_layout: CaptureLayout,
    pub(super) day: SceneGraphs<G>,
    pub(super) night: Option<SceneGraphs<G>>,
    pub(super) ids: TargetResources,
}

impl<G> ScenePlan<G> {
    pub(super) fn graph(&self, draw_stars: bool, readback: bool) -> &G {
        let pair = self
            .night
            .as_ref()
            .filter(|_| draw_stars)
            .unwrap_or(&self.day);
        if readback {
            &pair.readback
        } else {
            &pair.scene
        }
    }

    /// The night capture has the longest attachment lifetimes.
    pub(super) fn storage_plan(&self) -> &G {
        self.graph(true, true)
    }

    fn max_count(&self, count: impl Fn(&G) -> usize) -> usize {
        std::iter::once(&self.day)
            .chain(self.night.as_ref())
            .flat_map(|graphs| [&graphs.scene, &graphs.readback])
            .map(count)
            .max()
            .unwrap_or(0)
    }
}

impl CompiledScene {
    pub(crate) fn capture_extent(&self) -> [u32; 2] {
        self.capture_layout.extent()
    }

    pub(super) fn pipeline_pass_count(&self) -> usize {
        self.max_count(CompiledGraph::pipeline_pass_count)
    }

    pub(super) fn bind<G>(
        self,
        mut bind: impl FnMut(CompiledGraph) -> Result<G, RenderError>,
    ) -> Result<ScenePlan<G>, RenderError> {
        let mut pair = |graphs: SceneGraphs<CompiledGraph>| -> Result<_, RenderError> {
            Ok(SceneGraphs {
                scene: bind(graphs.scene)?,
                readback: bind(graphs.readback)?,
            })
        };
        Ok(ScenePlan {
            day: pair(self.day)?,
            night: self.night.map(pair).transpose()?,
            ids: self.ids,
            capture_layout: self.capture_layout,
        })
    }
}

impl<F: RecordFamily> ScenePlan<ExecutableGraph<F>> {
    pub(super) fn pipeline_pass_count(&self) -> usize {
        self.max_count(|graph| graph.plan().pipeline_pass_count())
    }
}

/// A surface replacement prepares both observation variants before the
/// target publishes either one. Identity storage survives that replacement.
pub(super) struct ObservationPlans<G> {
    depth: Option<ScenePlan<G>>,
    identity: Option<ScenePlan<G>>,
}

impl<G> ObservationPlans<G> {
    pub(super) fn compile(
        selection: ForwardObservationSelection,
        mut compile: impl FnMut(ForwardObservationMode) -> Result<ScenePlan<G>, RenderError>,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            depth: selection
                .depth
                .then(|| compile(ForwardObservationMode::Depth))
                .transpose()?,
            identity: selection
                .identity
                .then(|| compile(ForwardObservationMode::DepthAndIdentity))
                .transpose()?,
        })
    }

    pub(super) fn get(&self, mode: ForwardObservationMode) -> Option<&ScenePlan<G>> {
        match mode {
            ForwardObservationMode::None => None,
            ForwardObservationMode::Depth => self.depth.as_ref(),
            ForwardObservationMode::DepthAndIdentity => self.identity.as_ref(),
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &ScenePlan<G>> {
        self.depth.iter().chain(self.identity.iter())
    }
}

pub(super) struct ForwardObservationTarget<G> {
    pub(super) selection: ForwardObservationSelection,
    pub(super) plans: ObservationPlans<G>,
    pub(super) identity_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
}

impl<G> ForwardObservationTarget<G> {
    pub(super) fn prepare(
        device: &wgpu::Device,
        [width, height]: [u32; 2],
        selection: ForwardObservationSelection,
        compile: impl FnMut(ForwardObservationMode) -> Result<ScenePlan<G>, RenderError>,
    ) -> Result<Option<Self>, RenderError> {
        if !selection.depth
            && selection.depth_refusal.is_none()
            && selection.identity_refusal.is_none()
        {
            return Ok(None);
        }
        let plans = ObservationPlans::compile(selection, compile)?;
        let identity_texture = selection.identity.then(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("forward observation identity"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: IDENTITY_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        });
        Ok(Some(Self {
            selection,
            plans,
            identity_texture,
        }))
    }
}
