//! One model's geometry and the mesh pool for each piece. Standing
//! world models, level placements, and wheels share the same decomposition.

use glam::Vec3;
use thrum_render::{abi::LogicalPartId, extract::Basis};

use super::{
    made::{For, Near, Shelf},
    meshes::Mesh,
};
use crate::{Model, Pose3d, definition::model::Solid};

pub(super) const POOLS: u32 = FAR_DOME + 1;
pub(super) const FAR_DOME: u32 = 5;
const _: () = assert!(Mesh::Dome as u32 + 1 == FAR_DOME);
/// A made shape has one row, which names its mesh, in the pool of a dome that it does not have.
const MADE: u32 = FAR_DOME;
/// The most rows one model draws.
pub(super) const PARTS: u32 = 3;

/// Shared row addresses for extraction, outlines, and picking.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub(super) capacity: u32,
    /// Three addressable pieces for the eye currently being submitted.
    /// Equal addresses on different screens have distinct view histories.
    pub(super) override_base: Option<u32>,
}

impl Layout {
    pub(super) fn part(self, pool: u32, slot: u32) -> LogicalPartId {
        LogicalPartId::new(1 + pool * self.capacity + slot)
    }
    pub(super) fn slot(self, pool: u32, slot: u32) -> u32 {
        self.part(pool, slot).slot()
    }

    /// The rows that show the model of the entity in a world slot.
    pub(super) fn rows_of(self, slot: u32) -> impl Iterator<Item = u32> {
        let dressed = self.override_base.into_iter().flat_map(move |base| {
            let first = base + slot * PARTS;
            first..first + PARTS
        });
        (0..POOLS)
            .map(move |pool| self.slot(pool, slot))
            .chain(dressed)
    }
}

/// A row's generation in the renderer: a new one for each entity in the slot, for each cut and for
/// the time it is in the player's hand, so that neither blending nor motion runs across a jump.
pub(super) fn life(generation: u64, cuts: u32, held: bool) -> u64 {
    // An odd multiplier keeps a slot's lives apart for four thousand million cuts.
    let cut = generation ^ u64::from(cuts).wrapping_mul(0x9e37_79b9);
    (cut ^ if held { 0x4a7d_51c3 } else { 0 }).max(1)
}

/// The renderer's generation of an entity's model.
pub(super) fn model_life(cuts: &[u32], handle: thrum_core::Handle, held: bool) -> u64 {
    life(
        handle.generation,
        cuts.get(handle.slot as usize).copied().unwrap_or(0),
        held,
    )
}

/// One drawn piece of a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub(super) pool: u32,
    pub(super) position: [f32; 3],
    pub(super) basis: Basis,
}

impl Part {
    /// The mesh the piece of a model is drawn with, when it is seen from so near.
    pub(super) fn mesh(self, model: &Model, shelf: &Shelf, near: Near, by: For) -> u32 {
        match &model.solid {
            Solid::Made(made) => shelf.mesh(made, near, by),
            _ => self.engines_mesh(),
        }
    }

    /// The mesh of the engine's own that a piece is drawn with, for a model that is not made.
    pub(super) const fn engines_mesh(self) -> u32 {
        mesh_of(self.pool)
    }
}

pub(super) const fn mesh_of(pool: u32) -> u32 {
    if pool == FAR_DOME {
        Mesh::Dome as u32
    } else {
        pool
    }
}

/// The pieces a model draws at a pose, with a scale on each of its own axes. A piece with no
/// volume is left out.
pub(super) fn parts(
    model: &Model,
    pose: Pose3d,
    scale: [f32; 3],
) -> impl Iterator<Item = Part> + use<> {
    let axes = (pose.rotation * model.facing())
        .axes()
        .map(|axis| Vec3::from_array(axis.f32()));
    let size = model.size.f32();
    let upright = model.stance.tip == crate::Angle::ZERO;
    let foot = if model.stance.standing && upright {
        axes[1] * (size[1] / 2.0 * scale[1])
    } else if model.stance.standing {
        let up = Vec3::from_array(pose.rotation.axes()[1].f32());
        up * (model.reaches_down().float() * scale[1])
    } else {
        let off = model.off_centre().f32();
        (0..3)
            .map(|axis| axes[axis] * (off[axis] * scale[axis]))
            .sum()
    };
    let piece = |pool: u32, lift: f32, size: [f32; 3]| {
        let columns: [Vec3; 3] =
            std::array::from_fn(|column| axes[column] * (size[column] * scale[column]));
        let volume = columns[0].dot(columns[1].cross(columns[2]));
        let position = Vec3::from_array(pose.position) + foot + axes[1] * (lift * scale[1]);
        (volume.is_finite() && volume.abs() > 1e-12 && position.is_finite()).then(|| Part {
            pool,
            position: position.to_array(),
            basis: columns.map(|column| column.to_array()),
        })
    };
    let pieces: [Option<Part>; PARTS as usize] = match &model.solid {
        Solid::Capsule => {
            let [across, tall, depth] = size;
            let straight = (tall - across).max(0.0);
            let ball = [across, across, depth];
            // The far dome hangs upside down: turned half round its front-to-back axis.
            let under = piece(FAR_DOME, -straight / 2.0, ball).map(|part| {
                let [x, y, z] = part.basis;
                Part {
                    basis: [x.map(|v| -v), y.map(|v| -v), z],
                    ..part
                }
            });
            [
                piece(Mesh::Dome as u32, straight / 2.0, ball),
                under,
                piece(Mesh::Tube as u32, 0.0, [across, straight, depth]),
            ]
        }
        // The cooked models draw it.
        Solid::Asset(_) => [None, None, None],
        Solid::Made(made) if made.0.is_nothing() => [None, None, None],
        Solid::Made(_) => [piece(MADE, 0.0, size), None, None],
        solid => {
            let mesh = match solid {
                Solid::Cuboid => Mesh::Cuboid,
                Solid::Sphere => Mesh::Ball,
                Solid::Cylinder => Mesh::Tube,
                Solid::Cone | Solid::Capsule | Solid::Asset(_) | Solid::Made(_) => Mesh::Cone,
            };
            [piece(mesh as u32, 0.0, size), None, None]
        }
    };
    pieces.into_iter().flatten()
}
