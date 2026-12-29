//! Development-only reflection and connection support. World edits are retained tick inputs.

pub use crate::ids::action::ActionEdit;
pub(crate) use crate::ids::action::SeatAction;
pub use crate::ids::value::{FieldValue, field_unknown, fields_value, variants_shape};
pub(crate) use crate::ids::value::{
    array, field_missing, names_match, scalar, select_field, sequence_shape, short_type,
};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub(crate) use web_time::Instant;

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

pub(crate) struct Profile {
    /// A profile subscriber or explicit frame-cost request wants the live rows.
    pub(crate) active: bool,
    /// An attached display also retains a small running history of late frames.
    pub(crate) late: bool,
    late_work: AtomicU64,
    rows: Box<[AtomicU64]>,
    /// Each rule's time, runs and newborns over the ticks since the host last took them.
    call: Box<[(AtomicU64, AtomicU32, AtomicU32)]>,
    call_ticks: AtomicU32,
    starting_scene: AtomicUsize,
    work: AtomicU64,
}

impl Profile {
    pub(crate) fn new(slots: usize) -> Self {
        Self {
            active: true,
            late: false,
            late_work: AtomicU64::default(),
            starting_scene: AtomicUsize::default(),
            rows: (0..slots).map(|_| AtomicU64::default()).collect(),
            call: (0..slots).map(|_| Default::default()).collect(),
            call_ticks: AtomicU32::default(),
            work: AtomicU64::default(),
        }
    }

    /// Take what each rule did over the ticks since the last take, and count those ticks.
    pub(crate) fn take_call(&self) -> (u32, Vec<late::Ran>) {
        let rules = self
            .call
            .iter()
            .enumerate()
            // Most rules of a game wait for something, and a look costs less than an exchange.
            .filter(|(_, (_, runs, _))| runs.load(Relaxed) > 0)
            .map(|(index, (nanos, runs, spawned))| late::Ran {
                index,
                nanos: nanos.swap(0, Relaxed),
                runs: runs.swap(0, Relaxed),
                spawned: spawned.swap(0, Relaxed),
            })
            .collect();
        (self.call_ticks.swap(0, Relaxed), rules)
    }

    pub(crate) fn timing(&self) -> bool {
        self.active || self.late
    }

    pub(crate) fn late_work(&self) -> u64 {
        self.late_work.load(Relaxed)
    }

    pub(crate) fn clock(&self) -> Instant {
        // Count each reading once, including readings made solely for
        // retrospective hitch reports after the last profile is closed.
        let work = if self.active {
            &self.work
        } else {
            &self.late_work
        };
        work.fetch_add(1, Relaxed);
        Instant::now()
    }

    pub(crate) fn record(&self, index: usize, start: Instant, spawned: usize) {
        let nanos = self.clock().saturating_duration_since(start).as_nanos();
        let nanos = u64::try_from(nanos).unwrap_or(u64::MAX);
        if self.active {
            self.rows[index].fetch_add(nanos, Relaxed);
        }
        let (call, runs, newborn) = &self.call[index];
        call.fetch_add(nanos, Relaxed);
        runs.fetch_add(1, Relaxed);
        if spawned > 0 {
            newborn.fetch_add(u32::try_from(spawned).unwrap_or(u32::MAX), Relaxed);
        }
    }

    pub(crate) fn begin_tick(&self, scene: usize) {
        self.call_ticks.fetch_add(1, Relaxed);
        if !self.active {
            return;
        }
        self.starting_scene.store(scene, Relaxed);
        for row in &self.rows {
            row.store(0, Relaxed);
        }
    }

    pub(crate) fn starting_scene(&self) -> usize {
        self.starting_scene.load(Relaxed)
    }

    pub(crate) fn nanos(&self, index: usize) -> u64 {
        self.rows[index].load(Relaxed)
    }

    pub(crate) fn count_prefab(&self) {
        self.work.fetch_add(1, Relaxed);
    }

    pub(crate) fn work(&self) -> u64 {
        self.work.load(Relaxed)
    }
}

#[derive(serde::Serialize)]
pub(crate) struct RuleTime {
    pub(crate) scene: std::borrow::Cow<'static, str>,
    pub(crate) phase: Option<FieldValue>,
    pub(crate) rule: std::borrow::Cow<'static, str>,
    pub(crate) nanos: u64,
}

/// A virtual device control tied to the player's stay. The screen binding
/// epoch gates a hold or press. For an absolute heading it records whether
/// the request arrived in context, or which epoch last sampled the angle.
pub(crate) struct LinkedAction {
    pub(crate) action: SeatAction,
    pub(crate) player: crate::Player,
    pub(crate) context: Option<crate::InputContext>,
    pub(crate) epoch: Option<u64>,
}

impl LinkedAction {
    pub(crate) fn eligible(&self, screen: &crate::frame::input::ScreenInput) -> bool {
        self.epoch.is_some() && self.epoch == screen.binding_epoch(self.context)
    }
}

pub use thrum_link::costs;
mod edits;
pub(crate) mod late;
#[cfg(thrum_play)]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", target_arch = "wasm32")),
    expect(dead_code, reason = "only a game with a picture is pointed at")
)]
pub(crate) mod pointing;
pub(crate) mod seen;
mod wire;
pub(crate) use wire::VERSION;
#[cfg(all(thrum_play, target_os = "macos"))]
pub(crate) use wire::{EngineReply, PendingCodeReload, PixelAsk};

pub(crate) use wire::{
    Address, Connection, CostOperation, CostsAsked, EntityWatch, Envelope, Group, Layers,
    PictureAsk, Pointed, Request, SceneValue,
};

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn closing_a_profile_stops_row_updates_and_still_accounts_for_late_frames() {
        let mut clocks = Profile::new(1);
        clocks.late = true;
        clocks.begin_tick(2);
        clocks.record(0, clocks.clock(), 1);
        let before = clocks.nanos(0);
        assert_eq!(clocks.work(), 2);
        assert_eq!(clocks.late_work(), 0);
        clocks.active = false;
        assert!(clocks.timing());
        clocks.begin_tick(3);
        clocks.record(0, clocks.clock(), 2);
        assert_eq!(clocks.work(), 2);
        assert_eq!(clocks.late_work(), 2);
        assert_eq!(clocks.nanos(0), before);
        assert_eq!(clocks.starting_scene(), 2);
        let (ticks, rows) = clocks.take_call();
        assert_eq!((ticks, rows[0].runs, rows[0].spawned), (2, 2, 3));
        clocks.late = false;
        assert!(!clocks.timing());
    }
}
