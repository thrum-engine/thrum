//! The points, times and paths a collider follows during one tick.
//! Querying a path does not require the writer or a live rule invocation.

use crate::{Entity, Num, Vec2};
use smallvec::SmallVec;
use std::{
    collections::BTreeMap,
    fmt::Debug,
    ops::{Add, Sub},
    sync::Arc,
};

pub(crate) trait Position:
    Copy + Debug + PartialEq + Add<Output = Self> + Sub<Output = Self>
{
    fn toward(self, to: Self, fraction: Num) -> Self;
}

impl Position for Vec2 {
    fn toward(self, to: Self, fraction: Num) -> Self {
        self.lerp(to, fraction)
    }
}

#[cfg(not(thrum_flat))]
impl Position for crate::Vec3 {
    fn toward(self, to: Self, fraction: Num) -> Self {
        self.lerp(to, fraction)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Waypoint<P = Vec2> {
    pub(crate) time: Num,
    pub(crate) position: P,
}

pub(crate) type Legs<P = Vec2> = SmallVec<[Waypoint<P>; 8]>;

#[derive(Clone, Debug)]
pub(crate) struct Path<P = Vec2> {
    pub(crate) start: P,
    pub(crate) end: P,
    // An empty list represents one leg for the whole tick. A nonempty
    // list contains the interior waypoints, including the start of a rest.
    pub(crate) bends: Legs<P>,
}

impl<P: Position> Path<P> {
    pub(crate) fn straight(start: P, end: P) -> Self {
        Self {
            start,
            end,
            bends: Legs::new(),
        }
    }

    pub(crate) fn at(&self, time: Num) -> P {
        self.waypoints()
            .zip(self.waypoints().skip(1))
            .find(|(_, next)| time <= next.time)
            .map_or(self.end, |(previous, next)| {
                if time == previous.time {
                    previous.position
                } else if time == next.time {
                    next.position
                } else {
                    previous.position.toward(
                        next.position,
                        (time - previous.time) / (next.time - previous.time),
                    )
                }
            })
    }

    pub(crate) fn waypoints(&self) -> impl Iterator<Item = Waypoint<P>> + '_ {
        std::iter::once(Waypoint {
            time: Num::ZERO,
            position: self.start,
        })
        .chain(self.bends.iter().copied())
        .chain(std::iter::once(Waypoint {
            time: Num::ONE,
            position: self.end,
        }))
    }

    pub(crate) fn add(self, next: Self) -> Self {
        if self.start == self.end && self.bends.is_empty() {
            return next;
        }
        if next.start == next.end && next.bends.is_empty() {
            return self;
        }
        let mut result = Self::straight(self.start, next.end);
        for time in times(&self, &next) {
            result.bends.push(Waypoint {
                time,
                position: self.at(time) + (next.at(time) - next.start),
            });
        }
        result
    }

    pub(crate) fn compact(&mut self) {
        if self
            .bends
            .iter()
            .all(|point| point.position == self.start.toward(self.end, point.time))
        {
            self.bends.clear();
        }
    }
}

pub(crate) fn times<'a, P>(
    first: &'a Path<P>,
    second: &'a Path<P>,
) -> impl Iterator<Item = Num> + 'a {
    let mut first = first.bends.iter().map(|point| point.time).peekable();
    let mut second = second.bends.iter().map(|point| point.time).peekable();
    std::iter::from_fn(move || match (first.peek(), second.peek()) {
        (Some(a), Some(b)) if a == b => {
            second.next();
            first.next()
        }
        (Some(a), Some(b)) if a < b => first.next(),
        (_, Some(_)) => second.next(),
        (Some(_), None) => first.next(),
        (None, None) => None,
    })
}

#[derive(Clone)]
pub(crate) struct Traced<P = Vec2> {
    pub(crate) path: Path<P>,
    pub(crate) pose: P,
    pub(crate) cut: bool,
}

pub(crate) type Paths<P = Vec2> = BTreeMap<Entity, Traced<P>>;

/// The store that keeps the paths of one space for the current tick.
pub(crate) trait Tracked<P> {
    fn start_position(&self, entity: Entity) -> Option<P>;
    fn paths(&mut self) -> &mut Arc<Paths<P>>;
}
