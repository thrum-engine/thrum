//! Flat pictures on whatever is there: holes, scorches, blood.
pub(crate) mod argument;
use super::settling::{Caller, Lasting, Notices, Settling};
use crate::frame::standing::Showing;
use glam::{Quat, Vec3 as Point};
use std::collections::VecDeque;

use crate::{Entity, Spot3d, SpriteAsset, ids::location::Made};

/// The most decals that a screen keeps. The oldest gives way.
pub(crate) const MOST: usize = 256;

struct Decal {
    sprite: SpriteAsset,
    spot: Spot3d,
    normal: [f32; 3],
    size: f32,
    turn: f32,
    /// The way of its top, where a game says so.
    top: Option<Point>,
    lasting: Lasting,
    on: Option<Entity>,
    /// Where it is, once a picture has found that: in the frame of what it is on, or in the world.
    lies: Option<Lies>,
    caller: Caller,
}

#[derive(Clone, Copy)]
struct Lies {
    at: Point,
    normal: Point,
    right: Point,
}

#[derive(Default)]
pub(super) struct Decals(VecDeque<Decal>);

#[cfg(feature = "multiplayer")]
impl Decals {
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        self.0.retain_mut(|decal| {
            let on = decal.on.map(|on| renumbered.of(on));
            decal.on = on.flatten();
            decal.spot.renumber(renumbered) && on != Some(None)
        });
    }
}

/// A decal of this picture, as its host draws it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    pub(crate) drawn: DrawnDecal,
    /// The way of its picture's right side, square to the normal.
    pub(crate) right: [f32; 3],
    #[cfg_attr(
        not(all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only a tool beside a drawn game asks")
    )]
    pub(crate) made: Made,
}

/// A decal of the last 3D picture, returned by [`crate::TestScreen::decals`].
///
/// ```
/// fn place(decal: &thrum::DrawnDecal) -> [f32; 3] { decal.at }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DrawnDecal {
    /// The frame it shows.
    ///
    /// ```
    /// fn sprite(decal: &thrum::DrawnDecal) -> thrum::SpriteAsset { decal.sprite }
    /// ```
    pub sprite: SpriteAsset,
    /// Its middle in the world, as this picture shows what it is on.
    ///
    /// ```
    /// fn low(decal: &thrum::DrawnDecal) -> bool { decal.at[1] < 0.5 }
    /// ```
    pub at: [f32; 3],
    /// The way out of the surface.
    ///
    /// ```
    /// fn on_the_floor(decal: &thrum::DrawnDecal) -> bool { decal.normal[1] > 0.9 }
    /// ```
    pub normal: [f32; 3],
    /// Its width in metres.
    ///
    /// ```
    /// fn size(decal: &thrum::DrawnDecal) -> f32 { decal.size }
    /// ```
    pub size: f32,
    /// How much of it is left, from 1 to 0 in its last second.
    ///
    /// ```
    /// fn fading(decal: &thrum::DrawnDecal) -> bool { decal.alpha < 1.0 }
    /// ```
    pub alpha: f32,
    /// What it is on, if that is an entity.
    ///
    /// ```
    /// fn on(decal: &thrum::DrawnDecal) -> Option<thrum::Entity> { decal.on }
    /// ```
    pub on: Option<Entity>,
}

impl Decal {
    /// Where it lies, from the place and the normal it was given in the world.
    fn lie(&self, at: [f32; 3], frame: Option<Frame3d>) -> Lies {
        let normal = unit(self.normal);
        // The picture's top is up on a wall, and away from +z on the ground.
        let up = if normal.y.abs() > 0.99 {
            Point::NEG_Z
        } else {
            Point::Y
        };
        let along = self.top.map(|top| top - normal * top.dot(normal));
        let up = along.filter(|top| top.length() > 1e-3).unwrap_or(up);
        let right = up.cross(normal).normalize_or(Point::X);
        let right = Quat::from_axis_angle(normal, self.turn) * right;
        frame.map_or(
            Lies {
                at: Point::from_array(at),
                normal,
                right,
            },
            |frame| Lies {
                at: frame.point_in(at),
                normal: frame.turn.conjugate() * normal,
                right: frame.turn.conjugate() * right,
            },
        )
    }

