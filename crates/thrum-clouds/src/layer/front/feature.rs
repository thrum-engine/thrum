//! Present a convective sky through the renderer's scene contribution interface.
use super::{FrontView, Sky, graph, prepare};
use thrum_render::{
    contribution::{
        ContributionFrame, ContributionPasses, EffectGraph, FeatureEntry, QualityError,
        QualityInvalidation, QualityKnob, SceneSurface,
    },
    memory::{MemoryHeld, MemoryTally},
    runtime::FrameError,
};

impl thrum_render::contribution::RenderFeature for Sky {
    fn settled(&self, still_frames: u32) -> bool {
        // Cover every phase of a four-by-four interleaved trace before
        // leaving the history on screen.
        self.gpu.is_none() || still_frames >= 16
    }
    type ViewState = FrontView;
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn create_view(&self, surface: &SceneSurface<'_>) -> Result<FrontView, FrameError> {
        let environment = self
            .gpu
            .as_ref()
            .map(|gpu| surface.camera_environment(&gpu.environment))
            .transpose()?;
        Ok(FrontView {
            environment,
            previous: None,
            pending: None,
            active: [0; 2],
        })
    }
    fn exchange_view(&mut self, view: &mut Self::ViewState) {
        use std::mem::swap;
        if let Some(gpu) = &mut self.gpu {
            if let Some(environment) = &mut view.environment {
                swap(&mut gpu.environment, environment);
            }
            swap(&mut gpu.previous, &mut view.previous);
            swap(&mut gpu.pending, &mut view.pending);
            swap(&mut gpu.active, &mut view.active);
        }
    }
}

impl thrum_render::contribution::FeatureDraw for Sky {
    fn pass_owners(
        &self,
        pass: thrum_render::timing::ContributedPass,
    ) -> thrum_render::timing::PassOwners {
        use thrum_render::timing::{ContributedPass, PassOwners};
        match pass {
            ContributedPass::Upload
            | ContributedPass::Compute
            | ContributedPass::Effect(_)
            | ContributedPass::AfterOpaque(_) => PassOwners::system("clouds"),
            // It draws in passes of its own, never in the scene's.
            _ => PassOwners::none(),
        }
    }
}
impl thrum_render::contribution::FeatureLate for Sky {
    fn after_opaque_runs(&self, _index: usize, _frame: &ContributionFrame) -> bool {
        // The visibility trace and its only consumer form one unit.
        // Ground mist has already entered the view volume. With no
        // upper condensate there is nothing to composite or reproject.
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.pending.is_some() || gpu.report.streaks > 0)
    }

    fn encode_after_opaque(
        &mut self,
        _index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        if let Some(gpu) = &self.gpu {
            pass.set_pipeline(&gpu.trace.pipeline);
            pass.set_bind_group(0, gpu.environment.group(frame.exposure_side), &[]);
            pass.set_bind_group(2, &gpu.trace.group, &[]);
            pass.dispatch_workgroups(gpu.active[0].div_ceil(8), gpu.active[1].div_ceil(8), 1);
        }
    }

    fn draw_after_opaque(
        &self,
        _index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        _frame: &ContributionFrame,
    ) {
        if let Some(gpu) = &self.gpu {
            pass.set_pipeline(&gpu.compose);
            pass.set_bind_group(2, &gpu.blend, &[]);
            pass.draw(0..3, 0..1);
            if gpu.report.streaks > 0 {
                pass.set_pipeline(&gpu.streaks);
                pass.draw(0..6, 0..gpu.report.streaks);
            }
        }
    }
}
impl thrum_render::contribution::FeaturePicking for Sky {}
impl thrum_render::contribution::FeatureShadows for Sky {}
impl thrum_render::contribution::FeatureCameras for Sky {
    fn needs_render_capacity(&self, extent: [u32; 2]) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| (0..2).any(|axis| extent[axis] > gpu.capacity[axis]))
    }
}
impl thrum_render::contribution::FeatureEffects for Sky {
    fn effect_graph(&self) -> EffectGraph {
        self.gpu
            .as_deref()
            .map_or_else(EffectGraph::default, graph::assemble)
    }

