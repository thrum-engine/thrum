//! Lend only this viewer's drawing cursor to an authored frame callback.
use super::Dressing;
use crate::frame::{EventCursor, FrameArgument, FrameContext, look::Looks};
use crate::{Entity, Light3d, Shown};
use std::cell::RefCell;
impl Shown<'_, Light3d> {
    /// Dress one entity's lamp on this screen, for this picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Torch;
    /// fn flicker(torches: Query<Entity, With<Torch>>, mut shown: Shown<Light3d>, frame: Frame) {
    ///     let wave = (frame.seconds() * 11.0).sin() * 0.1 + (frame.seconds() * 23.7).sin() * 0.06;
    ///     for torch in &torches {
    ///         shown.of(torch).strength(1.0 + wave);
    ///     }
    /// }
    /// ```
    pub fn of(&mut self, entity: Entity) -> ShownLight3d<'_> {
        ShownLight3d {
            looks: self.looks,
            entity,
        }
    }
}

impl FrameArgument for Shown<'_, Light3d> {
    type Scratch = ();
    type Item<'a> = Shown<'a, Light3d>;

    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<Shown<'static, Light3d>>(
            crate::frame::NeedKind::Deep,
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

/// A lamp dressed on the current screen, for this picture. The world never sees it.
///
/// ```
/// use thrum::prelude::*;
/// fn dress(mut shown: Shown<Light3d>, lamp: Entity) { shown.of(lamp).strength(0.5); }
/// ```
pub struct ShownLight3d<'a> {
    looks: &'a RefCell<Looks>,
    entity: Entity,
}

impl ShownLight3d<'_> {
    fn set(&mut self, change: impl FnOnce(&mut Dressing)) {
        change(
            self.looks
                .borrow_mut()
                .lamps
                .dressing
                .entry(self.entity)
                .or_default(),
        );
    }

    /// Multiply the lamp's lumens in this picture.
    ///
    /// ```
    /// fn dim(lamp: &mut thrum::ShownLight3d) { lamp.strength(0.5); }
    /// ```
    pub fn strength(&mut self, strength: f32) {
        self.set(|dressing| dressing.strength = strength.max(0.0));
    }

    /// Let the lamp waver as a flame does, by up to this share of its light: 0.15 for a candle or a
    /// lantern, 0.3 for a torch in a draught. In somebody's hand the flame moves about a little too,
    /// and the shadows with it. Each flame wavers by itself.
    ///
    /// ```
    /// fn burn(lamp: &mut thrum::ShownLight3d) { lamp.flicker(0.15); }
    /// ```
    pub fn flicker(&mut self, amount: f32) {
        self.set(|dressing| dressing.flicker = amount.clamp(0.0, 1.0));
    }

    /// Reach this many metres in this picture, in place of the lamp's own reach.
    ///
    /// ```
    /// fn shrink(lamp: &mut thrum::ShownLight3d) { lamp.reach(2.0); }
    /// ```
    pub fn reach(&mut self, metres: f32) {
        self.set(|dressing| dressing.reach = Some(metres.max(0.0)));
    }

    /// Leave the lamp out of this picture.
    ///
    /// ```
    /// fn out(lamp: &mut thrum::ShownLight3d) { lamp.hide(); }
    /// ```
    pub fn hide(&mut self) {
        self.set(|dressing| dressing.hidden = true);
    }
}
