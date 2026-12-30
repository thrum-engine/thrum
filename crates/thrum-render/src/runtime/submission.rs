//! One revocable permission for tick, view, readback and staging commands.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A platform’s revocable right to submit work. Checked again at the actual queue boundary.
pub trait SubmissionLease: wgpu::WasmNotSend {
    /// May the prepared work enter the queue now? Never acquire a surface lock
    /// here. The presenter can already hold it across acquisition and submission.
    fn permits_frame(&self) -> bool;

    /// Enter the shell's permission section or return without calling `record`.
    /// Call it once while the section is held. Its argument rechecks the right
    /// to submit while still inside that section.
    fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool));
}

#[derive(Default)]
pub(super) struct SubmissionGate {
    permission: Option<Box<dyn SubmissionLease>>,
    deferred: Vec<wgpu::CommandBuffer>,
}
impl SubmissionGate {
    pub(super) fn install(&mut self, lease: Box<dyn SubmissionLease>) {
        self.permission = Some(lease);
    }

    pub(super) fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
        if let Some(permission) = &self.permission {
            permission.with_entry(record);
        } else {
            record(&|| true);
        }
    }

    pub(super) fn retire_device(&mut self) {
        self.deferred.clear();
    }

    pub(super) fn permitted(&self) -> bool {
        self.permission
            .as_ref()
            .is_none_or(|lease| lease.permits_frame())
    }

    pub(super) fn send(
        &self,
        queue: &wgpu::Queue,
        work: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Option<wgpu::SubmissionIndex> {
        self.permitted().then(|| queue.submit(work))
    }

    /// Queue writes still need a submission after an abandoned recording, as long as
    /// the device still holds permission to submit.
    pub(super) fn flush_staging(&self, queue: &wgpu::Queue) {
        if self.permitted() {
            staging_flush::flush(queue);
        }
    }

    pub(super) fn capture(
        &self,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
    ) -> Result<wgpu::SubmissionIndex, &'static str> {
        self.send(queue, [encoder.finish()])
            .ok_or("capture lost its foreground lease")
    }

    // A revoke between timestamp resolution and submit leaves a finished
    // readback. Its slot cannot be reused until this same device resumes.
    pub(super) fn resolve(&mut self, queue: &wgpu::Queue, encoder: wgpu::CommandEncoder) {
        let finished = encoder.finish();
        if self.permitted() {
            queue.submit([finished]);
        } else {
            self.deferred.push(finished);
        }
    }

    pub(super) fn resume(&mut self, queue: &wgpu::Queue) -> bool {
        if !self.permitted() {
            return false;
        }
        if !self.deferred.is_empty() {
            queue.submit(self.deferred.drain(..));
        }
        true
    }
}

/// View-independent submissions and backpressure, counted over the host's lifetime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickSubmissionStats {
    /// Tick encoders submitted.
    pub submitted: u64,
    /// Askings with work refused at the outstanding submission bound.
    pub refused_bound: u64,
    /// Askings with work refused by the platform.
    pub refused_permission: u64,
}

#[derive(Default)]
pub(super) struct TickStage {
    outstanding: Vec<Arc<AtomicBool>>,
    stats: TickSubmissionStats,
    timing_slot: Option<usize>,
}

impl TickStage {
    pub(super) const fn stats(&self) -> TickSubmissionStats {
        self.stats
    }

    pub(super) fn admit(&mut self, capacity: usize) -> bool {
        self.outstanding
            .retain(|done| !done.load(Ordering::Acquire));
        if self.outstanding.len() >= capacity {
            self.stats.refused_bound += 1;
            return false;
        }
        true
    }

    pub(super) fn refuse_permission(&mut self) {
        self.stats.refused_permission += 1;
    }

    pub(super) fn submitted(&mut self, queue: &wgpu::Queue) {
        let done = Arc::new(AtomicBool::new(false));
        let completion = Arc::clone(&done);
        queue.on_submitted_work_done(move || completion.store(true, Ordering::Release));
        self.outstanding.push(done);
        self.stats.submitted += 1;
    }

    pub(super) fn bind_timing(&mut self, slot: Option<usize>) {
        self.timing_slot = slot;
    }

    pub(super) fn take_timing(&mut self) -> Option<usize> {
        self.timing_slot.take()
    }

    pub(super) fn retire_device(&mut self) {
        self.outstanding.clear();
        self.timing_slot = None;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod probes {
    use super::*;
    impl TickStage {
        pub(in crate::runtime) fn hold_last(&mut self) -> Arc<AtomicBool> {
            std::mem::take(self.outstanding.last_mut().expect("submitted tick"))
        }

        pub(in crate::runtime) fn outstanding(&self) -> usize {
            self.outstanding.len()
        }

        pub(in crate::runtime) fn release(&mut self, completed: Vec<Arc<AtomicBool>>) {
            self.outstanding = completed;
        }
    }
}

#[cfg(not(test))]
pub(super) mod staging_flush {
    pub(super) fn flush(queue: &wgpu::Queue) {
        queue.submit([]);
    }
}

#[cfg(test)]
pub(super) mod staging_flush {
    use std::cell::Cell;

    thread_local! {
        static ATTEMPTS: Cell<u64> = const { Cell::new(0) };
    }

    pub(in crate::runtime) fn attempts() -> u64 {
        ATTEMPTS.get()
    }

    pub(super) fn flush(queue: &wgpu::Queue) {
        // Count the attempt before wgpu can silently discard a lost-device submit.
        ATTEMPTS.set(ATTEMPTS.get() + 1);
        queue.submit([]);
    }
}
