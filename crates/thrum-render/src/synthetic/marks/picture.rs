//! One picture's published marks. The game and renderer share the publication.

use crate::pick::Thing;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most kinds of mark in a picture. Things with the same colour and number are of one kind.
pub const MOST_KINDS: usize = 8;

/// A colour of the outline in linear light, or none, and a number for the game's picture shader.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// The colour of the line round it.
    pub outline: Option<[f32; 3]>,
    /// What `thrum_tag` answers for it. Zero is what everything else has.
    pub number: u8,
}

/// The marks of one picture. Clones share them: a game writes one, the renderer reads another.
#[derive(Clone, Default)]
pub struct Marks(Arc<Mutex<Kinds>>);

/// The things of each kind of mark.
type Kinds = Vec<(Mark, Vec<Thing>)>;

impl std::fmt::Debug for Marks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Marks").field(&*self.held()).finish()
    }
}

impl PartialEq for Marks {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Marks {
    fn held(&self) -> MutexGuard<'_, Kinds> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Mark these things in the next picture, and nothing else. Whatever is of a kind past the last of
    /// [`MOST_KINDS`] goes unmarked, and the answer is whether everything has its mark.
    pub fn show(&self, marks: impl IntoIterator<Item = (Mark, Thing)>) -> bool {
        let mut held = self.held();
        held.clear();
        let mut all = true;
        for (mark, thing) in marks {
            if let Some((_, things)) = held.iter_mut().find(|(kind, _)| *kind == mark) {
                things.push(thing);
            } else if held.len() < MOST_KINDS {
                held.push((mark, vec![thing]));
            } else {
                all = false;
            }
        }
        all
    }

    /// Recording owns one immutable copy and holds no lock while drawing.
    pub(super) fn snapshot(&self) -> Kinds {
        self.held().clone()
    }

    /// Whether the next picture has any, and whether one of them is an outline.
    pub(super) fn any(&self) -> [bool; 2] {
        let held = self.held();
        let outlined = held.iter().any(|(mark, _)| mark.outline.is_some());
        [!held.is_empty(), outlined]
    }
}
