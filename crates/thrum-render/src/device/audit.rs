//! Test-only graph construction counts. All devices and all encoders
//! can run concurrently without adopting one another's observations.
use std::sync::{Arc, Mutex};

/// Successful graph compiles for one device generation, split by surface ownership.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SurfaceGraphCompiles {
    /// Host scene-only graphs.
    pub scene_only: usize,
    /// Host scene graphs that include a surface consumer.
    pub scene_and_surface: usize,
    /// Standalone surface-only graphs.
    pub surface_only: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GraphAudit(Arc<Mutex<SurfaceGraphCompiles>>);

impl GraphAudit {
    pub(crate) fn read(&self) -> SurfaceGraphCompiles {
        *self.0.lock().expect("graph audit")
    }

    pub(crate) fn compiled(&self, pass_count: usize, has_surface: bool) {
        let mut counts = self.0.lock().expect("graph audit");
        if !has_surface {
            counts.scene_only += 1;
        } else if pass_count == 1 {
            counts.surface_only += 1;
        } else {
            counts.scene_and_surface += 1;
        }
    }
}
