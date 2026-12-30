//! The ground lattice indexes live tile stores directly. Shelter faces
//! share the same atlas. Only cells touched by a triangle carry its index,
//! and both sides of that triangle have their own physical store.
use super::atlas::{ADMISSION_ROW, HOLLOW_START};
use glam::DVec3;
use std::sync::Arc;
use thrum_rain_model::{Drain, RainRegion, RainTiles, ShelterGrid};
use thrum_water_model::NO_HOLLOW;

/// One cell of the prepared hollows ground.
#[derive(Clone, Copy, Debug)]
pub struct GroundCell {
    /// Metres of the bed in world coordinates.
    pub bed: f32,
    /// Hollow label or `NO_HOLLOW` if the cell holds no puddle.
    pub hollow: u32,
    /// Lowest bed height in this cell's hollow.
    pub pit: f32,
    /// Class table index.
    pub class: u8,
}

/// Prepared lattice of the ground receiving rain film.
#[derive(Clone, Debug)]
pub struct HollowsGround {
    /// X and Z of the lattice's lower corner.
    pub origin: [f32; 2],
    /// Cell spacing in metres.
    pub spacing: f32,
    /// Width and height in cells.
    pub size: [u32; 2],
    /// Ground cells in row order.
    pub cells: Vec<GroundCell>,
}

#[derive(Clone, Debug)]
pub(super) struct Layout {
    region: RainRegion,
    shelters: Arc<ShelterGrid>,
    hollow_classes: Vec<usize>,
}

impl Layout {
    pub(super) fn dynamic(tiles: &RainTiles) -> usize {
        tiles.stores().len() + tiles.terrain().shelters.sides() / 2
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "world metres and checked exact indices in the wetness texture"
    )]
    pub(super) fn prepare(
        tiles: &RainTiles,
        rows: &mut [[f32; 4]],
        atlas: &mut Vec<[f32; 4]>,
    ) -> Option<Self> {
        let terrain = tiles.terrain();
        let grid = &terrain.shelters;
        let start = HOLLOW_START + tiles.levels().len();
        let faces = start + tiles.stores().len();
        // The two unused channels let the renderer reject neighbours on
        // another surface without looking up each static cell as well.
        for (row, patch) in rows[start..faces].iter_mut().zip(&terrain.ground) {
            row[2] = patch.class as f32;
            row[3] = patch.bed as f32;
        }
        // Negative column count distinguishes first-hit stores from the
        // original vertical, class-wide projection.
        rows[0] = [
            start as f32,
            -1.0,
            tiles.stores().len() as f32,
            faces as f32,
        ];
        let (origin, step, [width, height]) = grid.lattice();
        rows[1] = [
            origin[0] as f32,
            origin[1] as f32,
            step as f32,
            width as f32,
        ];
        let columns = atlas.len();
        atlas.resize(columns + width * height, [0.0; 4]);
        for i in 0..width * height {
            let at = atlas.len();
            let mut count = 0;
            for face in grid.column_faces(i) {
                if count % 4 == 0 {
                    atlas.push([0.0; 4]);
                }
                atlas[at + count / 4][count % 4] = (face + 1) as f32;
                count += 1;
            }
            atlas[columns + i] = [(rows.len() + at) as f32, count as f32, 0.0, 0.0];
        }
        let triangles = atlas.len();
        for face in 0..grid.sides() / 2 {
            let [a, b, c] = grid.triangle(face)?.map(DVec3::from_array);
            let ab = b - a;
            let ac = c - a;
            let n = ab.cross(ac);
            let unit = n.try_normalize()?;
            // Dual vectors turn a plane point into barycentric coordinates.
            let u = ac.cross(n) / n.length_squared();
            let v = n.cross(ab) / n.length_squared();
            for (p, value) in [a, u, v].into_iter().zip(unit.to_array()) {
                atlas.push(p.as_vec3().extend(value as f32).to_array());
            }
        }
        rows[6] = [
            height as f32,
            (rows.len() + columns) as f32,
            (rows.len() + triangles) as f32,
            0.0,
        ];
        let mut hollow_classes = vec![0; tiles.levels().len()];
        for patch in &terrain.ground {
            if let Drain::Hollow(i) = patch.drain {
                hollow_classes[i as usize] = patch.class;
            }
        }
        Some(Self {
            region: terrain.region,
            shelters: Arc::clone(grid),
            hollow_classes,
        })
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "physical store and level projection in metres"
    )]
    pub(super) fn write(
        &self,
        rows: &mut [[f32; 4]],
        hollow_pits: &[f32],
        class_count: usize,
        tiles: &RainTiles,
    ) -> Option<bool> {
        let terrain = tiles.terrain();
        if terrain.region != self.region
            || !Arc::ptr_eq(&terrain.shelters, &self.shelters)
            || tiles.levels().len() != hollow_pits.len()
            || terrain.classes.len() != class_count
        {
            return None;
        }
        let mut active = rows[5][3] > 0.0;
        if let Some((tree, state)) = terrain.tree.as_ref().zip(tiles.hollows()) {
            for (i, &level) in tiles.levels().iter().enumerate() {
                let class = &terrain.classes[self.hollow_classes[i]];
                let fill = state.held_fill(tree, class, i) as f32;
                let margin = state.bands()[i] as f32;
                rows[HOLLOW_START + i] = [level as f32, state.marks()[i] as f32, margin, fill];
                active |= level as f32 > hollow_pits[i] || margin > 0.0 || fill > 0.0;
            }
        }
        let start = HOLLOW_START + hollow_pits.len();
        let mut film = false;
        for (row, store) in rows[start..].iter_mut().zip(tiles.stores()) {
            row[0] = store.surface as f32;
            row[1] = store.fill as f32;
            film |= store.surface > 0.0;
            active |= store.fill > 0.0;
        }
        rows[ADMISSION_ROW][2] = f32::from(film);
        let start = start + tiles.stores().len();
        for i in 0..self.shelters.sides() / 2 {
            let (front, back) = tiles.side(2 * i).zip(tiles.side(2 * i + 1))?;
            rows[start + i] = [
                front.surface as f32,
                front.fill as f32,
                back.surface as f32,
                back.fill as f32,
            ];
            active |= rows[start + i].iter().any(|&v| v > 0.0);
        }
        Some(active || film)
    }
}

impl HollowsGround {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "validated classes and prepared ground dimensions"
    )]
    pub(super) fn from_tiles(tiles: &RainTiles) -> Option<Self> {
        let terrain = tiles.terrain();
        let region = terrain.region;
        let cells = terrain
            .ground
            .iter()
            .map(|patch| {
                let (hollow, pit) = if let Drain::Hollow(i) = patch.drain {
                    (i, terrain.tree.as_ref()?.node(i).lower)
                } else {
                    (NO_HOLLOW, patch.bed)
                };
                Some(GroundCell {
                    bed: patch.bed as f32,
                    hollow,
                    pit: pit as f32,
                    class: patch.class as u8,
                })
            })
            .collect::<Option<_>>()?;
        let ground = HollowsGround {
            origin: region.origin.map(|v| v as f32),
            spacing: region.spacing as f32,
            size: region.size.map(|v| v as u32),
            cells,
        };
        Some(ground)
    }
}
