//! Plays the whole world ahead of the host, on guesses that are taken back when the truth differs.
//!
//! A client's own input reaches the host after a trip there, and comes back in a set after a trip here. Until
//! then a world that is cheap enough to step again is stepped on what this player did and what the others were last
//! known to do. A set that says just what was guessed is kept at no cost. For any other the world goes back to the
//! last confirmed tick, takes the set, and is guessed anew as far as the picture had got.
use std::collections::VecDeque;

use thrum_core::sim::InputFrame;

use super::replica::{Fault, Replica};
use crate::{
    input_batch::ActionWire,
    session::{
        clock::{Playout, Stall},
        prediction::PredictionEvent,
        protocol::{MATCH_EPOCH, PlayedAhead, SLOTS, Settings, World, frame},
    },
};

/// The shares of a tick's time that playing ahead may take: it starts below the first and stops above the second.
const STARTS_BELOW: f64 = 0.25;
const STOPS_ABOVE: f64 = 0.5;
/// How long the world must have cost too much before the client stops, in microseconds.
const TOO_DEAR_FOR: u64 = 500_000;
/// How long the client then waits before it plays ahead again. Each further stop doubles it, up to the second, and as
/// long again without trouble halves it.
const FIRST_WAIT: u64 = 10_000_000;
const LONGEST_WAIT: u64 = 160_000_000;
/// The picture follows the player's input line this much faster or slower for each tick between them, up to the most.
const FOLLOWS: f64 = 0.05;
const MOST_HASTE: f64 = 0.1;
/// A picture further from its line than this many ticks goes there at once.
const LEAPS: f64 = 8.0;

pub(super) struct Ahead<A> {
    /// Whether the world is now played ahead.
    on: bool,
    /// The player's own input for ticks the host has not confirmed, as the wire rounds it, in tick order.
    own: VecDeque<InputFrame<A>>,
    /// What each guess was stepped with, oldest first. The world stands this many ticks past the confirmed one.
    guesses: VecDeque<Box<[InputFrame<A>; SLOTS]>>,
    spare: Vec<Box<[InputFrame<A>; SLOTS]>>,
    /// The tick of the newest own input, and when it was written.
    written: (u64, u64),
    /// Where the picture is on the tick line, and how fast it goes.
    position: f64,
    rate: f64,
    at: u64,
    stalled: Option<Stall>,
    /// When the world began to cost too much, when it may be tried again, and how long the next wait is.
    dear_since: Option<u64>,
    waits_until: u64,
    wait: u64,
    /// Since when the world has been played ahead with no trouble, or when that last shortened the wait.
    well_since: u64,
}

impl<A> Default for Ahead<A> {
    fn default() -> Self {
        Self {
            on: false,
            own: VecDeque::new(),
            guesses: VecDeque::new(),
            spare: Vec::new(),
            written: (0, 0),
            position: 0.0,
            rate: 1.0,
            at: 0,
            stalled: None,
            dear_since: None,
            waits_until: 0,
            wait: FIRST_WAIT,
            well_since: 0,
        }
    }
}

impl<A> Ahead<A> {
    pub(super) const fn on(&self) -> bool {
        self.on
    }

    /// The ticks the world stands past the last one confirmed.
    fn guessed(&self) -> u64 {
        self.guesses.len() as u64
    }

    pub(super) fn wrote(&mut self, frame: InputFrame<A>, now: u64, span: usize) {
        self.written = (frame.tick, now);
        self.own.push_back(frame);
        while self.own.len() > span {
            self.own.pop_front();
        }
    }

    /// Where the picture should be: a tick behind the newest input as it is written, and at it when the next is due.
    fn line(&self, now: u64, settings: Settings) -> f64 {
        let (tick, at) = self.written;
        let since = now.saturating_sub(at) as f64 / f64::from(settings.tick_us);
        tick.saturating_sub(1) as f64 + since.min(1.0)
    }

