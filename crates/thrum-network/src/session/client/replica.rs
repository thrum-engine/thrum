//! The admitted input stream and the world it advances.
//!
//! A packet can only make its sets visible after its whole contiguous run is validated.
//! Receipts stay in input order whether a set commits, a baseline replaces it or the link closes.

use std::collections::VecDeque;

use thrum_core::sim::InputFrame;

use crate::{
    input_batch::ActionWire,
    session::{
        prediction::CorrectionCause,
        protocol::{
            DigestPart, Disposition, Input, ResultEvent, Roster, RosterEvents, SLOTS, Settings,
            World,
        },
        wire,
    },
};

pub(super) struct Fault {
    pub(super) tick: u64,
    pub(super) actual: Option<u64>,
    pub(super) parts: Vec<DigestPart>,
}

struct Stored<A> {
    tick: u64,
    set: Box<wire::Set<A>>,
    ready: bool,
}

/// Bounds of one checked packet, before its sets and receipts are published.
pub(super) struct Packet {
    pub(super) next: u64,
    pub(super) obsolete: u64,
    held: u64,
}

pub(super) struct Replica<W: World, Codec> {
    pub(super) world: W,
    pub(super) codec: Codec,
    pub(super) axes: [[f32; 3]; SLOTS],
    /// What each player goes on doing, as far as the sets have said.
    pub(super) hands: [Option<W::Action>; SLOTS],
    sets: Vec<Option<Stored<W::Action>>>,
    // Retain at most the set buffer's high-water mark of boxes across packets.
    spare: Vec<Box<wire::Set<W::Action>>>,
    packet_sets: Vec<Stored<W::Action>>,
    waiting_frames: VecDeque<(u64, u64)>,
    waiting_commands: VecDeque<u64>,
    results: VecDeque<ResultEvent>,
    pub(super) fault: Option<Fault>,
    pub(super) roster: Roster,
    pub(super) own_present: bool,
    parts: Vec<DigestPart>,
}

impl<W: World, Codec: ActionWire<W::Action>> Replica<W, Codec> {
    pub(super) fn new(world: W, codec: Codec) -> Self {
        Self {
            world,
            codec,
            axes: [[0.0; 3]; SLOTS],
            hands: [const { None }; SLOTS],
            sets: Vec::new(),
            spare: Vec::new(),
            packet_sets: Vec::new(),
            waiting_frames: VecDeque::new(),
            waiting_commands: VecDeque::new(),
            results: VecDeque::new(),
            fault: None,
            roster: Roster::default(),
            own_present: false,
            parts: Vec::new(),
        }
    }

    pub(super) fn pending(&self) -> usize {
        self.waiting_frames.len() + self.waiting_commands.len() + self.results.len()
    }

    pub(super) fn pending_commands(&self) -> usize {
        self.waiting_commands.len()
    }

    pub(super) fn sent_command(&mut self, sequence: u64) {
        self.waiting_commands.push_back(sequence);
    }

    pub(super) fn sent_frame(&mut self, target: u64, sequence: u64) {
        self.waiting_frames.push_back((target, sequence));
    }

    pub(super) fn result(&mut self) -> Option<ResultEvent> {
        self.results.pop_front()
    }

    pub(super) fn terminate(&mut self, disposition: Disposition) {
        self.packet_sets.clear();
        self.results.extend(
            self.waiting_frames
                .drain(..)
                .map(|(_, sequence)| ResultEvent {
                    input: Input::Frame(sequence),
                    disposition,
                }),
        );
        self.results
            .extend(self.waiting_commands.drain(..).map(|sequence| ResultEvent {
                input: Input::Command(sequence),
                disposition,
            }));
    }

    pub(super) fn restart(
        &mut self,
        tick: u64,
        commands: u64,
        axes: [[f32; 3]; SLOTS],
    ) -> Option<()> {
        for entry in &mut self.sets {
            if let Some(stored) = entry.take() {
                self.spare.push(stored.set);
            }
        }
        while self
            .waiting_frames
            .front()
            .is_some_and(|(target, _)| *target <= tick)
        {
            let (_, sequence) = self.waiting_frames.pop_front()?;
            self.results.push_back(ResultEvent {
                input: Input::Frame(sequence),
                disposition: Disposition::Uncertain,
            });
        }
        while self
            .waiting_commands
            .front()
            .is_some_and(|sequence| *sequence <= commands)
        {
            let sequence = self.waiting_commands.pop_front()?;
            self.results.push_back(ResultEvent {
                input: Input::Command(sequence),
                disposition: Disposition::Uncertain,
            });
        }
        self.axes = axes;
        self.hands = [const { None }; SLOTS];
        Some(())
    }

    pub(super) fn resize(&mut self, backlog: u16) {
        self.sets.resize_with(usize::from(backlog), || None);
    }

