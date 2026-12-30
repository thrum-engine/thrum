//! The sprite pass's output-pixel use after the display transform.

use std::{cell::Cell, collections::BTreeSet, sync::Arc, time::Duration};

use super::{
    geometry::{SpriteRow, SpriteView},
    paint::{InterfaceConfig, InterfaceFrameStats, InterfaceSheets, PaintList},
    pass::{SpriteBindings, SpritePass},
    pipeline::VIEW_BYTES,
    scene::SpriteScene,
};
use crate::{
    capabilities::DeviceContext,
    command_recording::Instant,
    device::creation::CreationPhase,
    error::{RenderError, frame::FrameError},
    graph::{
        Access, AccessKind, CompiledPass, FrameGraph, GraphColorAttachment, PassBody, PassScope,
        PipelineKey, ResourceDescriptor, ResourceId, ResourceScope,
    },
    pass_key::{PassKey, PipelineRole},
    render_config::SCENE_FORMAT,
    timing::GpuTimings,
};

pub(crate) const PASS: &str = PassKey::Interface.constant_name();
pub(crate) const SDR_VIEW: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Descriptors retained by target preparation without retaining GPU state.
#[derive(Clone)]
pub(crate) struct SpriteInputs(Vec<(ResourceDescriptor, AccessKind, u64)>);

impl SpriteInputs {
    pub(super) fn new(sprites: &SpritePass) -> Self {
        let buffers = [
            (
                VIEW_BYTES,
                wgpu::BufferUsages::UNIFORM,
                AccessKind::UniformRead,
            ),
            (
                sprites.rows.size(),
                wgpu::BufferUsages::STORAGE,
                AccessKind::StorageRead,
            ),
            (
                sprites.order.size(),
                wgpu::BufferUsages::STORAGE,
                AccessKind::StorageRead,
            ),
            (
                sprites.frames.size(),
                wgpu::BufferUsages::STORAGE,
                AccessKind::StorageRead,
            ),
        ];
        let mut resources = Vec::with_capacity(buffers.len() + sprites.sheets.len());
        resources.extend(buffers.map(|(bytes, usage, kind)| {
            (ResourceDescriptor::Buffer { bytes, usage }, kind, bytes)
        }));
        resources.extend(sprites.sheets.iter().map(|(sheet, _)| {
            (
                ResourceDescriptor::of_texture(sheet),
                AccessKind::SampledRead,
                1,
            )
        }));
        Self(resources)
    }

    pub(crate) fn reads(&self, graph: &mut FrameGraph) -> Result<Vec<Access>, RenderError> {
        self.0
            .iter()
            .map(|(descriptor, kind, end)| {
                let id = graph.resource(
                    descriptor.clone(),
                    ResourceScope::Imported { initialized: true },
                )?;
                Ok(Access::new(id, 0..*end, *kind))
            })
            .collect()
    }
}

pub(crate) fn append_sdr(
    graph: &mut FrameGraph,
    keys: &mut BTreeSet<PipelineKey>,
    output: &ResourceId,
    reads: Vec<Access>,
    generation: u64,
    display: usize,
    required: bool,
) -> Result<usize, RenderError> {
    let key = PipelineRole::Interface.pipeline_key(generation, 0);
    keys.insert(key);
    let mut accesses = reads;
    accesses.push(Access::new(
        output.clone(),
        0..1,
        AccessKind::AttachmentLoad,
    ));
    let pass = graph.declare(
        PassKey::Interface,
        PassBody {
            scope: PassScope::View(1),
            pipeline: Some(key),
            accesses,
            external_side_effect: required,
        },
    );
    graph.dependency(display, pass)?;
    Ok(pass)
}

pub(crate) fn sdr_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(PASS),
        format: Some(SDR_VIEW),
        ..Default::default()
    })
}

pub(super) struct FloatStage {
    pub(super) pipeline: crate::device::RenderPipeline,
    pub(super) bindings: SpriteBindings,
    extent: Option<[u32; 2]>,
}

