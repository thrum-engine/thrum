//! A walker's order, progress around a route and memory held until arrival.
use super::super::target::Goal3d;
use crate::{Entity, Mark, Num, Seconds, Vec3};

pub(super) mod search;

/// What a walker is told.
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Order", "walkers3d::orders")]
pub(in crate::walkers3d) enum Order {
    /// Go there and stand.
    Go(Goal3d),
    /// Go from one of these marks to the next, and rest at each.
    Round(Mark, Seconds),
    /// Go there, and then look round the corners within so many metres.
    Search(Goal3d, Num),
}

impl Order {
    /// Which memory it is for. There is no number zero.
    pub(super) const fn memory(&self) -> u32 {
        match self {
            Self::Go(Goal3d::Noticed(noticed)) | Self::Search(Goal3d::Noticed(noticed), _) => {
                noticed.memory
            }
            _ => 0,
        }
    }

    /// Whether it leads to somebody who is there, and so ends short of him.
    pub(super) const fn meets(&self) -> bool {
        match self {
            Self::Go(Goal3d::Noticed(noticed)) => noticed.seen,
            Self::Go(Goal3d::Entity(_)) => true,
            _ => false,
        }
    }

    /// Whom it leads to, if to anybody.
    pub(super) const fn whom(&self) -> Option<Entity> {
        match self {
            Self::Go(Goal3d::Noticed(noticed)) => noticed.who,
            Self::Go(Goal3d::Entity(who)) => Some(*who),
            _ => None,
        }
    }

    /// Whether another is this order still, with another goal at most.
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Go(one), Self::Go(two)) => match (one, two) {
                (Goal3d::Place(_), Goal3d::Place(_)) => true,
                (Goal3d::Entity(one), Goal3d::Entity(two)) => one == two,
                (Goal3d::Noticed(one), Goal3d::Noticed(two)) => one.who == two.who,
                _ => false,
            },
            (Self::Round(one, _), Self::Round(two, _)) => one == two,
            (Self::Search(..), Self::Search(..)) => true,
            _ => false,
        }
    }
}

/// Where a round or a search has come to.
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Leg", "walkers3d::orders")]
pub(super) struct Leg {
    /// Where he goes now: to a mark, or to a place in the circle he searches.
    to: Vec3,
    /// The way he faced when he came there.
    faced: Vec3,
    /// The marks of the last round he was sent on, and which of them he goes to.
    round: Option<Mark>,
    mark: u32,
    /// Where the order had him search when he began, and the middle of the circle, which is as near to
    /// that as he came.
    asked: Vec3,
    middle: Vec3,
    /// The last places he looked about from in this search, and how many there were.
    looked: [Vec3; 4],
    count: u32,
}

impl Leg {
    pub(super) const NONE: Self = Self {
        to: Vec3::ZERO,
        faced: Vec3::ZERO,
        round: None,
        mark: 0,
        asked: Vec3::ZERO,
        middle: Vec3::ZERO,
        looked: [Vec3::ZERO; 4],
        count: 0,
    };

    pub(super) const fn asked(&self) -> Vec3 {
        self.asked
    }

    pub(super) const fn restart(&mut self) {
        self.count = 0;
    }

    pub(super) const fn looks_round(&self) -> bool {
        self.count > 0
    }
}

/// What a walker has in mind as he goes: a memory that waits until he has been there.
#[derive(crate::Data, Copy, Eq)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Mind", "walkers3d::orders")]
pub(super) struct Mind {
    /// Which memory his order is for.
    pub(super) memory: u32,
    /// Whether he has stood since it was, where he was sent or as near as he can get.
    reached: bool,
    /// How long he has been on his way for it.
    gone: Seconds,
}

impl Mind {
    pub(super) const NONE: Self = Self {
        memory: 0,
        reached: false,
        gone: Seconds::ZERO,
    };
}
