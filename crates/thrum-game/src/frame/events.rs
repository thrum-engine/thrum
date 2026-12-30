//! What the ticks told the screen, and which of it a picture has reached.
//!
//! A tick's events belong to its end: a hammer that lands in a tick is still falling in the pictures on
//! the way there. So a picture reads them once it shows the end of their tick. Only what a rule sends in
//! answer to a press is read at once, because a hand hears a late answer.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[cfg(feature = "sound")]
use crate::definition::view::{Need, NeedKind};
use crate::{
    Event, Result,
    run::events::{Answer, EventBuffers, at_once, at_the_end, moment_of},
};

pub(super) type EventCounts = HashMap<std::any::TypeId, u64>;

/// Which of a tick's events the ring keeps.
#[derive(Clone, Copy)]
pub(crate) enum Keep<'a> {
    /// All but this many at the head of each type's buffer.
    After(&'a dyn Fn(std::any::TypeId) -> usize),
    /// Those that this says yes to, by type and place.
    #[cfg(feature = "multiplayer")]
    News(&'a dyn Fn(std::any::TypeId, usize) -> bool),
}

#[derive(Default)]
pub(crate) struct EventRing {
    /// In the order a screen reads them. A tick always has its end here.
    moments: VecDeque<EventMoment>,
    /// How many of the moments are ends of ticks.
    ticks: usize,
    overwritten_through: Option<u64>,
    overwritten: EventCounts,
    /// Readers of an earlier branch cannot carry their running total across a replacement.
    lineage: Arc<()>,
}

/// What one tick told the screen at one time.
#[derive(Default)]
struct EventMoment {
    moment: u64,
    events: EventBuffers,
    /// Where each entity that went in the tick last stood, for as long as an event can name it.
    departed: Vec<(crate::Entity, crate::Transform3d)>,
}

impl EventRing {
    /// Where an entity that is gone last stood in the world.
    pub(crate) fn departed(&self, entity: crate::Entity) -> Option<crate::Transform3d> {
        let moments = self.moments.iter().rev();
        moments
            .flat_map(|recorded| &recorded.departed)
            .find_map(|&(gone, at)| (gone == entity).then_some(at))
    }

    /// How many events of each type there were to the end of this tick.
    pub(crate) fn counts_through(&self, tick: Option<u64>) -> Arc<EventCounts> {
        let mut counts = self.overwritten.clone();
        for recorded in self
            .moments
            .iter()
            .take_while(|recorded| tick.is_some_and(|tick| recorded.moment <= at_the_end(tick)))
        {
            recorded.count_into(&mut counts);
        }
        Arc::new(counts)
    }

    fn newer(&self, after: Option<u64>) -> impl Iterator<Item = &EventMoment> {
        let start = after.map_or(0, |after| {
            self.moments.partition_point(|entry| entry.moment <= after)
        });
        self.moments.range(start..)
    }

    /// Whether there is an event after one moment and as far as another.
    pub(super) fn tells_between(&self, after: Option<u64>, through: u64) -> bool {
        self.newer(after)
            .take_while(|entry| entry.moment <= through)
            .any(|entry| entry.events.lengths().any(|(_, count)| count != 0))
    }

    /// The events after one moment and as far as another: their type, its name and how many.
    #[cfg(feature = "sound")]
    fn sent(
        &self,
        after: Option<u64>,
        through: u64,
    ) -> impl Iterator<Item = (std::any::TypeId, &'static str, usize)> + '_ {
        self.newer(after)
            .take_while(move |own| own.moment <= through)
            .flat_map(|own| own.events.named())
            .filter(|&(_, _, count)| count != 0)
    }

    /// Keep a tick's events, of which the `answers` are read in the tick's first picture.
    pub(crate) fn push(
        &mut self,
        tick: u64,
        capacity: usize,
        events: &EventBuffers,
        answers: &[Answer],
        departed: &[(crate::Entity, crate::Transform3d)],
        keep: Keep<'_>,
    ) {
        while self
            .moments
            .back()
            .is_some_and(|latest| latest.moment >= at_once(tick))
        {
            Arc::make_mut(&mut self.lineage);
            let again = self.moments.pop_back().expect("the tick's own moment");
            self.ticks -= usize::from(again.is_end());
        }
        let mut reusable = EventMoment::default();
        while self.ticks >= capacity {
            let oldest = self.moments.pop_front().expect("full event ring");
            self.overwritten_through = Some(oldest.moment);
            oldest.count_into(&mut self.overwritten);
            self.ticks -= usize::from(oldest.is_end());
            reusable = oldest;
        }
        let kept = |kind, index| match keep {
            Keep::After(skip) => index >= skip(kind),
            #[cfg(feature = "multiplayer")]
            Keep::News(news) => news(kind, index),
        };
        reusable.moment = at_the_end(tick);
        departed.clone_into(&mut reusable.departed);
        if answers.is_empty() {
            match keep {
                Keep::After(skip) => reusable.events.copy_events(events, skip),
                #[cfg(feature = "multiplayer")]
                Keep::News(_) => reusable.events = events.select(kept),
            }
        } else {
            let answers = |kind, index| moment_of(tick, answers, kind, index) == at_once(tick);
            self.moments.push_back(EventMoment {
                moment: at_once(tick),
                events: events.select(|kind, index| kept(kind, index) && answers(kind, index)),
                // An answer can name what went in the tick too.
                departed: departed.to_vec(),
            });
            reusable.events =
                events.select(|kind, index| kept(kind, index) && !answers(kind, index));
        }
        self.ticks += 1;
        self.moments.push_back(reusable);
    }

    /// Note where what went in a tick last stood. The tick may have been played before.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn note_departed(
        &mut self,
        tick: u64,
        capacity: usize,
        departed: &[(crate::Entity, crate::Transform3d)],
    ) {
        let end = at_the_end(tick);
        let place = self.moments.partition_point(|known| known.moment < end);
        if let Some(known) = self.moments.get_mut(place)
            && known.moment == end
        {
            departed.clone_into(&mut known.departed);
        } else if !departed.is_empty() && place == self.moments.len() {
            let none = EventBuffers::default();
            self.push(tick, capacity, &none, &[], departed, Keep::After(&|_| 0));
        } else if !departed.is_empty() {
            let went = EventMoment {
                moment: end,
                events: EventBuffers::default(),
                departed: departed.to_vec(),
            };
            self.moments.insert(place, went);
            self.ticks += 1;
        }
    }

    /// Return missed events and the count of moments looked up for this kind.
    fn read<E: Event>(
        &self,
        after: Option<u64>,
        through: u64,
        scratch: &mut FrameEvents<E>,
    ) -> (u32, usize) {
        scratch.events.clear();
        // A retry can present a different cursor. Only an unbroken branch
        // has already counted the still-retained prefix of this exact ring.
        let moved = scratch.moment != after;
        let continuous = !moved
            && after.is_some_and(|last| last <= through)
            && scratch
                .lineage
                .as_ref()
                .is_some_and(|id| Arc::ptr_eq(id, &self.lineage));
        if continuous && after == Some(through) {
            return (0, 0);
        }
        let overwritten = || {
            self.overwritten
                .get(&std::any::TypeId::of::<E>())
                .copied()
                .unwrap_or(0)
        };
        let mut previous = if moved { overwritten() } else { scratch.read };
        let mut through_count = if continuous && self.overwritten_through <= after {
            previous
        } else {
            overwritten()
        };
        if !continuous {
            scratch.lineage = Some(Arc::clone(&self.lineage));
        }
        let resume = if continuous { after } else { None };
        let mut visited = 0;
        for EventMoment { moment, events, .. } in self
            .newer(resume)
            .take_while(|recorded| recorded.moment <= through)
        {
            visited += 1;
            let values = events.read::<E>();
            through_count = through_count.saturating_add(values.len() as u64);
            if after.is_none_or(|last| *moment > last) {
                scratch.events.extend_from_slice(values);
            } else if moved {
                previous = through_count;
            }
        }
        scratch.moment = Some(through);
        scratch.read = through_count;
        let missed = through_count
            .saturating_sub(previous)
            .saturating_sub(scratch.events.len() as u64);
        (u32::try_from(missed).unwrap_or(u32::MAX), visited)
    }

    // Returns whether the rewind predates the cumulative counts we can restore.
    pub(crate) fn truncate(&mut self, tick: u64) -> bool {
        Arc::make_mut(&mut self.lineage);
        self.moments
            .retain(|recorded| recorded.moment <= at_the_end(tick));
        self.ticks = self.moments.iter().filter(|kept| kept.is_end()).count();
        if self
            .overwritten_through
            .is_some_and(|last| at_the_end(tick) < last)
        {
            self.overwritten_through = None;
            self.overwritten.clear();
            return true;
        }
        false
    }
}

#[derive(Default)]
#[doc(hidden)]
/// One frame function's place in the event stream.
///
/// ```
/// let _ = thrum::__derive::EventCursor::default();
/// ```
pub struct EventCursor {
    arguments: Vec<Box<dyn std::any::Any + Send>>,
    /// The last moment it read.
    last: Option<u64>,
    branch: u64,
    baseline: Option<Arc<EventCounts>>,
}

impl EventCursor {
    /// A menu can dispatch different pages through the same event cursor.
    /// Each distinct layout keeps its own scratch on this viewer.
    pub(super) fn with_arguments<S: Default + Send + 'static>(
        &mut self,
        run: impl FnOnce(&mut S, &Self) -> Result,
    ) -> Result {
        let mut arguments = std::mem::take(&mut self.arguments);
        let index = arguments
            .iter()
            .position(|state| state.is::<S>())
            .unwrap_or_else(|| {
                arguments.push(Box::<S>::default());
                arguments.len() - 1
            });
        let result = run(
            arguments[index].downcast_mut().expect("frame arguments"),
            self,
        );
        self.arguments = arguments;
        result
    }

    /// How far a picture reads that has reached this moment. A clock that goes on after a pause can
    /// show a tick from its middle again, and nothing is read twice for that.
    pub(super) fn reaches(&self, reached: u64) -> u64 {
        self.last.map_or(reached, |last| last.max(reached))
    }
}

