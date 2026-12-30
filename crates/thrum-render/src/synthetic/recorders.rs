//! Bind the selected frame operations after graph compilation. This is
//! the only step where graph keys can resolve to a live scene recorder.

use super::{RenderError, SceneFamily, SyntheticTargetInputs};
use crate::{
    features::effect::after_opaque::AfterOpaqueKind,
    graph::{CompiledGraph, PassKind},
    graph_record::{ExecutableGraph, RecordBinding},
    pass_key::PassKey,
};

impl SyntheticTargetInputs {
    fn surface_binding(
        graph: &CompiledGraph,
        id: usize,
    ) -> Result<RecordBinding<SceneFamily>, RenderError> {
        let surface = graph
            .surface_resource()
            .ok_or(RenderError::GraphPassMismatch)?;
        Ok(RecordBinding::<SceneFamily>::new(
            id,
            PassKind::Render,
            move |frame, pass| {
                let (presenter, binding, view, extent) =
                    frame.surface.ok_or(RenderError::GraphPassMismatch)?;
                if presenter.profile().format == wgpu::TextureFormat::Rgba16Float {
                    presenter
                        .validate_output(binding, view, extent)
                        .map_err(RenderError::Present)?;
                    let input = &frame.target.display;
                    super::display::PreparedPreToneInput::check_pass_for(
                        pass,
                        &frame.graph_ids.pre_tone,
                    )?;
                    let (tone, bound) = frame
                        .prepared
                        .display
                        .edr(input, frame.exposure_side)
                        .ok_or(RenderError::GraphPassMismatch)?;
                    return tone.encode(
                        frame.encoder,
                        pass,
                        bound,
                        crate::graph::GraphColorAttachment {
                            resource: &surface,
                            range: 0..1,
                            view,
                            clear: wgpu::Color::BLACK,
                        },
                        frame.timings.as_deref_mut(),
                        (presenter, binding),
                        frame.interface,
                        &frame.target.draws,
                    );
                }
                presenter
                    .encode_compiled(
                        frame.encoder,
                        binding,
                        view,
                        extent,
                        frame.timings.as_deref_mut(),
                        pass,
                        &surface,
                    )
                    .map_err(RenderError::Present)
            },
        ))
    }

    pub(super) fn bind_scene_graph(
        &self,
        graph: CompiledGraph,
    ) -> Result<ExecutableGraph<SceneFamily>, RenderError> {
        let mut bindings = Vec::with_capacity(graph.pass_order.len());
        for (id, pass) in graph.pass_bindings() {
            // A pass declared without a key has no recorder.
            let key = pass.key.ok_or(RenderError::GraphPassMismatch)?;
            bindings.push(self.recorder(&graph, id, key)?);
        }
        graph.bind(bindings).map_err(RenderError::Graph)
    }

