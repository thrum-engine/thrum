//! Where a sound is, and who hears it.

use crate::{Camera2d, Spot3d, Vec2, Vec3, frame::camera3d::View, frame::spot::Spot as On, vec3};

/// Where the pan softens near the listener, in world units.
const NEAR: f32 = 1.0;

/// How far off the air of a 3D scene has taken half the treble, in metres.
const AIR: f32 = 40.0;

/// A place a sound comes from: a [`Vec2`] in a 2D scene, a [`Vec3`], `[f32; 3]` or [`Spot3d`] in a
/// 3D one. A sound on a [`Spot3d`] starts where the picture has the spot, and stays there.
///
/// ```
/// use thrum::prelude::*;
/// fn bang(audio: &mut Audio, place: impl Into<thrum::SoundSpot>) {
///     audio.play(SoundAsset::new("sounds/bang")).at(place);
/// }
/// fn both(mut audio: Audio) { bang(&mut audio, vec2(3, 0)); bang(&mut audio, vec3(0, 1, -4)); }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundSpot(pub(super) Spot);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Flat(Vec2),
    Deep(Vec3),
    /// A point of an entity's model, known once every frame function has run.
    On(Spot3d),
}

impl From<Vec2> for SoundSpot {
    fn from(place: Vec2) -> Self {
        Self(Spot::Flat(place))
    }
}

impl From<Vec3> for SoundSpot {
    fn from(place: Vec3) -> Self {
        Self(Spot::Deep(place))
    }
}

impl From<[f32; 3]> for SoundSpot {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self(Spot::Deep(vec3(x, y, z)))
    }
}

impl From<Spot3d> for SoundSpot {
    fn from(spot: Spot3d) -> Self {
        match spot.0 {
            On::At(place) => place.into(),
            On::On(..) => Self(Spot::On(spot)),
        }
    }
}

/// The listener: where it is, which way is right, and what distance does to what it hears.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Ear {
    pub(crate) at: [f32; 3],
    pub(crate) right: [f32; 3],
    pub(crate) near: f32,
    /// Where air has taken half the treble, or zero for a scene without depth.
    pub(crate) air: f32,
}

/// A screen can move its listener without changing the scene's distance or air.
#[derive(Clone, Copy)]
pub(super) struct Listener {
    pub(super) at: [f32; 3],
    pub(super) right: [f32; 3],
}

impl Listener {
    pub(super) fn new(at: [f32; 3], right: [f32; 3]) -> Option<Self> {
        let length = right[0].hypot(right[1]).hypot(right[2]);
        if !at.into_iter().all(f32::is_finite) || !length.is_finite() || length < 1.0e-6 {
            return None;
        }
        Some(Self {
            at,
            right: right.map(|part| part / length),
        })
    }
}

impl Ear {
    /// The ear a 2D camera gives: its centre, facing the screen.
    pub(crate) fn flat(camera: Camera2d) -> Self {
        let [x, y] = camera.centre;
        Self {
            at: [x, y, 0.0],
            right: [1.0, 0.0, 0.0],
            near: NEAR,
            air: 0.0,
        }
    }

    /// The ear a 3D camera gives: its eye, turned as it looks.
    pub(crate) fn deep(view: View) -> Self {
        Self {
            at: view.eye,
            right: view.right(),
            near: NEAR,
            air: AIR,
        }
    }

    pub(super) fn distance(self, place: [f32; 3]) -> f64 {
        let square = |axis: usize| (f64::from(place[axis]) - f64::from(self.at[axis])).powi(2);
        (square(0) + square(1) + square(2)).sqrt()
    }

    pub(super) fn is_finite(self) -> bool {
        self.at
            .iter()
            .chain(&self.right)
            .all(|part| part.is_finite())
    }

    #[cfg(feature = "sound")]
    pub(super) fn same_bits(self, other: Self) -> bool {
        let bits = |ear: Self| {
            let [x, y, z] = ear.at;
            let [a, b, c] = ear.right;
            [x, y, z, a, b, c, ear.near, ear.air].map(f32::to_bits)
        };
        bits(self) == bits(other)
    }
}

impl Spot {
    pub(super) fn position(self) -> Option<[f32; 3]> {
        match self {
            Self::Flat(p) => Some([p.x.float(), p.y.float(), 0.0]),
            Self::Deep(p) => Some([p.x.float(), p.y.float(), p.z.float()]),
            Self::On(_) => None,
        }
    }
}

pub(super) fn resolve(
    at: &mut Option<Spot>,
    muffle: &mut Option<f32>,
    find: &dyn Fn(Spot3d) -> Option<([f32; 3], bool)>,
) {
    if let Some(Spot::On(spot)) = *at
        && let Some(([x, y, z], held)) = find(spot)
    {
        *at = Some(Spot::Deep(vec3(x, y, z)));
        if held {
            muffle.get_or_insert(0.0);
        }
    }
}

/// How far a sound played at a place carries when it does not say, in world units.
///
/// ```
/// assert!(thrum::HEARD_WITHIN > 0.0);
/// ```
pub const HEARD_WITHIN: f32 = 32.0;

/// Metres that sound travels in one second.
pub(super) const SPEED: f32 = 343.0;