    fn encode_effect(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        let Some(gpu) = &self.gpu else { return };
        let [w, h, d] = [
            gpu.density.width(),
            gpu.density.height(),
            gpu.density.depth_or_array_layers(),
        ];
        // The small volume uses a linear tail behind the last bank slab.
        // Unused levels are never sampled when the layer has no sources.
        let shallow = gpu.shallow_density.size();
        let extra = if gpu.bins.sources.len() > gpu.bins.line_count {
            (shallow.width * shallow.height * shallow.depth_or_array_layers).div_ceil(w * h * 4)
        } else {
            0
        };
        let groups = [w / 8, h / 4, d / 4 + extra];
        let (kernel, groups) = match index {
            0 => (&gpu.fill, groups),
            2 => {
                let diffuse = gpu.report.quality == 2
                    && gpu.bins.line_count > 0
                    && frame
                        .environment
                        .is_none_or(|e| e.true_sun.toward_sun[1] > -0.10);
                gpu.light.encode(pass, groups, diffuse);
                return;
            }
            1 => (
                &gpu.shadow,
                [
                    gpu.ground.width().div_ceil(8),
                    gpu.ground.height().div_ceil(8),
                    1,
                ],
            ),
            3 => {
                pass.set_pipeline(&gpu.reflect.pipeline);
                pass.set_bind_group(0, gpu.environment.group(frame.exposure_side), &[]);
                pass.set_bind_group(1, &gpu.faces, &[]);
                pass.set_bind_group(2, &gpu.reflect.group, &[]);
                pass.dispatch_workgroups(
                    gpu.overlay.width().div_ceil(8),
                    gpu.overlay.height().div_ceil(8),
                    6,
                );
                return;
            }
            _ => {
                if let Some(mist) = &gpu.mist {
                    mist.encode(index - 4, pass, &gpu.environment, frame.exposure_side);
                }
                return;
            }
        };
        pass.set_pipeline(&kernel.pipeline);
        pass.set_bind_group(0, &kernel.group, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
    }
}
impl thrum_render::contribution::FeatureQuality for Sky {
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.quality.knobs().to_vec()
    }

    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        self.quality.set(name, value)
    }

    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        let change = self.quality.commit();
        if change != QualityInvalidation::None
            && let Some(gpu) = &mut self.gpu
        {
            gpu.previous = None;
        }
        change
    }
}
impl FeatureEntry for Sky {
    fn memory(&self) -> Vec<MemoryHeld> {
        let Some(gpu) = &self.gpu else {
            return Vec::new();
        };
        let mut held = MemoryTally::default();
        for texture in [
            &gpu.density,
            &gpu.lighting,
            &gpu.shallow_density,
            &gpu.shallow_lighting,
            &gpu.ice,
        ] {
            held.texture("cloud density and light", texture);
        }
        for texture in gpu.transport.iter().chain([&gpu.overlay]) {
            held.texture("traced sky", texture);
        }
        held.texture("cloud shadow on the ground", &gpu.ground);
        gpu.noise.tally(&mut held);
        for buffer in [&gpu.parcels, &gpu.indices, &gpu.columns] {
            held.buffer("parcels", buffer);
        }
        vec![held.finish(
            "clouds",
            Some("ground mist and small tables are not counted"),
        )]
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<thrum_render::contribution::ContributionCandidate, FrameError> {
        let (gpu, init) = prepare::gpu(self, surface)?;
        let graph = graph::assemble(&gpu);
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            graph,
            move |sky: &mut Self| sky.install(gpu),
        )
        .with_initialization(init.into_iter().collect()))
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        let (gpu, init) = prepare::gpu(self, surface)?;
        if let Some(command) = init {
            let _submitted = surface.device.initialize(surface.queue, [command]);
        }
        self.install(gpu);
        Ok(())
    }

    fn encode_upload(&mut self, _encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let Some(gpu) = &mut self.gpu else { return };
        let (state, surface) = self.input.front_state();
        let state = state.filter(|s| s.tick() == frame.time.tick);
        let quality = self.quality.knobs()[0].value;
        let bytes = gpu.mist.as_mut().map_or(0, |m| {
            m.upload(&gpu.queue, frame, state.as_deref(), surface, quality)
        });
        gpu.upload(
            frame,
            &self.source,
            state.as_deref(),
            quality,
            self.surface_rain,
        );
        gpu.report.upload_bytes += bytes;
    }

    fn submitted(&mut self, history_advanced: bool) {
        if let Some(gpu) = &mut self.gpu {
            gpu.noise.submitted();
            if history_advanced {
                gpu.previous = gpu.pending.take();
            }
            self.input.submitted_front(gpu.report);
        }
    }
}
