//! Lend only this viewer's drawing cursor to an authored frame callback.
use super::{DrawnLight, LightDressing};
use crate::frame::{EventCursor, FrameArgument, FrameContext, look::Looks};
use crate::{Entity, Light2d, Seconds, Shown, Vec2, ids::location::Made};
use std::cell::RefCell;
impl Shown<'_, Light2d> {
    /// Dress one entity's light on this screen, for this picture.
    ///
    /// ```
    /// fn flicker(mut shown: thrum::Shown<thrum::Light2d>, ember: thrum::Entity) {
    ///     shown.of(ember).strength(0.8);
    /// }
    /// ```
    pub fn of(&mut self, entity: Entity) -> ShownLight<'_> {
        ShownLight {
            looks: self.looks,
            entity,
        }
    }
}

impl FrameArgument for Shown<'_, Light2d> {
    type Scratch = ();
    type Item<'a> = Shown<'a, Light2d>;

    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<Shown<'static, Light2d>>(
            crate::frame::NeedKind::Flat,
        ));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Shown::new(context))
    }
}

/// A light dressed on the current screen, for this picture. The next picture shows the light's
/// own values again unless a frame function dresses it again.
///
/// ```
/// fn flicker(mut shown: thrum::Shown<thrum::Light2d>, ember: thrum::Entity, frame: thrum::Frame) {
///     let wobble = 0.85 + 0.15 * (frame.seconds() * 23.0).sin();
///     shown.of(ember).strength(wobble).radius(3.0 * wobble);
/// }
/// ```
pub struct ShownLight<'a> {
    looks: &'a RefCell<Looks>,
    entity: Entity,
}

impl ShownLight<'_> {
    fn set(self, change: impl FnOnce(&mut LightDressing)) -> Self {
        change(
            self.looks
                .borrow_mut()
                .lights
                .dressing
                .entry(self.entity)
                .or_default(),
        );
        self
    }

    /// Multiply the light's colour by this strength in this picture, in place of its own.
    ///
    /// ```
    /// fn dim(light: thrum::ShownLight<'_>) { let _ = light.strength(0.5); }
    /// ```
    #[must_use = "the light is dressed either way; chain the next setting or end the statement"]
    pub fn strength(self, strength: f32) -> Self {
        self.set(|dressing| dressing.strength = Some(strength.max(0.0)))
    }

    /// Reach this many world units in this picture, in place of the light's own radius.
    ///
    /// ```
    /// fn shrink(light: thrum::ShownLight<'_>) { let _ = light.radius(2.0); }
    /// ```
    #[must_use = "the light is dressed either way; chain the next setting or end the statement"]
    pub fn radius(self, radius: f32) -> Self {
        self.set(|dressing| dressing.radius = Some(radius.max(0.0)))
    }

    /// Leave the light out of this picture.
    ///
    /// ```
    /// fn out(light: thrum::ShownLight<'_>) { light.hide(); }
    /// ```
    pub fn hide(self) {
        let _ = self.set(|dressing| dressing.hidden = true);
    }
}

impl crate::Draw2d<'_> {
    /// Draw a light that is no entity at a world place, for this picture: a muzzle flash, a
    /// strike of lightning. It lights only a lit scene, and counts toward the scene's
    /// [`Lighting2d::lights`](crate::Lighting2d::lights).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn flash(mut draw: Draw2d) {
    ///     draw.light(Light2d::point(Color::rgb(1.0, 0.9, 0.6), 3), vec2(2, 1))
    ///         .lasting(seconds(0.1));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn light(&mut self, light: Light2d, at: Vec2) -> LightDraw<'_> {
        let looks = self.looks;
        let index = looks.borrow().lights.drawn.len();
        looks.borrow_mut().lights.drawn.push(DrawnLight {
            light,
            at,
            turn: 0.0,
            duration: None,
            visible_since: None,
            made: Made::here(),
        });
        LightDraw { looks, index }
    }
}

/// Settings for a light drawn in the current picture.
///
/// ```
/// use thrum::prelude::*;
/// fn strike(mut draw: Draw2d) {
///     draw.light(Light2d::point(Color::WHITE, 30).strength(2), vec2(0, 10))
///         .lasting(seconds(0.4));
/// }
/// ```
pub struct LightDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

impl LightDraw<'_> {
    /// Point a cone light along this counterclockwise angle from the world's X axis, in radians.
    ///
    /// ```
    /// fn down(draw: thrum::LightDraw<'_>) { let _ = draw.turn(-std::f32::consts::FRAC_PI_2); }
    /// ```
    #[must_use = "the light is drawn either way; chain the next setting or end the statement"]
    pub fn turn(self, radians: f32) -> Self {
        self.looks.borrow_mut().lights.drawn[self.index].turn = radians;
        self
    }

    /// Keep the light, as drawn, for a duration on the screen's clock from the first picture
    /// that shows it. It runs through a pause.
    ///
    /// ```
    /// fn linger(draw: thrum::LightDraw<'_>) { draw.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        self.looks.borrow_mut().lights.drawn[self.index].duration =
            Some(duration.num().float().max(0.0));
    }
}
