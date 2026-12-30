//! Native provider interface and the whole-encoder segment.
use crate::{
    error::RenderError,
    graph::{FrameGraph, GraphTextures, PassBody, ResourceId},
};
use std::sync::Arc;

mod segment;
pub(crate) mod witness;
pub(crate) use segment::{
    NativeBinding, NativeFrame, NativeFrameValues, NativePolicy, NativePreparation, NativeState,
    PreparedProvider,
};
pub use segment::{
    NativeOutcome, NativeProviderReport, NativeSegment, NativeTwinSelection, TwinReason,
};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod metal;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) use metal::{CommandBuffer, Texture, texture};
#[cfg(target_os = "macos")]
pub(crate) use metal::{Receipt, record_after};

/// Scene routing for the provider's declared resources. The segment does not
/// interpret this layout; the provider binds the resources it declared.
pub(crate) struct NativeGraph {
    pub(crate) pass: usize,
    pub(crate) output: ResourceId,
    pub(crate) history: Option<ResourceId>,
    pub(crate) extent: [u32; 2],
    /// Additional resources, in the provider's own bind order.
    pub(crate) bindings: Vec<ResourceId>,
}

/// Scene inputs and the portable reconstruction pass, when it supplies a twin.
pub(crate) struct NativeGraphInputs<'a> {
    pub(crate) attachments: &'a crate::graph::ViewAttachments,
    pub(crate) exposure: &'a ResourceId,
    pub(crate) reconstruction_twin: Option<(ResourceId, PassBody)>,
}

/// Provider configuration and graph declaration, shared by the view's slots.
pub(crate) trait NativeProvider: wgpu::WasmNotSendSync {
    /// The provider for pictures that are always drawn at their output's size, where it is another.
    fn for_whole_pictures(&self) -> Option<Arc<dyn NativeProvider>> {
        None
    }

    fn declare(
        &self,
        graph: &mut FrameGraph,
        inputs: NativeGraphInputs<'_>,
        extent: [u32; 2],
    ) -> Result<NativeGraph, RenderError>;

    fn bind(
        &self,
        textures: &GraphTextures,
        graph: &NativeGraph,
        view: crate::history::RenderViewId,
    ) -> Result<Arc<NativeBinding>, RenderError>;
}
