//! Inputs and results shared by the rigs, in the coordinates of the picture.

use glam::Quat;

/// Where a picture is seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub(crate) eye: [f32; 3],
    pub(crate) rotation: Quat,
    /// Vertical field of view in degrees.
    pub(crate) fov: f32,
    pub(crate) near: f32,
    /// How far the lens bows straight lines outward, as [`Lens::bend`](crate::Lens) has it.
    pub(crate) bend: f32,
}

/// The followed entity in one picture.
#[derive(Clone, Copy)]
pub(crate) struct Followed {
    pub(crate) pose: crate::Pose3d,
    /// The middle of its collider, from its transform. Nothing solid is there.
    pub(crate) middle: Option<[f32; 3]>,
    /// How far from the point the furthest of several characters is, along each axis.
    pub(crate) reach: [f32; 3],
    /// Land on it with no ease: it was teleported, or it is a new character.
    pub(crate) snap: bool,
    /// Its velocity in the last tick, for a camera that lands behind it on its way.
    pub(crate) velocity: [f32; 3],
    /// How long it has moved since the last picture, in seconds: not at all while the world stands
    /// still, however many pictures show it. `None` when the last picture does not lead up to this.
    pub(crate) moved: Option<f32>,
}

/// An orbiting camera keeps at least this far from the ground and walls, in metres.
pub(super) const CLEARANCE: f32 = 0.2;

/// The time an orbiting camera takes to go most of the way back once nothing is behind it.
pub(super) const BACK_OUT: f32 = 0.3;

/// The window a picture is assumed to fill before any screen has reported one.
pub(super) const DEFAULT_EXTENT: [f32; 2] = [1280.0, 720.0];

pub(super) fn shortest(turn: f32) -> f32 {
    (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}
