//! Signals shared by UIKit and the render owner between frame requests.

use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::Instant,
};

const MAX_CALLBACKS: usize = 4096;

/// For how many refreshes each picture should stay up, as the last picture's governor asks.
static PICTURE_REFRESHES: AtomicU8 = AtomicU8::new(1);

pub(super) fn picture_refreshes() -> u8 {
    PICTURE_REFRESHES.load(Ordering::Acquire)
}

pub(super) fn set_picture_refreshes(refreshes: u8) {
    PICTURE_REFRESHES.store(refreshes, Ordering::Release);
}

/// Flags the shell sets and the owner reads; none orders frame admission.
#[derive(Default)]
pub(super) struct Signals {
    pub(super) headroom: AtomicU64,
    pub(super) capture: AtomicU64,
    pub(super) capture_callbacks: Callbacks,
    /// Optional game qualification command for its render owner.
    pub(super) game_command: AtomicU64,
    /// Foreground transitions observed by the inline world's clock.
    pub(super) resumes: AtomicU64,
    /// Route only: destroy the device at the owner's next opportunity.
    pub(super) lose_now: AtomicBool,
    /// Route only: hold the next recovery after preparation, before the
    /// refit check and publication.
    pub(super) hold_recover: AtomicBool,
    /// Route only: wake the shell once with the previous generation's loss,
    /// through the same path wgpu's lost callback uses.
    pub(super) stale_wake: AtomicBool,
    /// The app is in the background: no recovery may prepare or publish.
    pub(super) background: Arc<AtomicBool>,
}

/// UIKit appends only during a session and never waits on the observer.
#[derive(Default)]
pub(super) struct Callbacks {
    rows: Mutex<Option<Vec<(Instant, f64)>>>,
    lost: AtomicU64,
    enabled: AtomicBool,
}
impl Callbacks {
    pub(super) fn observe(&self, target: f64) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        match self.rows.try_lock() {
            Ok(mut rows) => {
                if let Some(rows) = &mut *rows {
                    if rows.len() < MAX_CALLBACKS {
                        rows.push((Instant::now(), target));
                    } else {
                        self.lost.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Err(_) => {
                self.lost.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    pub(super) fn begin(&self) {
        *self
            .rows
            .lock()
            .expect("capture callback lock is never held across fallible work") =
            Some(Vec::with_capacity(MAX_CALLBACKS));
        self.lost.store(0, Ordering::Relaxed);
        self.enabled.store(true, Ordering::Relaxed);
    }
    pub(super) fn end(&self, origin: Instant, opportunities: &[Value]) -> Value {
        self.enabled.store(false, Ordering::Relaxed);
        let rows = self
            .rows
            .lock()
            .expect("capture callback lock is never held across fallible work")
            .take()
            .unwrap_or_default();
        json!({"lost":self.lost.load(Ordering::Relaxed),"rows":rows.into_iter().map(|(time,target)| {
            let used=opportunities.iter().any(|row|row["target_media_seconds"].as_f64()==Some(target));
            json!({"ns":time.saturating_duration_since(origin).as_nanos(),"target_media_seconds":target,
                "reason":if used {"dispatched-to-render-owner"} else {"pending-target-coalesced-or-session-ended"}})
        }).collect::<Vec<_>>()})
    }
}