impl EventCursor {
    pub(super) fn last(&self) -> Option<u64> {
        self.last
    }

    pub(super) fn accepted(&mut self, reached: u64) {
        self.last = Some(self.reaches(reached));
        self.baseline = None;
    }

    pub(super) fn read<E: Event>(
        &self,
        ring: &EventRing,
        reached: u64,
        scratch: &mut FrameEvents<E>,
    ) -> u32 {
        if scratch.branch != self.branch {
            scratch.lineage = None;
            scratch.moment = self.last;
            scratch.read = self
                .baseline
                .as_ref()
                .and_then(|counts| counts.get(&std::any::TypeId::of::<E>()))
                .copied()
                .unwrap_or(0);
            scratch.branch = self.branch;
        }

        ring.read(self.last, self.reaches(reached), scratch).0
    }

    pub(super) fn set_event_cursor(&mut self, last: Option<u64>, baseline: &Arc<EventCounts>) {
        self.last = last;
        self.branch = self.branch.wrapping_add(1);
        self.baseline = Some(Arc::clone(baseline));
    }
}

#[doc(hidden)]
/// Reusable event scratch for a frame function.
///
/// ```
/// use thrum::{Event, Events, __derive::FrameArgument};
/// #[derive(Event)] struct Point;
/// let _: <Events<'static, Point> as FrameArgument>::Scratch = Default::default();
/// ```
pub struct FrameEvents<E> {
    pub(super) events: Vec<E>,
    #[cfg(feature = "multiplayer")]
    pub(super) predicted_through: u64,
    /// Those the match has borne out, on a screen that hears of some before.
    #[cfg(feature = "multiplayer")]
    pub(super) certain: Vec<E>,
    #[cfg(feature = "multiplayer")]
    pub(super) certain_through: u64,
    /// The last moment it read, and the events of its type to there.
    moment: Option<u64>,
    read: u64,
    lineage: Option<Arc<()>>,
    branch: u64,
}

