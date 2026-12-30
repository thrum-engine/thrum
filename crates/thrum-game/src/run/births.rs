//! What a committed tick created. A predicting screen can match these observations on replay.
use crate::{Entity, Player};
use glam::Vec3;
use std::any::TypeId;

/// The rule that made something, and the player it ran for, if it runs once for each.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Maker {
    pub(crate) rule: usize,
    pub(crate) player: Option<Player>,
}

/// What a rule made: a tuple of components of these types, or a prefab.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Bundle(TypeId),
    Prefab(Option<u128>),
}

/// Something that a tick made.
#[derive(Clone, Copy)]
pub(crate) struct Newborn {
    pub(crate) entity: Entity,
    pub(crate) maker: Maker,
    pub(crate) kind: Kind,
}

/// What the tick that is being stepped has made, on a machine that may have to step it again.
#[derive(Default)]
pub(crate) struct Newborns {
    /// The rule that runs.
    pub(crate) maker: Maker,
    all: Vec<Newborn>,
}

impl Newborns {
    pub(crate) fn push(&mut self, entity: Entity, kind: Kind) {
        let maker = self.maker;
        self.all.push(Newborn {
            entity,
            maker,
            kind,
        });
    }

    pub(crate) fn clear(&mut self) {
        self.all.clear();
    }

    /// Each of them with where it stands, as `place` says.
    pub(crate) fn placed(
        &self,
        place: impl Fn(Entity) -> Option<Vec3>,
    ) -> Vec<(Newborn, Option<Vec3>)> {
        let born = self.all.iter();
        born.map(|&born| (born, place(born.entity))).collect()
    }
}
