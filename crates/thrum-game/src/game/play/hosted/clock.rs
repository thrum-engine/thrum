//! One window's tick budget. A rules trip spends its reserved tick only
//! after the session gets its world back. A closed window or opening scene
//! holds that clock without consuming the unreturned credit.

use std::{num::NonZeroU32, time::Duration};

use thrum_core::{
    ClockConfig, ClockError, ClockReport, ClockState, TickClock, sim::PublicationPage,
};
use thrum_render::{extract::SourceTick, runtime::FrameError};

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub(super) use web_time::Instant;

pub(super) struct Clock {
    ticks: TickClock,
    host_paused: bool,
    /// The game cannot begin until its models are present or a tool corrects it.
    held: bool,
    overload: Option<u64>,
}

impl Clock {
    pub(super) fn new(rate: u32, paused: bool) -> Result<Self, ClockError> {
        let settings = ClockConfig {
            tick_hz: NonZeroU32::new(rate).expect("validated tick rate"),
            max_queued_ticks: NonZeroU32::new(32).expect("nonzero queue"),
            max_ticks_per_call: NonZeroU32::new(32).expect("nonzero callback limit"),
        };
        let mut clock = TickClock::new(settings, Duration::ZERO)?;
        if paused {
            clock.pause();
        }
        Ok(Self {
            ticks: clock,
            host_paused: false,
            held: false,
            overload: None,
        })
    }

    pub(super) const fn ticks(&self) -> &TickClock {
        &self.ticks
    }

    pub(super) const fn held(&self) -> bool {
        self.held
    }

    pub(super) const fn host_paused(&self) -> bool {
        self.host_paused
    }

    pub(super) const fn overload(&self) -> Option<u64> {
        self.overload
    }

    /// The replacement program starts from its next picture and inherits
    /// any pause the window still holds.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn install(&mut self, next: Self) {
        self.ticks = next.ticks;
        self.ticks.pause();
        self.held = true;
        self.overload = None;
    }

    pub(super) fn pause(&mut self) {
        self.host_paused = true;
        self.ticks.pause();
    }

    pub(super) fn resume(&mut self, now: Duration, paused: bool) -> Result<(), ClockError> {
        self.host_paused = false;
        self.overload = None;
        // The outstanding trip will discharge its credit before resuming.
        if !self.held && !paused && self.ticks.queued_ticks() == 0 {
            self.ticks.resume(now)?;
        }
        Ok(())
    }

    pub(super) fn stop_playback(&mut self) {
        self.ticks.pause();
    }

    #[cfg(feature = "dev")]
    pub(super) const fn hold(&mut self) {
        self.held = true;
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn after_match(&mut self, now: Duration, paused: bool) -> Result<(), FrameError> {
        self.ticks.pause();
        self.sync_pause(paused, now)
    }

    pub(super) fn scene(
        &mut self,
        now: Duration,
        opening: bool,
        changed: bool,
        paused: impl FnOnce() -> bool,
    ) -> Result<(), FrameError> {
        if opening {
            self.ticks.pause();
        } else if !self.host_paused && (self.held || changed) {
            self.sync_pause(paused(), now)?;
        }
        self.held = opening;
        Ok(())
    }

    pub(super) fn sync_pause(&mut self, paused: bool, now: Duration) -> Result<(), FrameError> {
        let clock = &mut self.ticks;
        if paused {
            clock.pause();
        } else if clock.state() == ClockState::Paused && clock.queued_ticks() == 0 {
            clock
                .resume(now)
                .map_err(|error| FrameError::World(error.to_string()))?;
        }
        Ok(())
    }

    pub(super) fn advance<E>(
        &mut self,
        now: Duration,
        step: impl FnMut() -> Result<(), E>,
    ) -> Result<ClockReport<E>, FrameError> {
        self.ticks
            .advance(now, u32::MAX, step)
            .map_err(|error| FrameError::World(error.to_string()))
    }

    pub(super) fn note<E>(&mut self, report: &ClockReport<E>) {
        if report.state == ClockState::Overloaded {
            self.overload.get_or_insert(report.refused_on_overload);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn account(&mut self, now: Duration, spend: u32) -> Result<ClockReport<()>, FrameError> {
        self.ticks
            .advance(now, spend, || Ok(()))
            .map_err(|why| FrameError::World(why.to_string()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn reserved(&mut self, now: Duration) -> Result<bool, FrameError> {
        let report = self.account(now, 0)?;
        self.note(&report);
        Ok(report.queued > 0 && self.overload.is_none())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn receipt(
        &mut self,
        now: Duration,
        paused: impl FnOnce() -> bool,
    ) -> Result<(), FrameError> {
        let report = self.account(now, 1)?;
        self.note(&report);
        self.sync_pause(self.host_paused || paused(), now)
    }

    /// A closed worker finished the trip inline in the same call.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn inline_receipt(&mut self, now: Duration) -> Result<(), FrameError> {
        self.account(now, 1)?;
        Ok(())
    }
}

/// Identity belongs to the committed page even when the game clock paused.
pub(super) fn published_source(page: &PublicationPage) -> SourceTick {
    let id = page.id();
    SourceTick {
        epoch: id.epoch.0,
        timeline: page.timeline(),
        tick: id.tick,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{Clock, ClockState, Duration};

    #[test]
    fn the_host_can_pause_with_a_trip_out_and_only_its_receipt_spends_the_tick() {
        let mut clock = Clock::new(60, false).unwrap();
        assert!(clock.reserved(Duration::from_millis(17)).unwrap());
        assert_eq!(clock.ticks().queued_ticks(), 1);
        clock.pause();
        let later = Duration::from_secs(5);
        clock.resume(later, false).unwrap();
        assert_eq!(clock.ticks().queued_ticks(), 1);
        assert_eq!(clock.ticks().state(), ClockState::Paused);
        clock.receipt(later, || false).unwrap();
        assert_eq!(clock.ticks().queued_ticks(), 0);
        assert_eq!(clock.ticks().state(), ClockState::Active);
        assert!(!clock.reserved(later).unwrap());
    }

    #[test]
    fn holding_an_opening_scene_cannot_accrue_an_overload() {
        let mut clock = Clock::new(60, false).unwrap();
        clock
            .scene(Duration::ZERO, true, false, || unreachable!())
            .unwrap();
        assert!(clock.held());
        let next = Duration::from_secs(50);
        clock.scene(next, false, false, || false).unwrap();
        assert!(!clock.held());
        assert!(!clock.reserved(next).unwrap());
        assert!(clock.overload().is_none());
        assert!(clock.reserved(next + Duration::from_millis(17)).unwrap());
        clock
            .inline_receipt(next + Duration::from_millis(17))
            .unwrap();
        assert_eq!(clock.ticks().queued_ticks(), 0);
    }
}
