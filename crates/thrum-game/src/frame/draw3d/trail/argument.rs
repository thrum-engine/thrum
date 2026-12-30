//! Requests recorded by a frame function for this screen.
use super::super::{
    argument::{Draw3d, drawings},
    settling::{finite, length},
};
use super::Asked;
use crate::Color;
use crate::{Seconds, Spot3d, frame::look::Looks};
use std::{cell::RefCell, panic::Location};
impl Draw3d<'_> {
    /// Leave a ribbon behind a moving place for as long as this is asked in each picture. It fades
    /// towards its end and glows with its colour, or lies on the ground with [`TrailDraw::flat`].
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Rocket;
    /// fn trails(rockets: Query<Entity, With<Rocket>>, mut draw: Draw3d) {
    ///     for rocket in &rockets {
    ///         draw.trail(Spot3d::on(rocket, [0.0, 0.0, 0.4])).width(0.12).lasting(seconds(0.6));
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn trail(&mut self, at: impl Into<Spot3d>) -> TrailDraw<'_> {
        let mut all = drawings(self.looks);
        all.trails.asked.push(Asked {
            spot: at.into(),
            width: 0.05,
            lasting: 0.3,
            color: Color::WHITE,
            flat: false,
            key: 0,
            caller: Location::caller(),
        });
        TrailDraw {
            index: all.trails.asked.len() - 1,
            looks: self.looks,
        }
    }
}

/// A trail asked for in this picture of a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn skid(mut draw: Draw3d, car: Entity) {
///     for (key, x) in [(0, -0.7), (1, 0.7)] {
///         draw.trail(Spot3d::on(car, [x, 0.0, 1.2])).flat().key(key).width(0.2)
///             .color(Color::rgba(0.02, 0.02, 0.02, 0.8)).lasting(seconds(20));
///     }
/// }
/// ```
pub struct TrailDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the trail is asked for already, and each call only refines it"
)]
impl TrailDraw<'_> {
    fn edit(self, change: impl FnOnce(&mut Asked)) -> Self {
        change(&mut drawings(self.looks).trails.asked[self.index]);
        self
    }

    /// Its width in metres: 0.05 unless set.
    ///
    /// ```
    /// fn wide(trail: thrum::TrailDraw) { trail.width(0.3); }
    /// ```
    pub fn width(self, width: f32) -> Self {
        self.edit(|trail| trail.width = finite([width; 3])[0].max(0.0))
    }

    /// How long each part of it shows after the place has passed, 0.3 seconds unless set.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn long(trail: thrum::TrailDraw) { trail.lasting(seconds(2)); }
    /// ```
    pub fn lasting(self, time: Seconds) -> Self {
        self.edit(|trail| trail.lasting = length(time))
    }

    /// Its colour, white unless set. How opaque the colour is counts too.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn fiery(trail: thrum::TrailDraw) { trail.color(Color::rgb(1.0, 0.5, 0.1)); }
    /// ```
    pub fn color(self, color: Color) -> Self {
        self.edit(|trail| trail.color = color)
    }

    /// Lay it on the ground, lit as the ground is, in place of a glow that faces the camera: a skid
    /// mark, a snail's track. Give it a spot at the foot of a wheel, and it follows the level within
    /// half a metre over or under that.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn slime(trail: thrum::TrailDraw) { trail.flat().lasting(seconds(30)); }
    /// ```
    pub fn flat(self) -> Self {
        self.edit(|trail| trail.flat = true)
    }

    /// Tell apart trails asked from one line of code on one entity, or on plain places.
    ///
    /// ```
    /// fn wheel(trail: thrum::TrailDraw, wheel: u64) { trail.key(wheel); }
    /// ```
    pub fn key(self, key: u64) -> Self {
        self.edit(|trail| trail.key = key)
    }
}