    pub(super) fn sample(&self, now: u64, world: u64, settings: Settings) -> Playout {
        let elapsed = now.saturating_sub(self.at) as f64 / f64::from(settings.tick_us);
        Playout {
            position: (self.position + elapsed * self.rate).min(world as f64),
            rate: self.rate,
        }
    }

    /// Move the picture on, and return the tick the world must have reached to draw it.
    fn follow(&mut self, now: u64, confirmed: u64, settings: Settings) -> u64 {
        let line = self.line(now, settings);
        let elapsed = now.saturating_sub(self.at);
        let next = self.position + elapsed as f64 / f64::from(settings.tick_us) * self.rate;
        let off = line - next;
        self.position = if off.abs() > LEAPS {
            line
        } else {
            next.min(self.written.0 as f64)
        };
        self.rate = 1.0 + (off * FOLLOWS).clamp(-MOST_HASTE, MOST_HASTE);
        self.at = now.max(self.at);
        // With no word from the host for this long, whatever is guessed is wrong. The picture waits.
        let farthest = (confirmed + settings.prediction_ticks() as u64).max(1);
        if self.position >= farthest as f64 {
            self.position = farthest as f64;
            let position = self.position;
            self.stalled
                .get_or_insert(Stall {
                    position,
                    duration_us: 0,
                    work_cap: false,
                })
                .duration_us += elapsed;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a position is a tick that is not negative"
        )]
        let from = self.position as u64;
        (from + 1).min(farthest).min(self.written.0)
    }

    /// Whether the world may be played ahead, by what a tick of it costs and how many are guessed.
    pub(super) fn choose(
        &mut self,
        now: u64,
        cost: Option<f64>,
        ticks: u64,
        settings: Settings,
    ) -> bool {
        let Some(cost) = cost else {
            return false;
        };
        let share = bill(cost, ticks) / f64::from(settings.tick_us);
        if !self.on {
            self.well_since = now;
            return now >= self.waits_until && share <= STARTS_BELOW;
        }
        if share <= STOPS_ABOVE {
            self.dear_since = None;
            if now - self.well_since >= self.wait {
                self.wait = (self.wait / 2).max(FIRST_WAIT);
                self.well_since = now;
            }
            return true;
        }
        self.well_since = now;
        let since = *self.dear_since.get_or_insert(now);
        if now - since < TOO_DEAR_FOR {
            return true;
        }
        self.dear_since = None;
        self.waits_until = now + self.wait;
        self.wait = (self.wait * 2).min(LONGEST_WAIT);
        false
    }

    pub(super) fn forget(&mut self) {
        self.on = false;
        self.stalled = None;
        self.dear_since = None;
        while let Some(frames) = self.guesses.pop_front() {
            self.spare.push(frames);
        }
    }
}

/// The time a set costs that says something else than was guessed: its own tick and every guess after it.
fn bill(cost: f64, ticks: u64) -> f64 {
    cost * (ticks + 1) as f64
}

impl<A: Clone + PartialEq> Ahead<A> {
    pub(super) fn summary(
        &self,
        settings: Settings,
        ticks: u64,
        tick_cost: Option<f64>,
    ) -> PlayedAhead {
        PlayedAhead {
            world: self.on,
            ticks,
            tick_cost,
            allowance: f64::from(settings.tick_us)
                * if self.on { STOPS_ABOVE } else { STARTS_BELOW },
        }
    }

    pub(super) fn stepped(&self, world: &impl World<Action = A>) -> u64 {
        world.tick() - self.guessed()
    }

    pub(super) fn settle<W: World<Action = A>, Codec>(&mut self, replica: &mut Replica<W, Codec>) {
        let guessed = self.guessed();
        if guessed == 0 {
            return;
        }
        // A world that cannot go back over its own guesses is of no more use than one that differs from the host's.
        if replica.world.take_back(guessed).is_err() {
            replica.fault = Some(Fault {
                tick: replica.world.tick(),
                actual: None,
                parts: Vec::new(),
            });
        }
        while let Some(frames) = self.guesses.pop_front() {
            self.spare.push(frames);
        }
    }

