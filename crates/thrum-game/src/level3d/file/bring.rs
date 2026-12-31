//! The rule that holds a world to what its level file says.
//!
//! It runs as the scene is entered, and again in the first tick after the file changed: after a save
//! while the game runs, or when a world was kept by a game with an older file. What the file changed
//! is changed, and nothing else: a door that play took out stays out, and a guard who walked away is
//! where he walked to.

use std::{collections::HashMap, sync::Arc};

use super::super::asset::{Known, Taken};
use super::{Given, Objects, Plan, Spawned, held::Held};
use crate::{
    Collider3d, Component, Entity, Level3d, LevelMut3d, LevelPiece, Light3d, Model, Result,
    Transform3d,
    data::Stored,
    definition::column::Column,
    level3d::{Feel, Piece, Solid, edits::exhausted},
    prefab::{Field, SpawnPatches, SpawnSpec},
    prefab::{Spawn, SpawnValue},
};
use thrum_core::sim::{EntityWriter, RegisteredWorldError};

/// Which object of a level file an entity was spawned for.
#[derive(Component)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::level3d::Standing", "level3d::file::bring")]
pub(crate) struct Standing {
    pub(crate) object: u64,
}

impl Known {
    fn of(plan: &Plan, objects: &Objects) -> Self {
        let parts = objects.parts.iter().map(|part| Taken {
            object: part.from.object,
            spawned: false,
            place: 0,
            rest: part.from.print,
        });
        let spawned = objects.spawned.iter().map(|own| Taken {
            object: own.object,
            spawned: true,
            place: own.place,
            rest: own.rest,
        });
        let mut all: Vec<_> = parts.chain(spawned).collect();
        all.sort_unstable_by_key(|taken| taken.object);
        Self {
            level: plan.level,
            print: objects.print,
            marks: objects.marks.clone(),
            objects: all,
        }
    }

    fn get(&self, object: u64) -> Option<&Taken> {
        let at = self.objects.binary_search_by_key(&object, |own| own.object);
        at.ok().map(|at| &self.objects[at])
    }
}

/// Whether the world has what the file says now.
pub(crate) fn stands(plan: &Plan, level: &Level3d<'_>) -> bool {
    let known = level.recipe.files().find(|known| known.level == plan.level);
    known.is_some_and(|known| known.print == plan.print())
}

/// Changes a file can make to the objects already in the scene.
pub(crate) trait FileEdits {
    fn retire(&mut self, entity: Entity);
    #[cfg_attr(feature = "dev", track_caller)]
    fn move_to(&mut self, entity: Entity, pose: Transform3d);
    #[cfg_attr(feature = "dev", track_caller)]
    fn arrive(&mut self, object: impl Spawn);
}