pub(crate) struct PreparedInterface {
    pub(super) scene: SpriteScene,
    cooked: Option<InterfaceSheets>,
    pub(super) sprites: SpritePass,
    pub(super) bindings: SpriteBindings,
    pub(super) float: Option<FloatStage>,
    pub(super) paint_list: Option<Arc<[SpriteRow]>>,
    /// The size of the last picture it painted over, and whether that was the float one.
    pub(super) drawn: Option<([u32; 2], bool)>,
    sdr_extent: Option<[u32; 2]>,
    dropped_rows: u32,
    encode_cpu: Cell<Duration>,
}

impl PreparedInterface {
    pub(crate) async fn prepare_optional(
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        config: Option<&InterfaceConfig>,
    ) -> Result<Option<Box<Self>>, FrameError> {
        let Some(config) = config else {
            return Ok(None);
        };
        let _region = capabilities
            .site()
            .ledger()
            .region(CreationPhase::Build, "interface");
        Self::prepare(capabilities, queue, config)
            .await
            .map(Box::new)
            .map(Some)
            .map_err(|error| FrameError::gpu("interface preparation", error))
    }

    pub(crate) async fn prepare(
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        config: &InterfaceConfig,
    ) -> Result<Self, RenderError> {
        let scene = SpriteScene::interface(config)?;
        let device = capabilities.site();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let sprites = SpritePass::prepare(
            capabilities,
            queue,
            &scene,
            PipelineRole::Interface.pipeline_key(capabilities.generation(), 0),
            SDR_VIEW,
            PASS,
        );
        let result = sprites.map(|sprites| {
            sprites.initialize_paint_order(queue);
            let bindings = sprites.bind(device, None);
            let float = (cfg!(target_os = "macos")
                && capabilities.adapter().backend == wgpu::Backend::Metal)
                .then(|| {
                    let pipeline = SpritePass::pipeline(config.glyphs, device, SCENE_FORMAT, PASS);
                    let bindings = sprites.bind_for_pipeline(device, &pipeline);
                    FloatStage {
                        pipeline,
                        bindings,
                        extent: None,
                    }
                });
            Self {
                scene,
                cooked: config.cooked.clone(),
                sprites,
                bindings,
                float,
                paint_list: None,
                drawn: None,
                sdr_extent: None,
                dropped_rows: 0,
                encode_cpu: Cell::new(Duration::ZERO),
            }
        });
        if let Some(error) = scope.pop().await {
            return Err(RenderError::Gpu(error));
        }
        result
    }

    pub(crate) fn config(&self) -> InterfaceConfig {
        InterfaceConfig {
            sheets: self.scene.sheets.clone(),
            cooked: self.cooked.clone(),
            row_capacity: self.scene.row_capacity,
            glyphs: self.scene.uses_glyphs(),
        }
    }

    pub(crate) fn inputs(&self) -> SpriteInputs {
        SpriteInputs::new(&self.sprites)
    }

    pub(crate) fn encode_sdr(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        compiled: &CompiledPass,
        output: GraphColorAttachment<'_>,
        timings: Option<&mut GpuTimings>,
    ) -> Result<(), RenderError> {
        let start = Instant::now();
        let extent = [
            output.view.texture().width(),
            output.view.texture().height(),
        ];
        let mut pass = compiled
            .begin_render(
                encoder,
                [Some(output)],
                None,
                self.sprites.key.device_generation,
                timings,
            )?
            .ok_or(RenderError::GraphPassMismatch)?;
        self.draw(&mut pass, extent, false);
        drop(pass);
        self.record_encode(start);
        Ok(())
    }

