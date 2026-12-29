//! One revocable permission for tick, view, readback and staging commands.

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
