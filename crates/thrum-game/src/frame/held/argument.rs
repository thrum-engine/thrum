//! A model cursor authors one hold on the current picture.
use super::Hold;
use crate::ShownModel;
impl<'a> ShownModel<'a> {
    /// Show the model in front of the eye in this picture, as something the player holds: its
    /// origin so many metres to the right, up and back, so ahead is negative. The model's own
    /// ahead, `-z`, points ahead. Say it in every picture.
    ///
    /// What is attached to the entity comes along, and so do its `Light3d` and its `Sound`. No wall
    /// cuts into it and it casts no shadow. The entity stays where the rules have it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Gun { owner: Player }
    /// fn hold(me: Me, guns: Query<(Entity, &Gun)>, mut shown: Shown<Model>) {
    ///     for (entity, gun) in &guns {
    ///         if gun.owner == me.player() { shown.of(entity).hold_at([0.14, -0.16, -0.45]); }
    ///     }
    /// }
    /// ```
    pub fn hold_at(&mut self, place: [f32; 3]) -> HeldModel<'a> {
        self.dress(|dressing| {
            dressing.hold = Some(Hold {
                at: place.map(finite),
                turn: [0.0; 3],
                fov: 50.0,
                sway: 1.0,
                pivot: [0.0; 3],
            });
        });
        HeldModel(self.again())
    }
}

/// A model held in front of the eye for this picture, as [`ShownModel::hold_at`] gives it.
///
/// ```
/// use thrum::prelude::*;
/// fn rifle(mut shown: Shown<Model>, rifle: Entity) {
///     shown.of(rifle).hold_at([0.1, -0.12, -0.4]).turn([0.0, 2.0, 0.0]).pivot([0.0, 0.0, 0.3]);
/// }
/// ```
pub struct HeldModel<'a>(ShownModel<'a>);

#[expect(
    clippy::return_self_not_must_use,
    reason = "each call takes effect even when it ends the chain"
)]
impl HeldModel<'_> {
    fn edit(mut self, change: impl FnOnce(&mut Hold)) -> Self {
        self.0.dress(|dressing| {
            if let Some(hold) = &mut dressing.hold {
                change(hold);
            }
        });
        self
    }

    /// Turn it in the hand by angles in degrees: up, to the left, and leaning to the left.
    ///
    /// ```
    /// fn canted(gun: thrum::HeldModel) { gun.turn([0.0, 0.0, 10.0]); }
    /// ```
    pub fn turn(self, degrees: [f32; 3]) -> Self {
        self.edit(|hold| hold.turn = degrees.map(finite))
    }

    /// Show it through a field of view of its own, in degrees: 50 unless set, so that a wide view of
    /// the world does not stretch it.
    ///
    /// ```
    /// fn close(gun: thrum::HeldModel) { gun.fov(40.0); }
    /// ```
    pub fn fov(self, degrees: f32) -> Self {
        let degrees = if degrees.is_finite() { degrees } else { 50.0 };
        self.edit(|hold| hold.fov = degrees.clamp(1.0, 170.0))
    }

    /// How much it lags a turn, breathes and swings with the steps: 1 unless set, and 0 for a
    /// dashboard or a helmet.
    ///
    /// ```
    /// fn steady(gun: thrum::HeldModel) { gun.sway(0.3); }
    /// ```
    pub fn sway(self, amount: f32) -> Self {
        self.edit(|hold| hold.sway = finite(amount))
    }

    /// The point of the model that turns, kicks and sway go about, as metres to its right, up and
    /// back: its origin unless set. A rifle turns about its butt.
    ///
    /// ```
    /// fn shouldered(rifle: thrum::HeldModel) { rifle.pivot([0.0, -0.04, 0.35]); }
    /// ```
    pub fn pivot(self, point: [f32; 3]) -> Self {
        self.edit(|hold| hold.pivot = point.map(finite))
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
