//! A diagnostic travels with the requesting device handle, including on a worker.
use std::fmt;
use std::sync::Arc;
/// Stages exposed to creation-counter tests for coordinating two Metal requests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimestampQueryRequestStage {
    /// The request has selected Metal and is about to take the process lock.
    Waiting,
    /// The trial buffers were released and the process lock is still held.
    Admitted,
}

/// A witness of one caller's attempt to use the process-wide Metal timestamp budget.
#[derive(Clone)]
pub struct TimestampProbe(Arc<dyn Fn(TimestampQueryRequestStage) + Send + Sync>);

impl fmt::Debug for TimestampProbe {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("TimestampProbe")
    }
}

impl TimestampProbe {
    /// Observe the waiting and admitted stages of an allocation.
    pub fn new(f: impl Fn(TimestampQueryRequestStage) + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub(crate) fn notify(&self, stage: TimestampQueryRequestStage) {
        self.0(stage);
    }
}
