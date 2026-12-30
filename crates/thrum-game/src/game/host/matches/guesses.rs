//! How much of this machine's world can be played ahead, and which
//! confirmed endpoints the test harness still needs to compare.
use std::{collections::VecDeque, time::Duration};
#[cfg(feature = "dev")]
use thrum_network::session::PlayedAhead;

/// The last ticks whose cost is kept. Their middle one speaks for all, so that a stall of the machine does not.
const COSTS: usize = 32;
/// What a tick in a row of ticks is taken to cost of one by itself, before any row has been stepped. It is hopeful: the
/// two cost about the same. A world that proves too dear is given up in half a second, and one that is never tried
/// is never found out.
const IN_A_ROW: f64 = 0.5;

/// What a tick of this world costs here, where it is one of the row of ticks that a wrong guess takes back.
pub(super) enum Cost {
    /// By the machine's clock.
    Measured {
        /// Of ticks stepped one at a time, each a sixtieth of a second after the last.
        alone: VecDeque<Duration>,
        /// Of the ticks of each row that was stepped again.
        again: VecDeque<Duration>,
        /// Such a row so far, with the time it took to go back.
        row: Option<(Duration, u32)>,
    },
    /// A test's own word, in microseconds.
    Said(f64),
}

impl Default for Cost {
    fn default() -> Self {
        Self::Measured {
            alone: VecDeque::new(),
            again: VecDeque::new(),
            row: None,
        }
    }
}

fn push(costs: &mut VecDeque<Duration>, cost: Duration) {
    if costs.len() == COSTS {
        costs.pop_front();
    }
    costs.push_back(cost);
}

/// The middle one of these, in microseconds.
fn middle(costs: &VecDeque<Duration>) -> f64 {
    let count = costs.len();
    if count == 0 {
        return 0.0;
    }
    let mut samples = [Duration::ZERO; COSTS];
    let (a, b) = costs.as_slices();
    samples[..a.len()].copy_from_slice(a);
    samples[a.len()..count].copy_from_slice(b);
    // Keep the upper of the two middle readings for an even count.
    let (_, middle, _) = samples[..count].select_nth_unstable(count / 2);
    middle.as_secs_f64() * 1e6
}

impl Cost {
    #[expect(clippy::cast_precision_loss, reason = "a tick is not years long")]
    pub(super) fn said(cost: crate::Seconds) -> Self {
        Self::Said(cost.ticks(1_000_000) as f64)
    }

    pub(super) fn micros(&self) -> f64 {
        match self {
            Self::Said(micros) => *micros,
            Self::Measured { alone, again, .. } => {
                if again.is_empty() {
                    middle(alone) * IN_A_ROW
                } else {
                    middle(again)
                }
            }
        }
    }

    /// A tick was stepped, and it is one of a row that is stepped `again` or not.
    pub(super) fn stepped(&mut self, took: Duration, now_there: bool) {
        let Self::Measured { alone, again, row } = self else {
            return;
        };
        let Some((time, ticks)) = row else {
            return push(alone, took);
        };
        *time += took;
        *ticks += 1;
        if now_there {
            push(again, *time / *ticks);
            *row = None;
        }
    }

    pub(super) fn went_back(&mut self, took: Duration) {
        if let Self::Measured { row, .. } = self {
            row.get_or_insert((Duration::ZERO, 0)).0 += took;
        }
    }
}

/// What a guest needs to play ahead besides its world.
#[derive(Default)]
pub(super) struct Guesses {
    pub(super) cost: Cost,
    /// The first control line that only the whole world can answer, and what in it asks for that.
    pub(super) waits: Option<(&'static str, String)>,
    /// The choice that a maker was last told of.
    #[cfg(feature = "dev")]
    pub(super) told: Option<bool>,
    /// Each confirmed tick with its world's digest, for a test that compares machines.
    pub(super) endpoints: Option<VecDeque<(u64, u64)>>,
}

impl Guesses {
    /// What this guest plays ahead of its host, and why no more.
    #[cfg(feature = "dev")]
    pub(super) fn explain(&self, ahead: PlayedAhead, alone: bool) -> String {
        let ms = |micros: f64| format!("{:.2} ms", micros / 1e3);
        let ticks = ahead.ticks + 1;
        let Some(cost) = ahead.tick_cost else {
            return "Nothing is played ahead of the host: this game keeps too few ticks of history to go back over."
                .to_owned();
        };
        let (bill, allowed) = (ms(cost * ticks as f64), ms(ahead.allowance));
        let cost = ms(cost);
        if ahead.world {
            return format!(
                "The whole world is played ahead of the host: a tick costs {cost} here, so a wrong guess costs {bill} for its {ticks} ticks, and {allowed} are allowed."
            );
        }
        let dear = format!(
            "a tick of the whole world costs {cost} here, and a wrong guess would cost {bill} for its {ticks} ticks, where {allowed} are allowed"
        );
        match &self.waits {
            Some((rule, more)) if !alone => format!(
                "Nothing is played ahead of the host: {dear}, and {rule} takes {more}, so a character cannot be played ahead alone."
            ),
            _ if alone => {
                format!("Only this player's character is played ahead of the host: {dear}.")
            }
            _ => format!(
                "Nothing is played ahead of the host: {dear}, and no control line is to be run alone."
            ),
        }
    }

    pub(super) fn retain(&mut self, tick: u64, digest: u64) {
        let Some(endpoints) = &mut self.endpoints else {
            return;
        };
        if endpoints.len() >= 512 {
            endpoints.pop_front();
        }
        endpoints.push_back((tick, digest));
    }
}

#[cfg(test)]
mod tests;