    fn shown(&mut self, picture: &Settling<'_>) -> Result<Option<Shown>, Lost> {
        if !self.lasting.shows(picture.now) {
            return Err(Lost::Ended);
        }
        let standing = picture.showing.standing;
        if self.on.is_some_and(|on| standing.handle(on).is_none()) {
            return Err(Lost::Ended);
        }
        // The hit was found in the world as the last tick left it, and the picture can be before
        // that, so it is the tick's place that the hole is put on.
        let lies = if let Some(lies) = self.lies {
            lies
        } else {
            let place = picture.place(self.spot).ok_or(Lost::Nowhere)?;
            let frame = self
                .on
                .and_then(|on| Frame3d::of(picture.showing, on, false));
            if frame.is_none() {
                self.on = None;
            }
            *self.lies.insert(self.lie(place.at, frame))
        };
        let mut shown = Shown {
            drawn: DrawnDecal {
                sprite: self.sprite,
                at: lies.at.to_array(),
                normal: lies.normal.to_array(),
                size: self.size,
                alpha: self.left(picture.now),
                on: self.on,
            },
            right: lies.right.to_array(),
            made: self.caller.into(),
        };
        if let Some(on) = self.on {
            // Hidden, it hides its decals too.
            let Some(frame) = Frame3d::of(picture.showing, on, true) else {
                return Ok(None);
            };
            shown.drawn.at = frame.point_out(lies.at).to_array();
            shown.drawn.normal = (frame.turn * lies.normal).to_array();
            shown.right = (frame.turn * lies.right).to_array();
        }
        Ok(Some(shown))
    }

    /// How much of it is left: it goes in its last second, or over all of a shorter time.
    fn left(&self, now: f64) -> f32 {
        let time = self.lasting.time.unwrap_or_default();
        let left = (time - self.lasting.age(now)) / time.clamp(1e-3, 1.0);
        #[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
        let left = left.clamp(0.0, 1.0) as f32;
        left
    }
}

enum Lost {
    /// It has shown for as long as it lasts, or what it was on is gone.
    Ended,
    Nowhere,
}

impl Decals {
    pub(super) fn settle(
        &mut self,
        picture: &Settling<'_>,
        shown_decals: &mut Vec<Shown>,
        notes: &mut Notices,
    ) {
        shown_decals.clear();

        let spare = self.0.len().saturating_sub(MOST);
        self.0.drain(..spare);
        self.0.retain_mut(|decal| match decal.shown(picture) {
            Ok(shown) => {
                shown_decals.extend(shown);
                true
            }
            Err(Lost::Ended) => false,
            Err(Lost::Nowhere) => {
                notes.lost("decal", decal.spot, decal.caller);
                false
            }
        });
    }
}

/// The way of length one, or up for what has none.
fn unit(way: [f32; 3]) -> Point {
    Point::from_array(way).try_normalize().unwrap_or(Point::Y)
}

/// Where an entity's own frame has a point and a way of the world.
#[derive(Clone, Copy)]
struct Frame3d {
    at: Point,
    turn: Quat,
    scale: Point,
}

impl Frame3d {
    fn of(showing: Showing<'_>, entity: Entity, shown: bool) -> Option<Self> {
        let standing = showing.standing;
        let handle = standing.handle(entity)?;
        if shown {
            let stood = showing.shown::<crate::Transform3d>(handle, entity)?;
            if stood.hidden || stood.held.is_some() {
                return None;
            }
            return Some(Self::new(
                stood.pose.position,
                stood.pose.rotation,
                stood.scale,
            ));
        }
        let now = standing.stands::<crate::Transform3d>(entity)?;
        Some(Self::new(
            now.position.f32(),
            now.rotation,
            [now.scale.float(); 3],
        ))
    }

    fn new(at: [f32; 3], turn: crate::Rot3, scale: [f32; 3]) -> Self {
        let (vector, real) = turn.to_quaternion();
        let [x, y, z] = vector.f32();
        Self {
            at: Point::from_array(at),
            turn: Quat::from_xyzw(x, y, z, real.float()),
            scale: Point::from_array(scale),
        }
    }

    fn point_in(self, at: [f32; 3]) -> Point {
        let safe = self
            .scale
            .map(|part| if part.abs() < 1e-6 { 1.0 } else { part });
        self.turn.conjugate() * (Point::from_array(at) - self.at) / safe
    }

    fn point_out(self, at: Point) -> Point {
        self.at + self.turn * (at * self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::Location;

    #[test]
    fn a_top_lies_along_the_surface_the_way_it_is_told() {
        let decal = |normal: [f32; 3], top: Option<[f32; 3]>| Decal {
            sprite: SpriteAsset::new("marks/shoe"),
            spot: [0.0; 3].into(),
            normal,
            size: 0.2,
            turn: 0.0,
            top: top.map(Point::from_array),
            lasting: Lasting {
                time: None,
                since: None,
            },
            on: None,
            lies: None,
            caller: Location::caller(),
        };
        let right = |decal: &Decal| decal.lie([0.0; 3], None).right;
        let near = |a: Point, b: Point| assert!(a.distance(b) < 1e-5, "{a} and {b}");
        let flat = [0.0, 1.0, 0.0];
        near(right(&decal(flat, None)), Point::X);
        near(right(&decal(flat, Some([0.0, 0.0, -1.0]))), Point::X);
        near(right(&decal(flat, Some([1.0, 0.0, 0.0]))), Point::Z);
        // Up a slope that rises to the north, and where the way goes into the surface.
        let slope = [0.0, 0.8, 0.6];
        near(right(&decal(slope, Some([0.0, 0.0, -1.0]))), Point::X);
        near(right(&decal(flat, Some([0.0, 1.0, 0.0]))), Point::X);
    }
}
