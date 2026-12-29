//! A platform may supply a scheduling policy before the first window.
//! Only the constructor is shared. Each worker keeps its own policy and
//! can restore its own scheduling class when the window is hidden.

use std::sync::OnceLock;

type Policy = Box<dyn FnMut() + Send>;
static INSTALL: OnceLock<fn() -> Policy> = OnceLock::new();

/// Supply the constructor for each native worker's scheduling policy.
/// The first installation lasts until process exit.
pub fn before_frame_work(new: fn() -> Policy) {
    let _ = INSTALL.set(new);
}

/// Scheduling policy owned by a single native worker loop.
#[derive(Default)]
pub struct FrameThread {
    policy: Option<Policy>,
}

impl FrameThread {
    /// Apply the policy on the worker itself. A crew can predate the first window.
    pub fn starting(&mut self) {
        if self.policy.is_none() {
            self.policy = INSTALL.get().map(|new| new());
        }
        if let Some(apply) = &mut self.policy {
            apply();
        }
    }
}
