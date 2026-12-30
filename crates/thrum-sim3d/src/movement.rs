use crate::{QueryError, Shape, SweepGap, Vector3, sweep::validate_motions};
use thrum_core::profile::Number;

mod path;
mod scene;
mod settings;
mod slide;

use path::Path;
pub use path::{
    MAX_MOVE_CONTACTS, MAX_MOVE_LEGS, MoveContact, MoveLeg, MoveResting, MoveSurface, MoveTarget,
};
use scene::Scene;
pub use settings::{
    MAX_MOVE_MOTION, MOVE_SKIN_DENOMINATOR, MoveIndex, MoveScene, MoveSettings, Surface,
};
use slide::{Foot, Planes, clip, slide, try_snap};

/// Result of one kinematic tick. Positions use the centre of a sphere or cuboid
/// and the first endpoint of a capsule, matching the shape's translation anchor.
#[derive(Debug, Clone)]
pub struct MoveResult {
    /// Final position of the mover's anchor.
    pub end: Vector3,
    /// Whether contact or a domain limit curtailed the requested motion.
    pub blocked: bool,
    /// Supplied velocity after contact constraints.
    pub velocity: Vector3,
    /// Surfaces within the skin of the final shape.
    pub resting: MoveResting,
    /// Exact pair tests, including discarded trials. A pair a cheap bound parts is not one.
    pub pair_tests: usize,
    path: Path,
    planes: Planes,
    settings: MoveSettings,
}

impl MoveResult {
    /// Accepted path, including a rest if time remains.
    pub fn legs(&self) -> &[MoveLeg] {
        self.path.legs()
    }

    /// Remove what the move's contacts stopped from a velocity. A floor stops a fall and never
    /// lifts, so a walker that reaches the top of a slope does not leave it.
    pub fn slide(&self, velocity: Vector3) -> Vector3 {
        self.planes.stop(velocity, self.settings)
    }

    /// Contacts in time order, with fixed and index identities breaking initial ties.
    pub fn contacts(&self) -> impl ExactSizeIterator<Item = &MoveContact> {
        self.path.contacts()
    }
}

/// Sweep, slide and optionally follow the ground over one kinematic tick.
///
/// A floor that has risen into the mover's foot, by no more than a stair, lifts it: the move ends
/// on top of that floor. Nothing else pushes a mover out of what it begins inside.
///
/// The move owns no world state. Translate the supplied shape by the difference
/// between its original anchor and the returned end to use its final pose.
///
/// # Errors
/// Returns the faulty shape, motion, velocity or settings input.
pub fn move_shape(
    mover: Shape,
    motion: Vector3,
    velocity: Vector3,
    sources: MoveScene<'_>,
    settings: MoveSettings,
) -> Result<MoveResult, QueryError> {
    mover.validate()?;
    validate_motions(mover, motion, None, SweepGap::HalfTolerance)?;
    settings.validate(velocity)?;
    let scene = Scene::new(sources, settings, mover);
    let start = mover.reference();
    let grounded = scene.resting(start).floor.is_some();
    let held = grounded
        && settings.snap_distance > Number::ZERO
        && motion.dot(settings.up) <= Number::ZERO
        && velocity.dot(settings.up) <= Number::ZERO;
    let motion = if held {
        settings.horizontal(motion)
    } else {
        motion
    };
    let mut path = Path::new(start);
    scene.initial_contacts(&mut path, motion);
    let mut step = None;
    let foot = if grounded { Foot::Ground } else { Foot::Air };
    let mut state = slide(&scene, &mut path, motion, foot, &mut step);
    if let Some(step) = step {
        state.try_step(&scene, &mut path, &step);
    }
    if grounded
        && motion.dot(settings.up) <= Number::ZERO
        && velocity.dot(settings.up) <= Number::ZERO
    {
        try_snap(&scene, &mut path);
    }
    let end = scene.stand(path.position());
    path.travel(end, path.time());
    let resting = scene.resting(end);
    let mut planes = state.planes;
    for surface in [resting.floor, resting.wall, resting.ceiling]
        .into_iter()
        .flatten()
    {
        planes.push(surface, grounded, settings);
    }
    path.finish();
    Ok(MoveResult {
        end,
        blocked: state.blocked,
        velocity: clip(velocity, &planes, settings),
        resting,
        pair_tests: scene.pair_tests(),
        path,
        planes,
        settings,
    })
}
