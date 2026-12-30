//! Characters with a mind of their own: [`Walker3d`] is told where to go, and [`step`] finds the way
//! over the level, steers everybody clear of each other, moves them and looks and listens for them.
//! ```
//! use thrum::prelude::*;
//! const GROUND: Layer = Layer::new("ground");
//! fn meet(mut walkers: Query<&mut Walker3d>) {
//!     for walker in &mut walkers {
//!         walker.walk_to(vec3(0, 0, 0));
//!     }
//! }
//! fn square(scene: &mut Scene) {
//!     scene.ground(Ground::flat().on(GROUND));
//!     scene.rules((meet, walkers3d::step));
//! }
//! # Game::new("Square").scene(square).test().unwrap();
//! ```

use crate::{
    DoorUsed3d, Emit, Entity, Params, Players, Query, Ragdoll, Result, Tick, Transform3d, Without,
};

mod actor;
mod ground;
mod held;
mod notice;
mod rows;
mod senses;
mod target;
mod told;
mod walkable;
#[cfg(feature = "dev")]
pub(crate) use actor::words;

pub use crate::definition::noises::Noises3d;
pub use crate::definition::steps::spatial::Walkers3d;
#[doc(hidden)]
pub use crate::execution::workers::Workers;
pub(crate) use actor::unstepped;
pub use actor::{Going, Walker3d};
pub use ground::WalkersGround3d;
pub(crate) use ground::{GroundWork, NavCache};
pub use senses::Senses3d;
pub use target::{Goal3d, Noticed3d};
pub use walkable::{Walkable3d, WalkableLoan};

use actor::doors::gate::{Doors, Gates};
use actor::walk;
use notice::observe;
use rows::{Others, WalkerRows, Watchers};

/// The walkers' step, named once in a scene's rules after the rules that give orders and before
/// `physics3d::step`. It takes in what has changed in the level, finds the ways asked for, steers
/// everybody, moves them, and then looks and listens for whoever has [`Senses3d`]. A rule before it
/// reads how orders went and what was noticed a tick ago, and a rule after it sees where people are now.
/// ```
/// use thrum::prelude::*;
/// const GROUND: Layer = Layer::new("ground");
/// fn orders(mut walkers: Query<&mut Walker3d>) {
///     for walker in &mut walkers { walker.walk_to(vec3(3, 0, 0)); }
/// }
/// fn yard(scene: &mut Scene) {
///     scene.ground(Ground::flat().on(GROUND));
///     scene.rules((orders, walkers3d::step, physics3d::step));
/// }
/// Game::new("Yard").scene(yard).test().unwrap().step().unwrap();
/// ```
/// # Errors
/// A walker has no standing capsule, a scene has a fifth sort of walker, or an order names a mark that is
/// not set.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the SDK lends rule parameters by value"
)]
pub fn step(
    walkers: WalkerRows<'_, '_, '_, '_, '_, '_>,
    others: Others<'_, '_, '_, '_>,
    mut watchers: Watchers<'_, '_, '_, '_>,
    places: Query<'_, &Transform3d, Without<Walker3d>>,
    footing: Footing<'_>,
    players: Players<'_>,
    tick: Tick,
) -> Result {
    let Footing {
        mut work,
        ground,
        mut noises,
        mut doors,
        mut used,
        settings,
        level,
        family,
        random,
        workers,
        ragdolls,
    } = footing;
    let mut ground = ground.work();
    // Whoever has fallen goes nowhere, sees nothing and hears nothing until he is up again.
    let down = ragdolls.iter().filter(|(_, doll)| !doll.is_up());
    let mut down: Vec<Entity> = down.map(|(who, _)| who).collect();
    down.sort_unstable();
    let gates = Gates::gather(&doors, &mut ground, &level);
    let scratch = work.borrow::<walk::Scratch>();
    let mut walkers = scratch.attached.in_world(walkers, &family);
    let world = walk::World {
        scratch,
        level: &level,
        family: &family,
        settings: *settings,
        random: &random,
        workers,
        tick,
        down: &down,
        gates: &gates,
    };
    let mut hands = (&mut doors, &mut used);
    let result = walk::step(
        &mut walkers,
        &others,
        &places,
        &mut ground,
        world,
        players,
        &mut hands,
    )
    .and_then(|()| {
        observe::step(
            &mut walkers,
            &others,
            &mut watchers,
            &mut noises,
            (&level, &family, &down),
            |count| ground.rooms(gates.shut(), count),
            tick,
        )
    });
    scratch.attached.localize(walkers, &family);
    result
}

/// What the step walks on and hears: the ground, the level it is made of, the noises, the doors, the
/// scene's settings, its chances and the workers that make the ground.
#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// fn yard(scene: &mut Scene) { scene.rules(walkers3d::step); }
/// ```
#[derive(Params)]
pub struct Footing<'t> {
    work: crate::execution::params::StepWork<'t>,
    ground: Walkable3d<'t>,
    noises: crate::ResMut<'t, Noises3d>,
    doors: Doors<'t>,
    used: Emit<'t, DoorUsed3d>,
    settings: crate::Res<'t, Walkers3d>,
    level: crate::Level3d<'t>,
    family: crate::Family<'t>,
    random: crate::Random,
    workers: Workers,
    ragdolls: Query<'t, (Entity, &'t Ragdoll)>,
}