    /// The recorder a scene pass's key selects. Every key is listed, so a new
    /// key does not compile until it has a recorder here or is refused.
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "a method path fixes the scene context's lifetime; the recorder must accept any"
    )]
    fn recorder(
        &self,
        graph: &CompiledGraph,
        id: usize,
        key: PassKey,
    ) -> Result<RecordBinding<SceneFamily>, RenderError> {
        type B = RecordBinding<SceneFamily>;
        Ok(match key {
            PassKey::Opaque => B::new(id, PassKind::Render, |frame, pass| frame.opaque(pass)),
            PassKey::ForwardIdentity => B::new(id, PassKind::Render, |frame, pass| {
                frame.forward_identity(pass)
            }),
            PassKey::ForwardObservationCopy => B::new(id, PassKind::Copy, |frame, _| {
                frame.forward_observation_copy()
            }),
            PassKey::Display => B::new(id, PassKind::Render, |frame, pass| frame.tone(pass)),
            PassKey::Interface => B::new(id, PassKind::Render, |frame, pass| frame.interface(pass)),
            PassKey::ShadowNear
            | PassKey::ShadowFar
            | PassKey::SunCascade(_)
            | PassKey::HorizonHeights => {
                let index = key.shadow_layer().expect("Sun shadow layer") as usize;
                B::new(id, PassKind::Render, move |frame, pass| {
                    frame.shadow(index, pass)
                })
            }
            PassKey::AirShadow => {
                B::new(id, PassKind::Render, |frame, pass| frame.air_shadow(pass))
            }
            PassKey::CasterCull => {
                B::new(id, PassKind::Compute, |frame, pass| frame.caster_cull(pass))
            }
            PassKey::Cluster => B::new(id, PassKind::Compute, |frame, pass| frame.cluster(pass)),
            PassKey::History => B::new(id, PassKind::Compute, |frame, pass| {
                frame.publish_history(pass)
            }),
            PassKey::Exposure => B::new(id, PassKind::Compute, |frame, pass| frame.exposure(pass)),
            PassKey::Stars => B::new(id, PassKind::Render, |frame, pass| frame.stars(pass)),
            PassKey::Atmosphere(stage) => B::new(id, PassKind::Compute, move |frame, pass| {
                frame.atmosphere(stage, pass)
            }),
            PassKey::CameraVisibility | PassKey::PrepassList => {
                B::new(id, PassKind::Compute, |frame, pass| frame.visibility(pass))
            }
            PassKey::DepthPrepass => B::new(id, PassKind::Render, |frame, pass| {
                frame.depth_prepass(pass)
            }),
            PassKey::DepthPyramid => B::new(id, PassKind::Compute, |frame, pass| {
                frame.depth_pyramid(pass)
            }),
            PassKey::FinalCull => B::new(id, PassKind::Compute, |frame, pass| {
                frame.final_visibility(pass)
            }),
            PassKey::CullingStats => B::new(id, PassKind::Copy, |frame, _| frame.culling_stats()),
            PassKey::TemporalExposure | PassKey::TemporalWitness => {
                let witness = key == PassKey::TemporalWitness;
                B::new(id, PassKind::Render, move |frame, pass| {
                    frame.temporal(pass, witness)
                })
            }
            PassKey::Taau => B::new(id, PassKind::Compute, |frame, pass| frame.taau(pass)),
            PassKey::WeatherUpload => B::new(id, PassKind::Copy, |frame, _| frame.record_sun()),
            PassKey::ContributionUpload => {
                B::new(id, PassKind::Copy, |frame, _| frame.contribution_upload())
            }
            PassKey::ContributionCompute => B::new(id, PassKind::Compute, |frame, pass| {
                frame.contribution_compute(pass)
            }),
            PassKey::Effect(index) => {
                let index = index as usize;
                let declaration = self
                    .effect_graph
                    .passes
                    .get(index)
                    .ok_or(RenderError::GraphPassMismatch)?;
                let kind = if declaration.attachments().next().is_some() {
                    PassKind::Render
                } else {
                    PassKind::Compute
                };
                B::new(id, kind, move |frame, pass| frame.effect(index, pass))
            }
            PassKey::AfterOpaque(index) => {
                let index = index as usize;
                let kind = match self
                    .effect_graph
                    .after_opaque
                    .get(index)
                    .ok_or(RenderError::GraphPassMismatch)?
                    .kind
                {
                    AfterOpaqueKind::Render
                    | AfterOpaqueKind::LitRender
                    | AfterOpaqueKind::PreTone => PassKind::Render,
                    AfterOpaqueKind::Compute => PassKind::Compute,
                };
                B::new(id, kind, move |frame, pass| frame.after_opaque(index, pass))
            }
            PassKey::AfterOpaqueCopy => {
                B::new(id, PassKind::Copy, |frame, _| frame.refraction_copy())
            }
            PassKey::Secondary { view, stage } => {
                let view = view as usize;
                B::new(id, stage.kind(), move |frame, pass| {
                    frame.secondary_stage(view, stage, pass)
                })
            }
            PassKey::RayStructureBuild => B::new(id, PassKind::AccelerationBuild, |frame, _| {
                frame
                    .prepared
                    .record_ray_structure(frame.encoder, frame.contribution.as_deref())
            }),
            PassKey::RayTree => B::new(id, PassKind::Copy, |frame, _| {
                frame
                    .prepared
                    .record_ray_tree(frame.contribution.as_deref())
            }),
            PassKey::RayReflectionView => B::new(id, PassKind::Render, |frame, pass| {
                frame.traced_reflection_view(pass)
            }),
            PassKey::AmbientReceiver => B::new(id, PassKind::Render, |frame, pass| {
                frame.ambient_receiver(pass)
            }),
            PassKey::ShadedSurfaces => B::new(id, PassKind::Render, |frame, pass| {
                frame.shaded_surfaces(pass)
            }),
            PassKey::Marks => B::new(id, PassKind::Render, |frame, pass| frame.marks(pass)),
            PassKey::ScreenOcclusion(stage) => B::new(id, PassKind::Compute, move |frame, pass| {
                frame.screen_occlusion(stage, pass)
            }),
            PassKey::ProbeVolume(stage) => B::new(id, PassKind::Compute, move |frame, pass| {
                frame.probe_volume(stage, pass)
            }),
            PassKey::CameraBloom(stage) => B::new(id, PassKind::Render, move |frame, pass| {
                frame.camera_bloom(stage, pass)
            }),
            PassKey::CameraEye => {
                B::new(id, PassKind::Compute, |frame, pass| frame.camera_eye(pass))
            }
            PassKey::LampMaps => B::new(id, PassKind::Compute, |frame, pass| frame.lamp_maps(pass)),
            PassKey::LampCasters => {
                B::new(id, PassKind::Render, |frame, pass| frame.lamp_casters(pass))
            }
            PassKey::ScreenReflectionCopy => B::new(id, PassKind::Compute, |frame, pass| {
                frame.screen_reflection_copy(pass)
            }),
            PassKey::Ambient(stage) => B::new(id, PassKind::Compute, move |frame, pass| {
                frame.ambient_visibility(stage, pass)
            }),
            PassKey::SoftSun(stage) => B::new(id, PassKind::Compute, move |frame, pass| {
                frame.soft_sun(stage, pass)
            }),
            PassKey::CombinedVisibility => B::new(id, PassKind::Compute, |frame, pass| {
                frame.soft_sun(super::raytrace::soft::Stage::Trace, pass)
            }),
            PassKey::MetalFx => B::new(id, PassKind::Native, |frame, pass| {
                let native = frame.native.ok_or(RenderError::GraphPassMismatch)?;
                if native.uses_twin() {
                    frame.taau(pass)
                } else {
                    Self::encode_native(frame)
                }
            }),
            PassKey::NativeProviderBefore(_) => Self::bind_native(id, false),
            PassKey::NativeProvider(_) => Self::bind_native(id, true),
            PassKey::Readback => B::new(id, PassKind::Copy, |frame, pass| frame.copy(pass)),
            PassKey::Surface => Self::surface_binding(graph, id)?,
            PassKey::DisplayReferred | PassKey::Sprites | PassKey::SpriteLights => {
                return Err(RenderError::GraphPassMismatch);
            }
        })
    }

    fn encode_native(frame: &mut super::SceneContext<'_>) -> Result<(), RenderError> {
        let native = frame.native.ok_or(RenderError::GraphPassMismatch)?;
        native.encode(
            &frame.target.device,
            frame.encoder,
            frame
                .segments
                .as_deref_mut()
                .ok_or(RenderError::GraphPassMismatch)?,
        );
        Ok(())
    }

    fn bind_native(id: usize, segment: bool) -> RecordBinding<SceneFamily> {
        if segment {
            RecordBinding::<SceneFamily>::new(id, PassKind::Native, |frame, _| {
                Self::encode_native(frame)
            })
        } else {
            RecordBinding::<SceneFamily>::new(id, PassKind::Copy, |frame, _| {
                frame
                    .native
                    .ok_or(RenderError::GraphPassMismatch)?
                    .record_before_native(frame.encoder);
                Ok(())
            })
        }
    }
}
