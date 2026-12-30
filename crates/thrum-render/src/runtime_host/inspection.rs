//! Report decisions from the live renderer. A sprite scene has no 3D
//! requests, reductions, ray traversal or per-camera culling pass.
use super::renderer::{FrameTarget, PreparedRenderer};
use crate::{
    capabilities::{
        AmbientOcclusionSelection, CameraChainSelection, GlobalIlluminationSelection,
        HitRadianceSelection, RayStructureSelection, ReflectionsSelection, ShadowSelection,
        culling::{CullMode, CullingReason, CullingSelection},
    },
    look::ResolvedLook,
    memory::{MemoryHeld, MemoryTally},
    synthetic::{OffscreenTarget, PreparedSynthetic},
};

impl PreparedRenderer {
    pub(crate) fn camera_culling(&self) -> CullMode {
        self.three_d()
            .map_or(CullMode::Direct, PreparedSynthetic::camera_culling)
    }
    pub(crate) fn culling_selection(&self) -> CullingSelection {
        self.three_d().map_or(
            CullingSelection {
                requested: CullMode::Direct,
                resolved: CullMode::Direct,
                reason: CullingReason::NoCameraCulling,
            },
            PreparedSynthetic::culling_selection,
        )
    }
    pub(crate) fn global_illumination_selection(&self) -> GlobalIlluminationSelection {
        self.three_d().map_or_else(
            GlobalIlluminationSelection::default,
            PreparedSynthetic::global_illumination_selection,
        )
    }
    pub(crate) fn camera_chain_selection(&self) -> CameraChainSelection {
        self.three_d().map_or_else(
            CameraChainSelection::default,
            PreparedSynthetic::camera_chain_selection,
        )
    }
    pub(crate) fn reflections_selection(&self) -> ReflectionsSelection {
        self.three_d().map_or_else(
            ReflectionsSelection::default,
            PreparedSynthetic::reflections_selection,
        )
    }
    pub(crate) fn shadow_selection(&self) -> ShadowSelection {
        self.three_d().map_or_else(
            ShadowSelection::default,
            PreparedSynthetic::shadow_selection,
        )
    }
    pub(crate) fn resolved_look(
        &self,
        reconstruction: crate::render_config::display::Reconstruction,
        refusal: Option<std::sync::Arc<str>>,
    ) -> ResolvedLook {
        ResolvedLook {
            reductions: self
                .three_d()
                .map_or_else(Vec::new, PreparedSynthetic::light_reductions),
            recipe: self.capabilities().recipe().ok(),
            reconstruction,
            ambient_occlusion: self.ambient_occlusion_selection(),
            global_illumination: self.global_illumination_selection(),
            reflections: self.reflections_selection(),
            shadows: self.shadow_selection(),
            camera_chain: self.camera_chain_selection(),
            refusal,
        }
    }
    pub(crate) fn probe_volume_stats(&self) -> Option<(u32, u64)> {
        self.three_d()
            .and_then(PreparedSynthetic::probe_volume_stats)
    }
    pub(crate) fn ambient_occlusion_selection(&self) -> AmbientOcclusionSelection {
        self.three_d().map_or_else(
            AmbientOcclusionSelection::default,
            PreparedSynthetic::ambient_occlusion_selection,
        )
    }
    pub(crate) fn ray_structure_selection(&self) -> RayStructureSelection {
        self.three_d().map_or(
            RayStructureSelection::NotRequested,
            PreparedSynthetic::ray_structure_selection,
        )
    }
    pub(crate) fn hit_radiance_selection(&self) -> HitRadianceSelection {
        self.three_d().map_or_else(
            HitRadianceSelection::default,
            PreparedSynthetic::hit_radiance_selection,
        )
    }

    pub(crate) fn join_memory(
        &self,
        targets: MemoryTally,
        contributed: Vec<MemoryHeld>,
    ) -> Vec<MemoryHeld> {
        // MetalFX keeps its history inside the framework.
        let scene = self.three_d();
        let hidden = scene
            .is_some_and(|scene| scene.native.is_some())
            .then_some("the platform's own reconstruction does not say what it holds");
        crate::memory::join(
            std::iter::once(targets.finish("targets", hidden))
                .chain(scene.into_iter().flat_map(PreparedSynthetic::memory))
                .chain(contributed),
        )
    }
}

impl FrameTarget {
    pub(crate) fn sun_history_bytes(&self) -> u64 {
        self.three_d()
            .map_or(0, OffscreenTarget::sun_penumbra_history_bytes)
    }

    pub(crate) fn culling_stats_armed(&self) -> bool {
        self.three_d()
            .is_some_and(OffscreenTarget::culling_stats_armed)
    }
}
