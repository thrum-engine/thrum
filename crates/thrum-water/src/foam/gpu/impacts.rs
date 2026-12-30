//! A burst belongs to one admitted impact. Transport can hold a tick
//! or re-sample its windows while contacts keep arriving from the wake.
//! Stage the same bounded batch for both foam and airborne water.

use super::settings::{IMPACT_LIMIT, Settings};
use crate::interaction::Kick;

#[derive(Clone, Copy, Default)]
struct Strike {
    shape: [f32; 4],
    travel: [f32; 4],
    salt: f32,
    work_j: f32,
    tick: u64,
    remaining: Option<f32>,
}

#[derive(Default, Clone)]
pub(super) struct Impacts {
    // One full batch can be waiting for contact while the previous
    // batch enters transport. The GPU still sees at most IMPACT_LIMIT.
    hits: [Strike; 2 * IMPACT_LIMIT],
    len: usize,
    next_slot: usize,
    pub(super) dropped: u64,
}

impl Impacts {
    /// Called only on a recording. The committed queue is immutable
    /// until submission, so a failed submission cannot eat a burst.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "the 16-bit seed is exact and the column uses f32 metres"
    )]
    pub(super) fn stage(&mut self, previous: &Self, reset: bool, hits: &[Kick]) {
        self.len = if reset { 0 } else { previous.len };
        self.next_slot = if reset { 0 } else { previous.next_slot };
        self.dropped = previous.dropped;
        self.hits[..self.len].copy_from_slice(&previous.hits[..self.len]);
        let take = hits.len().min(self.hits.len() - self.len);
        self.dropped = self.dropped.saturating_add((hits.len() - take) as u64);
        for kick in &hits[..take] {
            let hit = kick.impulse;
            let path = kick.spray_path();
            let [x, z] = path.place.map(|v| v as f32);
            let (momentum, sweep) = kick.spray();
            self.hits[self.len] = Strike {
                shape: [x, z, hit.radius as f32, momentum],
                // A directed burst uses (-64, 0). Below that, store
                // the solid radius for a vertical air cavity.
                salt: if kick.cavity > 0. {
                    -64. - kick.cavity
                } else if sweep > 0. {
                    -sweep
                } else {
                    (hit.id & 65535) as f32
                },
                work_j: kick.work_j.min(f64::from(f32::MAX)) as f32,
                tick: hit.tick,
                remaining: path.remaining,
                travel: path.travel,
            };
            self.len += 1;
        }
    }

    /// The launch stamp keeps the age of an event on a held tick.
    /// Advance the ring once per hit, even for simultaneous events.
    #[expect(
        clippy::cast_precision_loss,
        reason = "bounded ages and the 16 slots fit f32"
    )]
    pub(super) fn release(
        &mut self,
        settings: &mut Settings,
        tick: u64,
        seconds: f32,
        dt: f32,
    ) -> usize {
        let mut waiting = 0;
        let mut used = 0;
        // The frame clock is interpolated. A contact stamp is relative
        // to the simulation endpoint, independent of presentation phase.
        let endpoint = seconds + f32::from_bits(settings.window[3]);
        for at in 0..self.len {
            let strike = self.hits[at];
            // New air is entrained after the instant of impact. Putting
            // it in the endpoint the object is still approaching would
            // blend the splash into earlier frames on a multi-tick step.
            if strike.tick == tick && strike.remaining.is_some() {
                if waiting < IMPACT_LIMIT {
                    self.hits[waiting] = strike;
                    waiting += 1;
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                continue;
            }
            if used == IMPACT_LIMIT {
                self.dropped = self.dropped.saturating_add(1);
                continue;
            }
            let i = used;
            used += 1;
            settings.strikes[i] = strike.shape;
            settings.tracks[i] = strike.travel;
            let age = (tick.saturating_sub(strike.tick) as f32
                + strike.remaining.unwrap_or_default())
                * dt;
            settings.release[i] = [
                endpoint - age,
                strike.salt,
                self.next_slot as f32,
                strike.work_j,
            ];
            self.next_slot = (self.next_slot + 1) % IMPACT_LIMIT;
        }
        self.len = waiting;
        settings.hold[3] = used as f32;
        used
    }
}
