//! A scripted tick counter for the Metal host tests. No game, timers or store.
use std::time::Duration;
use thrum_core::{
    WorldEpoch,
    sim::{SnapshotId, WorldAdvance, WorldPublication},
};
use thrum_render::{
    extract::SourceTick,
    runtime::{FrameError, FrameWorld},
};

/// The still world's one committed endpoint.
const STILL: SourceTick = SourceTick {
    epoch: 1,
    tick: 0,
    timeline: 0,
};

#[derive(Default)]
pub(super) struct TestClock {
    step: Option<Duration>,
    tick: u64,
}

impl TestClock {
    pub(super) fn at_interval(step: Duration) -> Self {
        Self {
            step: Some(step),
            tick: 0,
        }
    }
}

impl FrameWorld for TestClock {
    type Page = SourceTick;
    fn source(&self) -> SourceTick {
        SourceTick {
            tick: self.tick,
            ..STILL
        }
    }
    fn tick_duration(&self) -> Duration {
        self.step.unwrap_or(Duration::from_secs_f64(1.0 / 60.0))
    }
    fn has_current_page(&self) -> bool {
        true
    }
    fn is_threaded(&self) -> bool {
        false
    }
    fn advance(&mut self, now: Duration) -> Result<WorldAdvance, FrameError> {
        let previous = self.tick;
        if let Some(step) = self.step {
            self.tick = self
                .tick
                .max(u64::try_from(now.as_nanos() / step.as_nanos()).unwrap());
        }
        Ok(WorldAdvance {
            tick: self.tick,
            overload: None,
            completed_ticks: u32::try_from(self.tick - previous).unwrap(),
            queued_ticks: 0,
            projected_changes: 0,
            projection_lost_ticks: 0,
            skipped_publications: 0,
            recovered_publication: false,
            tick_cpu: Duration::ZERO,
        })
    }
    fn publication(&mut self) -> Result<WorldPublication<SourceTick>, FrameError> {
        Ok(WorldPublication {
            id: SnapshotId {
                epoch: WorldEpoch(STILL.epoch),
                tick: self.tick,
            },
            timeline: STILL.timeline,
            page: self.source(),
        })
    }
    fn presentation_alpha_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn display_phase_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn is_interpolating(&self) -> bool {
        false
    }
    fn tick_due_time(&self) -> Option<Duration> {
        None
    }
}
