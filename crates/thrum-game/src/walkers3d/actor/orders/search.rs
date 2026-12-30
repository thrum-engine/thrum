//! Advance a round of marks or a search around corners.
use super::super::{Going, Walker3d};
use super::{Mind, Order};
use crate::walkers3d::{
    ground::{GroundWork, STEP},
    held::HELD,
    notice,
    senses::Senses3d,
    target::Goal3d,
};
use crate::{
    Angle, Entity, Error, Level3d, Mark, Num, Random, Seconds, Vec3, num,
    space3d::{from_point, point},
    vec3,
};

/// How many searchers choose where to look next in one tick. Others stand and look about a tick longer.
pub(in super::super) const CHOOSE: usize = 2;
/// How many places a searcher thinks of before he takes one.
const THINKS: usize = 12;
/// How long a searcher looks about at each place, walking and running.
const PAUSE: [Seconds; 2] = [Seconds::lit(1.8), Seconds::lit(0.9)];
/// How far he turns to either side as he looks about, in turns.
const TURNS: Num = num(0.18);
/// A new noise this near the place he searches is where he is already.
const SAME: Num = num(1.0);

/// Where an order sends somebody now.
#[derive(Clone, Copy)]
pub(in super::super) struct Heads {
    pub(in super::super) to: Vec3,
    /// Which mark that is, or whether it is where a search begins.
    mark: u32,
    begins: bool,
}

/// Somebody who looks for another place to look about from.
pub(in super::super) struct Searcher<'a> {
    pub(in super::super) entity: Entity,
    /// Where he stands, and on which ground.
    pub(in super::super) spot: thrum_nav::Spot,
    pub(in super::super) sort: usize,
    /// How high his eyes are.
    pub(in super::super) eyes: Num,
    pub(in super::super) senses: Option<&'a Senses3d>,
}

/// An order names a mark that is not set.
pub(in super::super) struct NoMark(pub(in super::super) Mark);

impl Walker3d {
    /// Where his order sends him now. `resolve` says where a goal is.
    pub(in super::super) fn heads(
        &self,
        at: Vec3,
        level: &Level3d<'_>,
        resolve: impl FnOnce(Goal3d) -> Vec3,
    ) -> Result<Option<Heads>, NoMark> {
        let Some(order) = self.order else {
            return Ok(None);
        };
        let heads = match order {
            Order::Go(goal) => Heads {
                to: resolve(goal),
                mark: self.leg.mark,
                begins: false,
            },
            Order::Round(marks, rest) => self.next_mark(at, marks, rest, level)?,
            Order::Search(goal, within) => {
                let place = resolve(goal);
                let moved = place.distance(self.leg.asked);
                let news = order.memory() != self.mind.memory && moved > SAME;
                let begins = !self.leg.looks_round() || moved > within || news;
                Heads {
                    to: if begins { place } else { self.leg.to },
                    mark: self.leg.mark,
                    begins,
                }
            }
        };
        Ok(Some(heads))
    }

    /// The mark he goes to, which is the next one once he has rested.
    fn next_mark(
        &self,
        at: Vec3,
        marks: Mark,
        rest: Seconds,
        level: &Level3d<'_>,
    ) -> Result<Heads, NoMark> {
        let places = || level.marks(marks).zip(0_u32..);
        let count = places().count();
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        let rested = self.stood > Seconds::ZERO && self.stood >= rest;
        let next = (self.leg.round == Some(marks)).then(|| {
            let on = u32::from(rested);
            (self.leg.mark % count.max(1) + on) % count.max(1)
        });
        let near = |best: (Vec3, u32), next: (Vec3, u32)| {
            if next.0.distance(at) < best.0.distance(at) {
                next
            } else {
                best
            }
        };
        let found = match next {
            Some(next) => places().find(|&(_, index)| index == next),
            None => places().reduce(near),
        };
        let (to, mark) = found.ok_or(NoMark(marks))?;
        Ok(Heads {
            to,
            mark,
            begins: false,
        })
    }

    /// Go where the order sends him, and remember which way he faces when he stands there.
    pub(in super::super) fn head(&mut self, heads: Heads, facing: Vec3) {
        if !self.goes_on() {
            return;
        }
        if let Some(Order::Round(marks, _)) = self.order {
            self.leg.round = Some(marks);
        }
        if heads.begins {
            self.leg.count = 0;
            self.leg.asked = heads.to;
        }
        let moves = self.goal.distance(heads.to) > STEP;
        if moves || heads.mark != self.leg.mark {
            self.set_off();
        }
        self.leg.mark = heads.mark;
        self.leg.to = heads.to;
        if !self.stands() {
            self.leg.faced = Vec3::ZERO;
        } else if self.leg.faced == Vec3::ZERO {
            self.leg.faced = facing;
        }
    }

