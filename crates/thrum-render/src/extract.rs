//! Stage one committed world endpoint and publish its complete presentation rows.

pub use crate::abi::Basis;
pub use crate::resources::columns::{
    ExtractReport, RenderColumns, RenderPatchSink, RenderRow, RenderSink, RowPose, SourceTick,
};

/// Two reusable CPU frames: one committed read frame and one staging frame.
/// This first A2 path is synchronous; leased async packets and GPU resource
/// retirement remain separate construction work.
pub struct RenderExtractor {
    capacity: usize,
    front: RenderColumns,
    /// The staging frame of a full extraction. A patch works on the front frame
    /// and keeps the rows it overwrites here, to put back if it is refused.
    back: RenderColumns,
    /// Generation of each row a patch kept in `back`.
    kept_generations: Vec<u64>,
    dropped_capacity: bool,
}

impl RenderExtractor {
    /// Reserve physical slot lookup and retained visual rows separately.
    pub fn new(slot_capacity: usize, visual_capacity: usize) -> Self {
        Self {
            capacity: visual_capacity,
            front: RenderColumns::with_capacity(slot_capacity, visual_capacity),
            back: RenderColumns::with_capacity(slot_capacity, visual_capacity),
            kept_generations: Vec::with_capacity(visual_capacity),
            dropped_capacity: false,
        }
    }

    /// Latest complete CPU render frame.
    pub fn frame(&self) -> &RenderColumns {
        &self.front
    }

    /// Invalidate prior-pose matching after a visual generation changes.
    /// The next extraction rebuilds current columns without adjacent history,
    /// even if the world tick and per-row visual selectors are unchanged.
    pub fn invalidate_history(&mut self) {
        self.front.invalidate_history();
    }

    /// Copy visual samples from one committed tick and publish them together.
    /// Presentation overflow or invalid coordinates drop samples and count them.
    /// The caller supplies the authoritative world visit and cannot mutate the
    /// world while it is borrowed for this extraction.
    pub fn extract(
        &mut self,
        source: SourceTick,
        origin: [f64; 3],
        gather: impl FnOnce(&mut RenderSink<'_>),
    ) -> ExtractReport {
        let report = self
            .back
            .stage_from(&self.front, source, origin, self.capacity, gather);
        std::mem::swap(&mut self.front, &mut self.back);
        self.dropped_capacity = report.dropped_capacity != 0;
        report
    }

    /// Reuse the current visual table when an adjacent page names that exact
    /// endpoint as its source. The changed writer visits only endpoint changes,
    /// and a row it leaves alone costs nothing once it has settled;
    /// full reconstruction handles skipped pages, replay and origin changes.
    pub fn extract_adaptive(
        &mut self,
        source: SourceTick,
        source_endpoint: Option<SourceTick>,
        origin: [f64; 3],
        full: impl FnOnce(&mut RenderSink<'_>),
        changed: impl FnOnce(&mut RenderPatchSink<'_>),
    ) -> ExtractReport {
        let can_patch = !self.dropped_capacity
            && self.front.source() == source_endpoint
            && self.front.source().is_some_and(|previous| {
                previous.epoch == source.epoch
                    && previous.timeline == source.timeline
                    && previous.tick.checked_add(1) == Some(source.tick)
            })
            && self
                .front
                .origin()
                .iter()
                .zip(origin)
                .all(|(previous, current)| previous.to_bits() == current.to_bits());
        if !can_patch {
            return self.extract(source, origin, full);
        }
        self.front
            .try_patch(
                &mut self.back,
                &mut self.kept_generations,
                source,
                origin,
                self.capacity,
                changed,
            )
            .unwrap_or_else(|| self.extract(source, origin, full))
    }
}
