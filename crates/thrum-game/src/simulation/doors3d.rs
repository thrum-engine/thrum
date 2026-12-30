//! Doors that people open: a [`Door3d`] beside a leaf's collider swings, slides or lifts out of the way,
//! and [`step`] moves the leaf, keeps it off whoever stands there and says what happened to it.
//! ```
//! use thrum::prelude::*;
//! const GROUND: Layer = Layer::new("ground");
//! fn hang(mut entities: Entities) {
//!     let leaf = Model::cuboid(0.9, 2.1, 0.05).standing();
//!     let solid = Collider3d::cuboid(0.9, 2.1, 0.05).standing().on(GROUND);
//!     entities.spawn((Transform3d::at(0, 0, -3), leaf, solid, Door3d::swings()));
//! }
//! fn house(scene: &mut Scene) {
//!     scene.ground(Ground::flat().on(GROUND));
//!     scene.on_enter(hang);
//!     scene.rules(doors3d::step);
//! }
//! # fn main() -> Result {
//! let mut game = Game::new("House").scene(house).test()?;
//! game.step()?;
//! let door = game.single::<With<Door3d>>()?;
//! game.run(|mut doors: Query<&mut Door3d>| doors.iter_mut().for_each(|door| door.open(Vec3::ZERO)))?;
//! game.step_until(seconds(1), |game| Ok(game.get::<Door3d>(door)?.is_open()))
//! # }
//! ```

use crate::Result;

mod hand;
mod leaf;

pub use crate::definition::{
    door::{Door3d, DoorUse, DoorUsed3d},
    steps::spatial::Hung,
};
pub use hand::Doors3d;
pub use leaf::Doorposts;

/// The doors' step, named once in a scene's rules after the rules that open and shut them and before
/// `walkers3d::step`. It moves the leaves and says what happened as [`DoorUsed3d`] events.
///
/// A leaf goes no farther than what stands in its way. When it opens onto a person he has a second to
/// step aside, and then it goes on through him, solid again once he is clear. When it shuts it waits
/// until he has gone. A crate keeps it as it is.
/// ```
/// use thrum::prelude::*;
/// const GROUND: Layer = Layer::new("ground");
/// fn yard(scene: &mut Scene) {
///     scene.ground(Ground::flat().on(GROUND));
///     scene.rules((doors3d::step, walkers3d::step));
/// }
/// Game::new("Yard").scene(yard).test().unwrap().step().unwrap();
/// ```
/// # Errors
/// A door has no collider.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the SDK lends rule parameters by value"
)]
pub fn step(
    mut leaves: leaf::Leaves<'_, '_, '_, '_>,
    bodies: leaf::Bodies<'_, '_, '_, '_, '_>,
    posts: Doorposts<'_>,
) -> Result {
    leaf::step(&mut leaves, &bodies, posts)
}
