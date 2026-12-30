//! Requests recorded by a frame function for this screen.
use super::super::settling::Lasting;
use super::super::{
    argument::{Draw3d, drawings},
    settling::{finite, length},
};
use super::{Line3d, Tracer, WARM};
use crate::Color;
use crate::{Seconds, Spot3d, frame::look::Looks};
use std::{cell::RefCell, panic::Location};
impl Draw3d<'_> {
    /// Draw a bright streak that flies once from one place to another, as a tracer round does.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Event)] struct Shot { gun: Entity, to: Vec3 }
    /// fn tracers(shots: Events<Shot>, mut draw: Draw3d) {
    ///     for shot in shots.read() { draw.tracer(Spot3d::on(shot.gun, [0.0, 0.0, -0.4]), shot.to); }
    /// }
    /// ```
    #[track_caller]
    pub fn tracer(&mut self, from: impl Into<Spot3d>, to: impl Into<Spot3d>) -> TracerDraw<'_> {
        let mut all = drawings(self.looks);
        all.lines.tracers.push(Tracer {
            from: from.into(),
            to: to.into(),
            ends: None,
            speed: 300.0,
            length: 6.0,
            width: 0.02,
            color: WARM,
            flight: Lasting::default(),
            caller: Location::caller(),
        });
        TracerDraw {
            index: all.lines.tracers.len() - 1,
            looks: self.looks,
        }
    }

    /// Draw a straight line that glows, for this picture: a laser, a rope.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn sight(mut draw: Draw3d, gun: Entity, hit: Vec3) {
    ///     draw.line(Spot3d::on(gun, [0.0, 0.05, -0.3]), hit).color(Color::RED).width(0.004);
    /// }
    /// ```
    #[track_caller]
    pub fn line(&mut self, from: impl Into<Spot3d>, to: impl Into<Spot3d>) -> LineDraw3d<'_> {
        let mut all = drawings(self.looks);
        all.lines.lines.push(Line3d {
            from: from.into(),
            to: to.into(),
            width: 0.01,
            color: Color::WHITE,
            caller: Location::caller(),
            lasting: Lasting::default(),
        });
        LineDraw3d {
            index: all.lines.lines.len() - 1,
            looks: self.looks,
        }
    }
}

/// A tracer just fired in a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn bolt(mut draw: Draw3d, from: Vec3, to: Vec3) {
///     draw.tracer(from, to).speed(60.0).length(1.5).color(Color::GREEN);
/// }
/// ```
pub struct TracerDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the tracer flies already, and each call only refines it"
)]
impl TracerDraw<'_> {
    fn edit(self, change: impl FnOnce(&mut Tracer)) -> Self {
        change(&mut drawings(self.looks).lines.tracers[self.index]);
        self
    }

    /// How fast it flies, in metres a second: 300 unless set.
    ///
    /// ```
    /// fn slow(tracer: thrum::TracerDraw) { tracer.speed(80.0); }
    /// ```
    pub fn speed(self, speed: f32) -> Self {
        self.edit(|tracer| tracer.speed = finite([speed; 3])[0].max(0.1))
    }

    /// How long the streak is, in metres: 6 unless set.
    ///
    /// ```
    /// fn short(tracer: thrum::TracerDraw) { tracer.length(1.0); }
    /// ```
    pub fn length(self, length: f32) -> Self {
        self.edit(|tracer| tracer.length = finite([length; 3])[0].max(0.0))
    }

    /// Its width in metres: 0.02 unless set.
    ///
    /// ```
    /// fn thick(tracer: thrum::TracerDraw) { tracer.width(0.05); }
    /// ```
    pub fn width(self, width: f32) -> Self {
        self.edit(|tracer| tracer.width = finite([width; 3])[0].max(0.0))
    }

    /// Its colour, a warm white unless set.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn green(tracer: thrum::TracerDraw) { tracer.color(Color::GREEN); }
    /// ```
    pub fn color(self, color: Color) -> Self {
        self.edit(|tracer| tracer.color = color)
    }
}

/// A line drawn in this picture of a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn rope(mut draw: Draw3d, hook: Entity, load: Entity) {
///     draw.line(Spot3d::on(hook, [0.0; 3]), Spot3d::on(load, [0.0, 0.5, 0.0])).width(0.03);
/// }
/// ```
pub struct LineDraw3d<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the line is drawn already, and each call only refines it"
)]
impl LineDraw3d<'_> {
    fn edit(self, change: impl FnOnce(&mut Line3d)) -> Self {
        change(&mut drawings(self.looks).lines.lines[self.index]);
        self
    }

    /// Its width in metres: 0.01 unless set.
    ///
    /// ```
    /// fn thick(line: thrum::LineDraw3d) { line.width(0.05); }
    /// ```
    pub fn width(self, width: f32) -> Self {
        self.edit(|line| line.width = finite([width; 3])[0].max(0.0))
    }

    /// Its colour, white unless set. It glows with it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn laser(line: thrum::LineDraw3d) { line.color(Color::RED); }
    /// ```
    pub fn color(self, color: Color) -> Self {
        self.edit(|line| line.color = color)
    }

    /// Keep it for this long on the screen's clock, between its two spots as they move.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn lightning(line: thrum::LineDraw3d) { line.lasting(seconds(0.1)); }
    /// ```
    pub fn lasting(self, time: Seconds) -> Self {
        self.edit(|line| line.lasting.time = Some(length(time)))
    }
}