    pub(crate) fn upload(
        &mut self,
        queue: &wgpu::Queue,
        capabilities: &DeviceContext,
        paint: Option<&PaintList>,
        prepared: Option<&PaintList>,
        sdr_extent: Option<[u32; 2]>,
        float_extent: Option<[u32; 2]>,
    ) -> Result<InterfaceFrameStats, RenderError> {
        let start = Instant::now();
        self.encode_cpu.set(Duration::ZERO);
        let stamp = if self.cooked.is_some() {
            let stamp = self.sprites.sync_paint_sheets(capabilities, &self.scene)?;
            let device = capabilities.site();
            if self.sprites.bind_paint_sheets(
                device,
                &self.scene,
                &mut self.bindings,
                self.sprites.active_pipeline(),
            ) {
                self.paint_list = None;
            }
            if let Some(float) = &mut self.float {
                self.sprites.bind_paint_sheets(
                    device,
                    &self.scene,
                    &mut float.bindings,
                    &float.pipeline,
                );
            }
            stamp
        } else {
            None
        };
        let selected = prepared
            .into_iter()
            .chain(paint)
            .find(|list| self.scene.uses_glyphs() || list.stamp == stamp);
        let Some(paint) = selected else {
            self.paint_list = None;
            self.bindings.count = 0;
            self.dropped_rows = 0;
            return Ok(InterfaceFrameStats {
                stamp_mismatch: stamp.is_some(),
                upload_cpu: start.elapsed(),
                ..InterfaceFrameStats::default()
            });
        };
        let mut uploaded_bytes = self.sprites.upload_paint_page(queue, paint);
        if self
            .paint_list
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, &paint.rows))
        {
            let (bytes, dropped) =
                self.sprites
                    .upload_paint_rows(queue, &self.scene, &paint.rows, &mut self.bindings);
            uploaded_bytes += bytes;
            self.dropped_rows = dropped;
            self.paint_list = Some(Arc::clone(&paint.rows));
        }
        let float = float_extent.map(|extent| (extent, true));
        self.drawn = float.or(sdr_extent.map(|extent| (extent, false)));
        if self.bindings.count > 0 {
            uploaded_bytes += update_view(queue, &self.bindings, &mut self.sdr_extent, sdr_extent);
            if let Some(float) = &mut self.float {
                uploaded_bytes +=
                    update_view(queue, &float.bindings, &mut float.extent, float_extent);
            }
        }
        Ok(InterfaceFrameStats {
            uploaded_bytes,
            stamp,
            stamp_mismatch: false,
            dropped_rows: self.dropped_rows,
            extent_mismatch: Some(paint.extent) != float_extent.or(sdr_extent),
            upload_cpu: start.elapsed(),
            encode_cpu: Duration::ZERO,
        })
    }

    pub(crate) fn encode_cpu(&self) -> Duration {
        self.encode_cpu.get()
    }

    fn record_encode(&self, start: Instant) {
        self.encode_cpu.set(self.encode_cpu.get() + start.elapsed());
    }

    pub(crate) fn draw_float(&self, pass: &mut wgpu::RenderPass<'_>, extent: [u32; 2]) {
        if self.bindings.count != 0 {
            let start = Instant::now();
            self.draw(pass, extent, true);
            self.record_encode(start);
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, extent: [u32; 2], float: bool) {
        if self.bindings.count == 0 {
            return;
        }
        let (pipeline, group) = if float {
            let float = self
                .float
                .as_ref()
                .expect("prepared float interface target");
            (&float.pipeline, &float.bindings.group)
        } else {
            (self.sprites.active_pipeline(), &self.bindings.group)
        };
        let [width, height] = extent;
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, width, height);
        SpritePass::draw_rows(pass, pipeline, group, self.bindings.count);
    }
}

fn update_view(
    queue: &wgpu::Queue,
    bindings: &SpriteBindings,
    cached_extent: &mut Option<[u32; 2]>,
    extent: Option<[u32; 2]>,
) -> usize {
    let Some([width, height]) = extent.filter(|&extent| Some(extent) != *cached_extent) else {
        return 0;
    };
    let view = SpriteView {
        centre: [f64::from(width) / 2.0, -f64::from(height) / 2.0],
        pixels_per_unit: 1.0,
    };
    let scale = view
        .clip_scale([width, height])
        .expect("validated output extent");
    SpritePass::write_view(queue, bindings, view, scale, 1.0);
    *cached_extent = extent;
    usize::try_from(VIEW_BYTES).expect("small sprite view")
}
