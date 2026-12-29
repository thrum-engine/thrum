//! Source attribution follows a world's entities and level pieces across reload.
use crate::ids::location::Made;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::{Arc, Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};

use crate::{Entity, runtime::AuthorityState};

/// How many entities that have gone are still known, for a rewind that brings them back.
const GONE: usize = 4096;

/// The line that spawned each entity.
#[derive(Default)]
pub(crate) struct Makers {
    of: HashMap<Entity, Made>,
    gone: VecDeque<Entity>,
}

impl Makers {
    /// Room for a full world and those that have gone, so that a spawn allocates nothing.
    pub(crate) fn make_room(&mut self, entities: usize) {
        self.of
            .reserve((entities + GONE).saturating_sub(self.of.len()));
    }

    pub(crate) fn spawned(&mut self, entity: Entity, made: Made) {
        if made.line().is_some() {
            self.of.insert(entity, made);
        }
    }

    pub(crate) fn retired(&mut self, entity: Entity) {
        if self.of.contains_key(&entity) {
            self.gone.push_back(entity);
            if self.gone.len() > GONE
                && let Some(oldest) = self.gone.pop_front()
            {
                self.of.remove(&oldest);
            }
        }
    }

    pub(crate) fn of(&self, entity: Entity) -> Made {
        self.of.get(&entity).copied().unwrap_or_default()
    }

    fn all(&self) -> impl Iterator<Item = (Entity, Made)> + '_ {
        self.of.iter().map(|(entity, made)| (*entity, *made))
    }
}

/// What the lines of an image made. An image of the world has none of them, and what goes on from it
/// is another world, or the same one under other code.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Carried(Vec<Of>);

/// Everything that one line made: entities, pieces of a 2D level and pieces of a 3D one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Of {
    file: String,
    line: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    before_reload: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entities: Vec<u128>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pieces: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pieces3d: Vec<u64>,
}

impl Carried {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Say that the code of the game that goes on is not the code of these lines.
    pub(crate) fn before_reload(&mut self) {
        for of in &mut self.0 {
            of.before_reload = true;
        }
    }

    /// Note what made everything that stands in a world.
    pub(crate) fn of(
        state: &AuthorityState,
        makers: &Makers,
        lives: impl Fn(Entity) -> bool,
    ) -> Self {
        let mut lines: BTreeMap<_, Of> = BTreeMap::new();
        let mut note = |made: Made, thing: &dyn Fn(&mut Of)| {
            let Some(key @ (file, line, before_reload)) = made.for_reload() else {
                return;
            };
            let of = lines.entry(key).or_insert_with(|| Of {
                file: file.to_owned(),
                line,
                before_reload,
                ..Of::default()
            });
            thing(of);
        };
        let mut entities: Vec<_> = makers.all().filter(|(entity, _)| lives(*entity)).collect();
        entities.sort_unstable_by_key(|(entity, _)| entity.0);
        for (entity, made) in entities {
            note(made, &|of| of.entities.push(entity.0));
        }
        for (piece, made) in state.environment.level.made_by() {
            note(made, &|of| of.pieces.push(piece));
        }
        for (piece, made) in state.environment.level3d.recipe.made_by() {
            note(made, &|of| of.pieces3d.push(piece));
        }
        Self(lines.into_values().collect())
    }

    /// Give the lines to a world that was read from their image.
    pub(crate) fn give(&self, state: &mut AuthorityState, makers: &mut Makers) {
        if self.is_empty() {
            return;
        }
        let (mut flat, mut deep) = (HashMap::new(), HashMap::new());
        for of in &self.0 {
            let made = Made::from_reload(kept(&of.file), of.line, of.before_reload);
            for &entity in &of.entities {
                makers.of.insert(Entity(entity), made);
            }
            flat.extend(of.pieces.iter().map(|piece| (*piece, made)));
            deep.extend(of.pieces3d.iter().map(|piece| (*piece, made)));
        }
        if !flat.is_empty() {
            Arc::make_mut(&mut state.environment.level).give_makers(&flat);
        }
        if !deep.is_empty() {
            Arc::make_mut(&mut state.environment.level3d.recipe).give_makers(&deep);
        }
    }
}

/// A file's name for as long as the program runs, once for each file.
fn kept(file: &str) -> &'static str {
    static FILES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = files.get(file) {
        return known;
    }
    let file: &'static str = Box::leak(file.to_owned().into_boxed_str());
    files.insert(file);
    file
}

impl crate::runtime::Candidate {
    /// Say what made the things of a world that was read from an image.
    pub(crate) fn give_makers(&self, state: &mut AuthorityState, made: &Carried) {
        let mut pool = self.edit_pool.lock().expect("structural edit pool");
        made.give(state, &mut pool.makers);
    }
}

#[cfg(test)]
mod tests {
    use super::{GONE, Made, Makers};
    use crate::Entity;

    #[track_caller]
    fn made() -> Made {
        Made::here()
    }

    #[test]
    fn a_maker_is_the_callers_line_and_is_forgotten_long_after_its_entity_went() {
        let (first, line) = (made(), line!());
        assert_eq!(first.line(), Some((file!(), line)));
        assert_eq!(first, Made::default(), "it is no part of what it is on");

        let mut makers = Makers::default();
        makers.spawned(Entity(1), first);
        makers.retired(Entity(1));
        assert_eq!(makers.of(Entity(1)).line(), first.line());
        for entity in 2..=GONE as u128 + 1 {
            makers.spawned(Entity(entity), first);
            makers.retired(Entity(entity));
        }
        assert!(makers.of(Entity(1)).line().is_none());
        assert!(makers.of(Entity(2)).line().is_some());
    }
}