    /// Which way he looks while he stands on a round or a search: ahead, to the left, to the right and
    /// ahead again.
    pub(in super::super) fn looks_about(&self) -> Option<Vec3> {
        if !self.goes_on() || !self.stands() || self.leg.faced == Vec3::ZERO {
            return None;
        }
        let pace = if self.runs_there { 2 } else { 1 };
        let time = self.stood.num() * pace;
        let time = time - (time / 6).floor() * 6;
        let turn = if time < 0.2 || time > 3 {
            Num::ZERO
        } else if time < 1.2 {
            TURNS
        } else {
            -TURNS
        };
        let turn = Angle::turns(turn);
        let ahead = self.leg.faced;
        let left = vec3(ahead.z, 0, -ahead.x);
        Some(ahead * turn.cos() + left * turn.sin())
    }

    /// Whether he has looked about long enough where he stands to look round another corner.
    pub(in super::super) fn looks_on(&self) -> bool {
        matches!(self.order, Some(Order::Search(..)))
            && self.going != Going::Falling
            && self.stood >= PAUSE[usize::from(self.runs_there)]
    }

    /// Choose the next place to look about from: one that the last ones do not show, if there is one.
    pub(in super::super) fn look_round(
        &mut self,
        searcher: &Searcher<'_>,
        ground: &GroundWork,
        level: &Level3d<'_>,
        random: &Random,
    ) -> Vec3 {
        let Some(Order::Search(_, within)) = self.order else {
            return self.goal;
        };
        let here = from_point(searcher.spot.at);
        let leg = &mut self.leg;
        if leg.count == 0 {
            leg.middle = here;
        }
        leg.looked[leg.count as usize % 4] = here;
        leg.count = leg.count.saturating_add(1);
        let looked = &leg.looked[..(leg.count as usize).min(4)];
        let mut random = random.for_entity(searcher.entity);
        let mut draw = || random.between(Num::ZERO, Num::ONE).0;
        let land = ground.ground(searcher.sort);
        let around = land.around(searcher.spot, point(leg.middle), within.0);
        let up = vec3(0, searcher.eyes, 0);
        let mut best: Option<(bool, Num, Vec3)> = None;
        for _ in 0..THINKS {
            let Some(place) = land.pick(&around, &mut draw).map(from_point) else {
                break;
            };
            let off = |other: Vec3| place.distance(other);
            let off = looked.iter().map(|&other| off(other)).reduce(Num::min);
            let off = off.unwrap_or(Num::ZERO);
            // Rays are dear, so only a place that is worth going to is looked at.
            let worth = off > within / 4 && off > 1;
            let hidden = worth
                && looked
                    .iter()
                    .all(|&other| !notice::clear(level, searcher.senses, place + up, other + up));
            let better = best.is_none_or(|(shown, least, _)| (hidden, off) > (shown, least));
            if better {
                best = Some((hidden, off, place));
            }
            if hidden {
                break;
            }
        }
        let to = best.map_or(here, |(.., place)| place);
        leg.to = to;
        leg.faced = Vec3::ZERO;
        self.set_off();
        to
    }

    /// What to say when an order names a mark that is not set.
    pub(in super::super) fn no_mark(&self, entity: Entity, NoMark(mark): &NoMark) -> Error {
        Error::refused(
            "T0630",
            format!("walkers3d::step, entity {entity}"),
            format!(
                "{}walk_round names the mark {mark:?}, and the level has none",
                self.notes.line()
            ),
            "Set it with LevelMut3d::set_mark in an on_enter rule, once for each place.",
        )
    }
}

/// The longest that a memory waits for whoever is on his way.
const WAITS: Seconds = Seconds::lit(60.0);

impl Walker3d {
    /// Which memory is not to fade in this tick, as he is on his way to look into it.
    pub(in crate::walkers3d) fn keeps(&mut self, tick: Seconds) -> Option<u32> {
        let memory = self.order.map_or(0, |order| order.memory());
        if memory != self.mind.memory {
            self.mind = Mind {
                memory,
                ..Mind::NONE
            };
        }
        if memory == 0 {
            return None;
        }
        self.mind.reached |= self.stands() || self.searches() || self.slow >= HELD;
        self.mind.gone += tick;
        (!self.mind.reached && self.mind.gone < WAITS).then_some(memory)
    }

    /// The memory that waits for him to get there.
    #[cfg(feature = "dev")]
    pub(in super::super) fn kept(&self) -> Option<u32> {
        let waits = !self.mind.reached && self.mind.gone < WAITS;
        (waits && self.mind.memory != 0).then_some(self.mind.memory)
    }
}
