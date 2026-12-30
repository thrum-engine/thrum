//! Foreground permission follows the device through preparation, before a
//! presenter or a tick stage exists. Each candidate owns its pending uploads.

use std::sync::{Arc, Mutex, PoisonError};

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

struct Pending {
    lease: Box<dyn SubmissionLease + Send + Sync>,
    initialization: Mutex<Vec<wgpu::CommandBuffer>>,
}

/// Cloning the site shares its permission and initialization commands. A
/// rejected candidate drops the commands together with its device handles.
#[derive(Clone, Default)]
pub(crate) struct Setup(Option<Arc<Pending>>);

impl Setup {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn new(lease: impl SubmissionLease + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Pending {
            lease: Box::new(lease),
            initialization: Mutex::default(),
        })))
    }

    pub(crate) fn permitted(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|pending| pending.lease.permits_frame())
    }

    pub(crate) fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
        if let Some(pending) = &self.0 {
            pending.lease.with_entry(record);
        } else {
            record(&|| true);
        }
    }

    pub(crate) fn send(
        &self,
        queue: &wgpu::Queue,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
        retain: bool,
    ) -> Option<wgpu::SubmissionIndex> {
        let Some(pending) = &self.0 else {
            return Some(queue.submit(commands));
        };
        let mut earlier = pending
            .initialization
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !pending.lease.permits_frame() {
            if retain {
                earlier.extend(commands);
            }
            return None;
        }
        let initialization = std::mem::take(&mut *earlier);
        drop(earlier);
        Some(queue.submit(initialization.into_iter().chain(commands)))
    }

    pub(crate) fn resume(&self, queue: &wgpu::Queue) -> bool {
        let Some(pending) = &self.0 else {
            return true;
        };
        let mut earlier = pending
            .initialization
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !pending.lease.permits_frame() {
            return false;
        }
        if !earlier.is_empty() {
            let uploads = std::mem::take(&mut *earlier);
            drop(earlier);
            queue.submit(uploads);
        }
        true
    }
}