impl<E> Default for FrameEvents<E> {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            #[cfg(feature = "multiplayer")]
            predicted_through: 0,
            #[cfg(feature = "multiplayer")]
            certain: Vec::new(),
            #[cfg(feature = "multiplayer")]
            certain_through: 0,
            moment: None,
            read: 0,
            lineage: None,
            branch: 0,
        }
    }
}

/// Which of a game's events a frame function played a sound for, while somebody listens to it.
#[cfg(feature = "sound")]
#[derive(Default)]
pub(crate) struct Sounded {
    /// The last moment that is counted.
    through: Option<u64>,
    of: HashMap<std::any::TypeId, Sent>,
}

#[cfg(feature = "sound")]
struct Sent {
    name: &'static str,
    times: u32,
    /// A frame function that read some played a sound.
    played: bool,
}

#[cfg(feature = "sound")]
impl Sounded {
    /// Count what the game sent up to the moment of a picture.
    pub(super) fn count(&mut self, events: &EventRing, reached: u64) {
        for (kind, name, count) in events.sent(self.through, reached) {
            // What the engine sends of its own accord is no cue that a game forgot.
            if crate::names::engine(name) {
                continue;
            }
            let sent = self.of.entry(kind).or_insert(Sent {
                name,
                times: 0,
                played: false,
            });
            let count = u32::try_from(count).unwrap_or(u32::MAX);
            sent.times = sent.times.saturating_add(count);
        }
        self.through = self.through.max(Some(reached));
    }

