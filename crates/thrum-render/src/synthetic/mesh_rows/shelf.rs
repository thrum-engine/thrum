//! Meshes that come and go with what a scene shows.
//!
//! The room for them is one part of the arena, of a size set before the scene is prepared. Whoever shelves a mesh
//! learns at once whether it fits, and every arena prepared for the same reader can hold what the last one did.

use super::{geometry::MeshRowGeometry, space::Space};
use crate::error::ArenaError as MeshRowError;

/// The places and the room of a reader's shelf, and what stands there.
#[derive(Debug)]
pub(super) struct Shelf {
    places: Vec<Option<Shelved>>,
    /// Vertices and indices, from the shelf's own first of each.
    taken: [Space; 2],
    room: [u32; 2],
    /// Counts the meshes ever put here.
    put: u64,
}

#[derive(Debug)]
pub(super) struct Shelved {
    /// Which one of all the meshes ever put here it is, from one.
    pub(super) number: u64,
    pub(super) geometry: MeshRowGeometry,
    pub(super) at: [u32; 2],
}

impl Shelf {
    pub(super) fn places(&self) -> usize {
        self.places.len()
    }

    pub(super) fn room(&self) -> [u32; 2] {
        self.room
    }

    pub(super) fn new(places: usize, room: [u32; 2]) -> Self {
        Self {
            places: std::iter::repeat_with(|| None).take(places).collect(),
            taken: Default::default(),
            room,
            put: 0,
        }
    }

    pub(super) fn insert(
        &mut self,
        first: usize,
        geometry: &MeshRowGeometry,
        counts: [u32; 2],
    ) -> Result<u32, MeshRowError> {
        let place = self.places.iter().position(Option::is_none);
        let place = place.ok_or(MeshRowError::Capacity)?;
        let index = u32::try_from(first + place).map_err(|_| MeshRowError::Capacity)?;
        let vertex = self.taken[0].take(counts[0], self.room[0])?;
        let index_at = match self.taken[1].take(counts[1], self.room[1]) {
            Ok(at) => at,
            Err(error) => {
                self.taken[0].release(vertex, counts[0]);
                return Err(error);
            }
        };
        self.put += 1;
        self.places[place] = Some(Shelved {
            number: self.put,
            geometry: geometry.clone(),
            at: [vertex, index_at],
        });
        Ok(index)
    }

    pub(super) fn issued(&self) -> u64 {
        self.put
    }

    pub(super) fn changed(&self, shown: &[u64]) -> impl Iterator<Item = (usize, &Shelved)> {
        self.places
            .iter()
            .zip(shown)
            .enumerate()
            .filter_map(|(place, (stands, shown))| {
                let item = stands.as_ref().filter(|item| item.number != *shown)?;
                Some((place, item))
            })
    }

    pub(super) fn remove(&mut self, place: usize) {
        if let Some(gone) = self.places.get_mut(place).and_then(Option::take)
            && let Ok(counts) = gone.geometry.counts()
        {
            for ((taken, at), count) in self.taken.iter_mut().zip(gone.at).zip(counts) {
                taken.release(at, count);
            }
        }
    }
}
