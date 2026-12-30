//! The resource and pass declarations submitted by a contribution.
use super::{
    access::{EffectAccess, EffectCadence},
    after_opaque::AfterOpaquePass,
};
use crate::graph::{AccessKind, ResourceDescriptor, ResourceScope};

/// One named simulate pass; upload, shadow and opaque use the existing callbacks.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectPass {
    /// Diagnostic name, unique within this contribution.
    pub name: String,
    /// Runtime scheduling class.
    pub cadence: EffectCadence,
    /// Eligible for a future compute queue. This never changes scheduling today.
    pub async_eligible: bool,
    /// Real resource hazards, never placeholder token resources.
    pub accesses: Vec<EffectAccess>,
}

impl EffectPass {
    pub(crate) fn label(&self, index: usize) -> String {
        format!("effect {index}: {}", self.name)
    }

    pub(crate) fn attachments(&self) -> impl Iterator<Item = &EffectAccess> {
        self.accesses.iter().filter(|access| {
            matches!(
                access.kind,
                AccessKind::AttachmentLoad
                    | AccessKind::AttachmentClear
                    | AccessKind::DepthAttachmentRead
            )
        })
    }
}

/// One named compute pass that answers posts independently of the drawn view.
#[derive(Clone, Debug, PartialEq)]
pub struct TickPass {
    /// Diagnostic name, unique within this contribution.
    pub name: String,
    /// Reads from frame-owned resources. Query inputs and outputs are owned
    /// separately by the contribution and do not appear in the frame graph.
    pub reads: Vec<EffectAccess>,
}

/// Effect resource indices for the scene's GPU Sun-path target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SunPathResources {
    /// Optical-depth texture sampled by opaque shading.
    pub optical_depth: usize,
    /// Mapping buffer read by opaque shading.
    pub mapping: usize,
}

/// Effect resource indices for the medium target and optional ground band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewVolumeResources {
    /// The provider's medium coefficients sampled during integration.
    pub coefficients: usize,
    /// A ground band texture filled alongside those coefficients.
    pub ground_band: Option<usize>,
}

/// Resources and simulate passes declared once during preparation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectGraph {
    /// Physical descriptors and their retained ownership scopes.
    pub resources: Vec<(ResourceDescriptor, ResourceScope)>,
    /// Ordered simulate passes.
    pub passes: Vec<EffectPass>,
    /// Compute passes of `passes` that go on in the encoder of the one before, in rising order. To
    /// open an encoder for the last levels of a mip chain costs more than the levels do. The time of
    /// a chain is under the name of the first of it that runs.
    pub chained: Vec<usize>,
    /// Ordered compute passes executed outside the frame.
    pub tick_passes: Vec<TickPass>,
    /// Resources read by the fixed opaque draw callback. Late-only outputs stay out of forward.
    pub opaque_reads: Vec<EffectAccess>,
    /// The provider's Sun-path target, if an effect writes it. At most one pair
    /// is allowed. Both resources must also have their full opaque read declared.
    pub sun_paths: Vec<SunPathResources>,
    /// Texture index for each registered sky-overlay producer. At most one is allowed.
    pub sky_overlays: Vec<usize>,
    /// The scene-owned medium coefficient array filled by an effect.
    pub view_volume_media: Vec<ViewVolumeResources>,
    /// A late pass uses the scene's point-Sun visibility operation.
    pub late_sun_visibility: bool,
    /// Render passes after the sky and stars, in contribution order.
    pub after_opaque: Vec<AfterOpaquePass>,
}

impl EffectGraph {
    /// Pass order and the opaque read between the two sets of passes.
    /// Draw and resource validation must use the same positions.
    pub(super) fn declarations(
        &self,
    ) -> impl Iterator<Item = (Option<&str>, EffectCadence, bool, &[EffectAccess])> {
        self.passes
            .iter()
            .map(|pass| {
                (
                    Some(pass.name.as_str()),
                    pass.cadence,
                    pass.async_eligible,
                    pass.accesses.as_slice(),
                )
            })
            .chain(std::iter::once((
                None,
                EffectCadence::EveryFrame,
                false,
                self.opaque_reads.as_slice(),
            )))
            .chain(self.after_opaque.iter().map(|pass| {
                (
                    Some(pass.name.as_str()),
                    pass.cadence,
                    false,
                    pass.accesses.as_slice(),
                )
            }))
    }
}