    pub(super) fn start(&mut self, now: u64, settings: Settings) {
        self.on = true;
        self.rate = 1.0;
        self.at = now;
        self.position = self.line(now, settings);
    }

    /// Keep confirmed guesses in order, then replay from the first disagreement.
    pub(super) fn reconcile<W: World<Action = A>, Codec: ActionWire<A>, State>(
        &mut self,
        replica: &mut Replica<W, Codec>,
        slot: usize,
        held: u64,
        settings: Settings,
        observe: &mut impl FnMut(PredictionEvent<State>),
    ) -> Option<u64> {
        while self.guessed() > 0
            && self.stepped(&replica.world) < held
            && replica.guessed_right(&self.guesses[0], self.stepped(&replica.world) + 1, slot)
            && replica.world.keep(self.stepped(&replica.world) + 1)
        {
            let tick = self.stepped(&replica.world) + 1;
            replica.accept(tick);
            let frames = self.guesses.pop_front().expect("checked guess");
            self.spare.push(frames);
            observe(PredictionEvent::Compared {
                tick,
                admitted: true,
                equal: true,
            });
        }
        if self.stepped(&replica.world) < held {
            let first = self.stepped(&replica.world) + 1;
            let ticks = self.guessed();
            let cause = self
                .guesses
                .front()
                .and_then(|guess| replica.mistaken(guess, first, slot));
            self.settle(replica);
            for _ in 0..settings.catch_up {
                if replica.fault.is_some() || !replica.commit(slot, &mut |_, _, _| {}) {
                    break;
                }
            }
            if let Some(cause) = cause {
                observe(PredictionEvent::Replayed {
                    tick: first,
                    ticks,
                    cause,
                });
            }
        }
        if replica.fault.is_some() {
            return None;
        }
        let stepped = self.stepped(&replica.world);
        while self.own.front().is_some_and(|own| own.tick <= stepped) {
            self.own.pop_front();
        }
        Some(stepped)
    }

    pub(super) fn play<W: World<Action = A>, Codec>(
        &mut self,
        replica: &mut Replica<W, Codec>,
        own_slot: usize,
        at: u64,
        stepped: u64,
        settings: Settings,
    ) {
        let head = self.follow(at, stepped, settings);
        while replica.world.tick() < head {
            if !self.guess(replica, own_slot, settings.digest_interval) {
                break;
            }
        }
    }

    /// Step once on this player's input and on what the others were last known to do.
    fn guess<W: World<Action = A>, Codec>(
        &mut self,
        replica: &mut Replica<W, Codec>,
        own_slot: usize,
        interval: u16,
    ) -> bool {
        let tick = replica.world.tick() + 1;
        let mut frames = self.spare.pop().unwrap_or_else(|| {
            Box::new(std::array::from_fn(|slot| {
                frame(slot, MATCH_EPOCH, tick, tick, [0.0; 3])
            }))
        });
        for (slot, frame) in frames.iter_mut().enumerate() {
            frame.tick = tick;
            frame.origin.sequence = tick;
            frame.axes = replica.axes[slot];
            frame.actions.clear();
            if slot != own_slot {
                frame.actions.extend(replica.hands[slot].clone());
            } else if let Some(last) = self.guesses.back() {
                frame.axes = last[slot].axes;
            }
        }
        if let Ok(index) = self.own.binary_search_by_key(&tick, |own| own.tick) {
            let own = &self.own[index];
            frames[own_slot].axes = own.axes;
            frames[own_slot].actions.clone_from(&own.actions);
        }
        // A rule that refuses a guess has done nothing. The next set may give it something it can step.
        let due = tick.is_multiple_of(u64::from(interval));
        let stepped = replica.world.guess_with_digest(&frames, due).is_ok();
        if stepped {
            self.guesses.push_back(frames);
        } else {
            self.spare.push(frames);
        }
        stepped
    }

    pub(super) fn take_stall(&mut self, limit: u64) -> Option<Stall> {
        let ended = self.position < limit as f64;
        self.stalled.take_if(|_| ended)
    }
}
