//! Effect read and write sites and their update frequency.
use super::state::HistoryBinding;
use crate::graph::AccessKind;
use std::ops::Range;

/// Work frequency, independent of graph compilation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectCadence {
    /// Execute on every frame.
    EveryFrame,
    /// Execute a whole-output update when requested by the effect.
    Skippable,
    /// Execute an in-place slice, or the whole resource on a full frame.
    TimeSliced,
}

/// A local resource access. History bindings refer to a logical pair, not a global frame side.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectAccess {
    /// Index into this declaration's resources.
    pub resource: usize,
    /// Byte or mip/layer range, as in the frame graph.
    pub range: Range<u64>,
    /// Concrete GPU usage.
    pub kind: AccessKind,
    /// Explicit texture view, when different from the natural descriptor view.
    pub view: Option<wgpu::TextureViewDimension>,
    /// Required for a history resource; absent for other scopes.
    pub history: Option<HistoryBinding>,
}
