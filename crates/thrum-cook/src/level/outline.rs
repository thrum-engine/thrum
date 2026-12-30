//! Shared level metadata. Pieces with equal pictures and solids share a single catalog entry.
use std::collections::HashMap;

use glam::{Mat4, Vec3};
use thrum_asset::ContentHash;
use thrum_scenery::{Kind, Level, LevelModel};

use crate::{CookError, solid::Role};

/// How far from a right angle or from its true size an exporter's rounding leaves an axis.
pub(super) const ROUNDING: f32 = 1e-4;
/// One model of a level: a mesh of the file, as it is or as an object that cannot be a copy has it.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// What follows the level's name and `#` in the model's.
    pub(crate) name: String,
    pub(super) mesh: usize,
    /// What a mirrored or slanted object does to the mesh.
    pub(super) baked: Option<Mat4>,
    pub(crate) drawn: bool,
    /// Its geometry and what it wears, for the picture.
    pub(crate) print: ContentHash,
}

/// What a level file holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outline {
    pub(crate) level: Level,
    pub(crate) pieces: Vec<Piece>,
    /// How solid each piece is, in their order.
    pub(super) solids: Vec<Vec<Shape>>,
    /// What is left out or taken another way, one sentence each.
    pub(crate) notes: Vec<String>,
}

/// A shape that a piece is solid by: a mesh of the file, where it lies about the piece.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub(super) mesh: usize,
    pub(super) at: Mat4,
    pub(super) role: Role,
}

impl Piece {
    pub(super) fn as_it_stands(&self) -> Mat4 {
        self.baked.unwrap_or(Mat4::IDENTITY)
    }
}

impl Outline {
    /// Name each model, once for all pieces that look alike and are solid alike. `ends` has the
    /// corners of the box around each.
    pub(super) fn join(
        &mut self,
        ends: &[[Vec3; 2]],
        print_shape: impl Fn(&Shape) -> Result<ContentHash, CookError>,
    ) -> Result<(), CookError> {
        let mut alike = HashMap::new();
        let mut named = std::collections::HashSet::new();
        // The model that each piece becomes a copy of.
        let mut becomes = Vec::with_capacity(self.pieces.len());
        let (mut pieces, mut solids) = (Vec::new(), Vec::new());
        let found = std::mem::take(&mut self.pieces).into_iter();
        let found = found.zip(std::mem::take(&mut self.solids)).zip(ends);
        for ((mut piece, shapes), [low, high]) in found {
            let own = shapes.iter().map(|shape| {
                let itself = shape.mesh == piece.mesh && shape.at == piece.as_it_stands();
                if itself {
                    return Ok((piece.print, [0; 16], shape.role));
                }
                #[expect(clippy::cast_possible_truncation, reason = "places of a level")]
                let near = |value: f32| (value / ROUNDING).round() as i64;
                let at = shape.at.to_cols_array().map(near);
                Ok((print_shape(shape)?, at, shape.role))
            });
            let own = own.collect::<Result<Vec<_>, CookError>>()?;
            let next = u32::try_from(pieces.len()).expect("fewer meshes than numbers");
            let one = *alike.entry((piece.print, own)).or_insert(next);
            becomes.push(one);
            if one != next {
                let first: &mut Piece = &mut pieces[one as usize];
                first.drawn |= piece.drawn;
                self.level.models[one as usize].drawn |= piece.drawn;
                continue;
            }
            let own = std::mem::take(&mut piece.name);
            let more = (2..).map(|copy| format!("{own}~{copy}"));
            let mut names = std::iter::once(own.clone()).chain(more);
            let name = names.find(|name| named.insert(name.clone()));
            piece.name = name.expect("one of endless names is free");
            self.level.models.push(LevelModel {
                name: format!("{}#{}", self.level.name, piece.name),
                low: low.to_array(),
                high: high.to_array(),
                drawn: piece.drawn,
            });
            pieces.push(piece);
            solids.push(shapes);
        }
        (self.pieces, self.solids) = (pieces, solids);
        for thing in &mut self.level.things {
            if let Kind::Model { model, .. } = &mut thing.kind {
                *model = becomes[*model as usize];
            }
        }
        Ok(())
    }
}
