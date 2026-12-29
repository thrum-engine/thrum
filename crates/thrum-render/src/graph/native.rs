//! Preparation-time restrictions for a whole-encoder native segment.
use super::{FrameGraph, Pass};

impl FrameGraph {
    /// Declare a native segment with the same hazard and lifetime analysis as
    /// ordinary passes. The executor must record it on a dedicated whole raw
    /// encoder, between wgpu encoders, in one ordered coordinator submission.
    ///
    /// Written resources must be initialized through wgpu, retained externally
    /// through completion, and never aliased or discarded. A graph declaration
    /// does not initialize a physical allocation or transfer its ownership.
    pub fn native_pass(&mut self, pass: Pass) -> usize {
        let index = self.pass(pass);
        self.native_passes.insert(index);
        index
    }

    /// Declare a renderer native segment by its key.
    pub(crate) fn declare_native(
        &mut self,
        key: crate::pass_key::PassKey,
        body: super::PassBody,
    ) -> usize {
        let index = self.declare(key, body);
        self.native_passes.insert(index);
        index
    }
}

#[cfg(test)]
mod tests;