    /// A frame function played a sound in a picture in which it read these.
    pub(super) fn played(
        &mut self,
        needs: &[Need],
        cursor: &EventCursor,
        events: &EventRing,
        through: u64,
    ) {
        for (kind, ..) in events.sent(cursor.last, through) {
            let reads = |need: &Need| need.kind == NeedKind::Event && need.id == kind;
            if let Some(sent) = self.of.get_mut(&kind)
                && needs.iter().any(reads)
            {
                sent.played = true;
            }
        }
    }

    /// The events that nothing was played for, and how often each was sent.
    pub(crate) fn unsounded(&self) -> Vec<(String, u32)> {
        let silent = self.of.values().filter(|sent| !sent.played);
        let mut told: Vec<_> = silent
            .map(|sent| {
                let bare = sent.name.split('<').next().unwrap_or(sent.name);
                let bare = bare.rsplit("::").next().unwrap_or(bare);
                (bare.to_owned(), sent.times)
            })
            .collect();
        told.sort_unstable();
        told
    }
}

impl EventMoment {
    const fn is_end(&self) -> bool {
        self.moment % 2 == 1
    }

    fn count_into(&self, counts: &mut EventCounts) {
        for (kind, count) in self.events.lengths().filter(|(_, count)| *count != 0) {
            let total = counts.entry(kind).or_default();
            *total = total.saturating_add(count as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EventBuffers, EventRing, FrameEvents, Keep, at_once, at_the_end};

    #[derive(crate::Event)]
    struct Bell {
        note: u32,
    }

    fn ring_at(ring: &mut EventRing, tick: u64, capacity: usize) {
        let mut events = EventBuffers::default();
        events.extend([Bell { note: 0 }, Bell { note: 1 }].into_iter());
        let answers = [(std::any::TypeId::of::<Bell>(), 0..1)];
        ring.push(tick, capacity, &events, &answers, &[], Keep::After(&|_| 0));
    }

    #[test]
    fn one_more_tick_reads_only_its_answer_and_end() {
        let mut ring = EventRing::default();
        for tick in 1..=60 {
            ring_at(&mut ring, tick, 60);
        }
        let mut scratch = FrameEvents::<Bell>::default();
        assert_eq!(ring.read(None, at_the_end(59), &mut scratch).0, 0);
        assert_eq!(scratch.events.len(), 118);
        assert_eq!(
            ring.read(Some(at_the_end(59)), at_the_end(60), &mut scratch),
            (0, 2)
        );
        assert_eq!(
            scratch.events.iter().map(|b| b.note).collect::<Vec<_>>(),
            [0, 1]
        );

        for tick in 61..=65 {
            ring_at(&mut ring, tick, 2);
        }
        assert_eq!(
            ring.read(Some(at_the_end(60)), at_the_end(65), &mut scratch)
                .0,
            6
        );
        assert_eq!(
            scratch.events.iter().map(|b| b.note).collect::<Vec<_>>(),
            [0, 1, 0, 1]
        );
        assert_eq!(
            ring.read(Some(at_the_end(65)), at_the_end(65), &mut scratch),
            (0, 0)
        );
        assert_eq!(scratch.events.as_slice(), []);
    }

    #[test]
    fn a_retried_picture_and_replaced_history_count_only_their_own_branch() {
        let mut ring = EventRing::default();
        let mut scratch = FrameEvents::<Bell>::default();
        for tick in 1..=3 {
            ring_at(&mut ring, tick, 3);
        }
        assert_eq!(ring.read(None, at_the_end(1), &mut scratch).0, 0);
        for _ in 0..2 {
            assert_eq!(
                ring.read(Some(at_the_end(1)), at_once(3), &mut scratch).0,
                0
            );
            assert_eq!(
                scratch.events.iter().map(|b| b.note).collect::<Vec<_>>(),
                [0, 1, 0]
            );
        }
        assert!(!ring.truncate(1));
        ring.push(
            2,
            3,
            &EventBuffers::default(),
            &[],
            &[],
            Keep::After(&|_| 0),
        );
        ring_at(&mut ring, 3, 3);
        assert_eq!(
            ring.read(Some(at_once(3)), at_the_end(3), &mut scratch).0,
            0
        );
        assert_eq!(scratch.events[0].note, 1);
        assert_eq!(scratch.read, 4);
        for tick in 4..=6 {
            ring_at(&mut ring, tick, 1);
        }
        assert_eq!(
            ring.read(Some(at_the_end(3)), at_the_end(6), &mut scratch)
                .0,
            4
        );
    }

    #[test]
    fn retained_kinds_copy_their_suffix_and_forget_absent_values() {
        #[derive(crate::Event)]
        struct Chime;

        let mut source = EventBuffers::default();
        let mut target = EventBuffers::default();
        source.extend([Bell { note: 1 }, Bell { note: 2 }].into_iter());
        source.extend([Chime].into_iter());
        target.copy_events(&source, |_| 0);
        let visits = std::cell::Cell::new(0);
        target.copy_events(&source, |kind| {
            visits.set(visits.get() + 1);
            usize::from(kind == std::any::TypeId::of::<Bell>())
        });
        assert_eq!(visits.get(), 2);
        assert_eq!(target.read::<Bell>().len(), 1);
        assert_eq!(target.read::<Bell>()[0].note, 2);
        assert_eq!(target.read::<Chime>().len(), 1);
        let mut other = EventBuffers::default();
        other.extend([Chime, Chime].into_iter());
        target.copy_events(&other, |_| 0);
        assert_eq!(target.read::<Bell>(), []);
        assert_eq!(target.read::<Chime>().len(), 2);
        other.extend([Bell { note: 7 }].into_iter());
        target.copy_events(&other, |_| 0);
        assert_eq!(target.read::<Bell>()[0].note, 7);
    }
}