    pub(super) fn stage(
        &mut self,
        mut tick: u64,
        bytes: &[u8],
        held: u64,
        stepped: u64,
        slot: usize,
        settings: Settings,
    ) -> Option<Packet> {
        let cap = u64::from(settings.backlog);
        // Decode a packet before publishing any of its sets. Axes that hold
        // their previous value are filled only when the set becomes contiguous.
        let mut encoded = wire::Read::new(bytes);
        let mut remaining = bytes.len();
        let mut obsolete = 0;
        while remaining != 0 {
            let size = usize::from(encoded.u16()?);
            if !(wire::MIN_SET..=wire::MAX_SET).contains(&size) {
                return None;
            }
            let bytes = encoded.take(size)?;
            remaining -= size + 2;
            if tick <= held {
                obsolete += 1;
            } else if tick <= stepped + cap {
                let index = usize::try_from(tick % cap).expect("bounded backlog");
                if self.sets[index].is_none() {
                    let set = wire::read_set(bytes, tick, [[0.0; 3]; SLOTS], &self.codec)?;
                    if set.digest.is_some()
                        != tick.is_multiple_of(u64::from(settings.digest_interval))
                    {
                        return None;
                    }
                    let set = if let Some(mut saved) = self.spare.pop() {
                        *saved = set;
                        saved
                    } else {
                        Box::new(set)
                    };
                    self.packet_sets.push(Stored {
                        tick,
                        set,
                        ready: false,
                    });
                }
            }
            tick += 1;
        }
        let held = self.checked_held(held, stepped + cap, slot)?;

        Some(Packet {
            next: tick,
            obsolete,
            held,
        })
    }

    pub(super) fn publish(&mut self, packet: &Packet, held: &mut u64, slot: usize) {
        let cap = self.sets.len() as u64;
        for stored in self.packet_sets.drain(..) {
            let index = usize::try_from(stored.tick % cap).expect("bounded backlog");
            self.sets[index] = Some(stored);
        }
        while *held < packet.held {
            let next = *held + 1;
            self.hold(next, slot);
            *held = next;
        }
    }

    // Validate the whole newly contiguous run, including sets already buffered
    // past a gap, before publishing progress or consuming any input receipts.
    fn checked_held(&self, mut held: u64, end: u64, slot: usize) -> Option<u64> {
        let mut incoming = self.packet_sets.iter().peekable();
        let mut commands_used = 0;
        while held < end {
            let tick = held + 1;
            let index = usize::try_from(tick % self.sets.len() as u64).expect("bounded backlog");
            let stored = if incoming.peek().is_some_and(|stored| stored.tick == tick) {
                incoming.next()
            } else {
                self.sets[index].as_ref()
            };
            let Some(stored) = stored.filter(|stored| stored.tick == tick) else {
                break;
            };
            let result = stored.set.results[slot];
            if stored.ready {
                return None;
            }
            let commands = usize::from(result.commands);
            let first = result
                .last_command
                .saturating_sub(u64::from(result.commands).saturating_sub(1));
            for (offset, sequence) in (first..=result.last_command).take(commands).enumerate() {
                if self.waiting_commands.get(commands_used + offset) != Some(&sequence) {
                    return None;
                }
            }
            commands_used += commands;
            held = tick;
        }
        Some(held)
    }

    fn hold(&mut self, tick: u64, slot: usize) {
        let index = usize::try_from(tick % self.sets.len() as u64).expect("bounded backlog");
        let stored = self.sets[index].as_mut().expect("validated contiguous set");
        for (slot, frame) in stored.set.frames.iter_mut().enumerate() {
            if stored.set.changed_axes & (1 << slot) == 0 {
                frame.axes = self.axes[slot];
            }
        }
        // A set says that a frame of this slot was admitted, and the client knows which it wrote for the tick. It
        // can be a frame of the connection before this one.
        let result = &mut stored.set.results[slot];
        if result.frame != 0 {
            let own = self
                .waiting_frames
                .binary_search_by_key(&tick, |(target, _)| *target);
            result.frame = own.map_or(wire::ADMITTED, |index| self.waiting_frames[index].1);
        }
        let result = *result;
        let hands = self.axes.iter_mut().zip(&mut self.hands);
        for ((axes, hand), frame) in hands.zip(&stored.set.frames) {
            // A player whose frame did not come goes on. One who does nothing, or who is away, does not.
            let goes_on = frame.actions.iter().find(|action| W::goes_on(action));
            let moved = axes.map(f32::to_bits) != frame.axes.map(f32::to_bits);
            if goes_on.is_some() || moved {
                hand.clone_from(&goes_on.cloned());
            }
            *axes = frame.axes;
        }
        stored.ready = true;
        self.resolve(tick, result);
    }