/// Hold the world to the file.
pub(crate) fn bring_in<'a>(
    plan: &Plan,
    level: &mut LevelMut3d<'_>,
    edits: &mut impl FileEdits,
    standing: impl IntoIterator<Item = (Entity, &'a Standing)>,
) {
    let objects = plan.objects();
    // A restore can supply any last handle. Usually even the header and every
    // part would fit. Near the end count only new identities before editing.
    let prior = level.current();
    let left = u64::MAX - prior.next;
    if left <= objects.parts.len() as u64 {
        let known = prior.files().find(|known| known.level == plan.level);
        let used = objects
            .parts
            .iter()
            .filter(|part| {
                known
                    .and_then(|before| before.get(part.from.object))
                    .is_none_or(|taken| taken.spawned)
            })
            .count() as u64;
        if used + u64::from(known.is_none()) > left {
            level.refuse(exhausted());
            return;
        }
    }
    let recipe = level.recipe();
    let known = recipe
        .pieces
        .iter()
        .position(|piece| matches!(&piece.solid, Solid::File(known) if known.level == plan.level));
    let next = Arc::new(Known::of(plan, &objects));
    let before = if let Some(at) = known {
        let solid = &mut recipe.pieces[at].solid;
        let Solid::File(before) = std::mem::replace(solid, Solid::File(next)) else {
            unreachable!("a level file's own piece");
        };
        before
    } else {
        recipe.next += 1;
        recipe.pieces.push(Piece {
            id: LevelPiece(recipe.next),
            solid: Solid::File(next),
            made: plan.made.into(),
            feel: Feel::default(),
            from: None,
        });
        Arc::new(Known {
            level: plan.level,
            print: 0,
            marks: Vec::new(),
            objects: Vec::new(),
        })
    };
    let was = |object: u64, spawned: bool| {
        let taken = before.get(object);
        taken.filter(|taken| taken.spawned == spawned)
    };
    let parts: HashMap<_, _> = objects
        .parts
        .iter()
        .map(|part| (part.from.object, part))
        .collect();
    recipe.pieces.retain_mut(|piece| {
        let Some(from) = piece.from else {
            return true;
        };
        if before.get(from.object).is_none() {
            // It is another file's.
            return true;
        }
        let Some(part) = parts.get(&from.object) else {
            return false;
        };
        if part.from != from {
            piece.solid.clone_from(&part.solid);
            (piece.feel, piece.from) = (part.feel, Some(part.from));
        }
        true
    });
    for part in &objects.parts {
        if was(part.from.object, false).is_none() {
            recipe.next += 1;
            recipe.pieces.push(Piece {
                id: LevelPiece(recipe.next),
                solid: part.solid.clone(),
                made: plan.made.into(),
                feel: part.feel,
                from: Some(part.from),
            });
        }
    }
    let (pieces, limit) = (recipe.pieces.len(), level.limit);
    if pieces > limit {
        level.full("piece slots");
        return;
    }
    let spawned: HashMap<_, _> = objects
        .spawned
        .iter()
        .map(|own| (own.object, own))
        .collect();
    let mut again = Vec::new();
    for (entity, standing) in standing {
        let Some(taken) = was(standing.object, true) else {
            continue;
        };
        match spawned.get(&standing.object) {
            None => edits.retire(entity),
            Some(own) if own.rest != taken.rest => {
                edits.retire(entity);
                again.push(*own);
            }
            Some(own) if own.place != taken.place => edits.move_to(entity, own.pose),
            Some(_) => {}
        }
    }
    let new = objects.spawned.iter();
    let new = new.filter(|own| was(own.object, true).is_none());
    for own in new.chain(again) {
        edits.arrive(Arrival::of(plan, own));
    }
}

/// An object that comes into the world as its prefab, where the file has it.
struct Arrival {
    spec: SpawnSpec,
    pose: Stored<Transform3d>,
    standing: Stored<Standing>,
    model: Option<Stored<Model>>,
    light: Option<Stored<Light3d>>,
    collider: Option<Stored<Collider3d>>,
    held: Vec<Held>,
    given: Vec<Given>,
}

impl Arrival {
    fn of(plan: &Plan, own: &Spawned) -> Self {
        let says = plan.says();
        let given = own.values.iter().flat_map(|(name, value)| {
            let takers = says
                .properties
                .iter()
                .filter(move |taker| taker.name == *name);
            takers.map(|taker| (taker.tweak)(value))
        });
        Self {
            spec: own.prefab.spec(),
            pose: Stored(own.pose),
            standing: Stored(Standing { object: own.object }),
            model: own.model.clone().map(Stored),
            light: own.light.map(Stored),
            collider: own.collider.map(Stored),
            held: own.held.clone(),
            given: given.collect(),
        }
    }
}

impl Spawn for Arrival {}

impl SpawnValue for Arrival {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn fill(&self, _: &mut EntityWriter<'_>) -> std::result::Result<(), RegisteredWorldError> {
        unreachable!("prefab spawn is resolved before landing")
    }

    fn columns(&self, expect: &mut dyn FnMut(Column)) {
        expect(Column::of::<Transform3d>());
        expect(Column::of::<Standing>());
        expect(Column::of::<Model>());
        expect(Column::of::<Light3d>());
        expect(Column::of::<Collider3d>());
    }

    fn fields(&self, add: &mut dyn FnMut(&dyn Field)) {
        add(&self.pose);
        add(&self.standing);
    }

    fn prefab(&self) -> Option<&SpawnSpec> {
        Some(&self.spec)
    }

    fn patch(&self, builder: &mut dyn SpawnPatches) -> Result {
        // The birth already staged the pose and the file identity through fields().
        // Supply missing values before running the file's property edits.
        if let Some(model) = &self.model {
            builder.set_if_missing(model)?;
        }
        if let Some(light) = &self.light {
            builder.set_if_missing(light)?;
        }
        if let Some(collider) = &self.collider {
            builder.set_if_missing(collider)?;
        }
        self.given
            .iter()
            .try_for_each(|given| builder.tweak(&**given))
    }

    fn children(&self, add: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        self.held.iter().try_for_each(|held| add(held))
    }
}