    fn resolve(&mut self, tick: u64, result: wire::SlotResult) {
        while self
            .waiting_frames
            .front()
            .is_some_and(|(target, _)| *target <= tick)
        {
            let (target, sequence) = self.waiting_frames.pop_front().expect("checked frame");
            let disposition = if target == tick && sequence == result.frame {
                Disposition::Committed(tick)
            } else {
                Disposition::Refused
            };
            self.results.push_back(ResultEvent {
                input: Input::Frame(sequence),
                disposition,
            });
        }
        for sequence in self.waiting_commands.drain(..usize::from(result.commands)) {
            self.results.push_back(ResultEvent {
                input: Input::Command(sequence),
                disposition: Disposition::Committed(tick),
            });
        }
    }

    pub(super) fn commit(
        &mut self,
        slot: usize,
        committed: &mut impl FnMut(&W, &InputFrame<W::Action>, Option<wire::SlotResult>),
    ) -> bool {
        let tick = self.world.tick() + 1;
        let index = usize::try_from(tick % self.sets.len() as u64).expect("bounded backlog");
        if self.sets[index]
            .as_ref()
            .is_none_or(|stored| stored.tick != tick || !stored.ready)
        {
            return false;
        }
        let set = self.sets[index].take().expect("checked ready set").set;
        let stepped = self.world.step(&set.frames, set.events).is_ok();
        if stepped {
            self.roster.apply(set.events);
            let bit = 1 << slot;
            if (set.events.joined | set.events.back) & bit != 0 {
                self.own_present = true;
            } else if (set.events.away | set.events.left) & bit != 0 {
                self.own_present = false;
            }
        }
        let actual = if stepped && set.digest.is_some() {
            Some(wire::digest_parts(&self.world, &mut self.parts))
        } else {
            None
        };
        let agrees = stepped && actual == set.digest;
        if agrees {
            self.world.accepted_set();
        }
        if stepped {
            // A digest disagreement still leaves a new committed endpoint.
            let verified = agrees.then_some(set.results[slot]);
            committed(&self.world, &set.frames[slot], verified);
        }
        self.spare.push(set);
        if !agrees {
            self.fault = Some(Fault {
                tick,
                actual,
                parts: if actual.is_some() {
                    self.parts.clone()
                } else {
                    Vec::new()
                },
            });
        }
        agrees
    }

    /// Whether the set for this tick says what it was guessed from and asks for nothing more.
    pub(super) fn guessed_right(
        &self,
        guess: &[InputFrame<W::Action>; SLOTS],
        tick: u64,
        own: usize,
    ) -> bool {
        self.set(tick).is_some_and(|set| {
            set.digest
                .is_none_or(|expected| self.world.guessed_digest(tick) == Some(expected))
                && set.events == RosterEvents::default()
                && (0..SLOTS).all(|slot| same(&guess[slot], &set.frames[slot], slot == own))
        })
    }

    /// What the guess for this tick got wrong, or `None` when only its digest is wanted.
    pub(super) fn mistaken(
        &self,
        guess: &[InputFrame<W::Action>; SLOTS],
        tick: u64,
        slot: usize,
    ) -> Option<CorrectionCause> {
        let set = self.set(tick)?;
        let changed = set.events != RosterEvents::default();
        if !same(&guess[slot], &set.frames[slot], true) {
            Some(if set.results[slot].commands != 0 {
                CorrectionCause::Command
            } else {
                CorrectionCause::HeldFrame
            })
        } else if changed
            || (0..SLOTS).any(|other| !same(&guess[other], &set.frames[other], other == slot))
        {
            Some(CorrectionCause::Others)
        } else {
            None
        }
    }

    fn set(&self, tick: u64) -> Option<&wire::Set<W::Action>> {
        let index = usize::try_from(tick % self.sets.len() as u64).expect("bounded backlog");
        self.sets[index]
            .as_ref()
            .filter(|stored| stored.tick == tick && stored.ready)
            .map(|stored| &*stored.set)
    }

    /// Let go of the set for a tick whose guess is kept.
    pub(super) fn accept(&mut self, tick: u64) {
        let index = usize::try_from(tick % self.sets.len() as u64).expect("bounded backlog");
        let stored = self.sets[index].take().expect("checked ready set");
        self.spare.push(stored.set);
    }
}

/// Whether a guess steps the world as what was admitted does. Another player is guessed to go on as they were, which
/// is also what the host makes of a frame that did not come.
fn same<A: PartialEq>(guess: &InputFrame<A>, admitted: &InputFrame<A>, own: bool) -> bool {
    guess.axes.map(f32::to_bits) == admitted.axes.map(f32::to_bits)
        && (guess.actions == admitted.actions || !own && admitted.actions.is_empty())
}
