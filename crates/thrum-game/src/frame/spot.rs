//! A place in a 3D picture that is worked out only when the picture is: a point of a model goes
//! where the camera, a kick and the hand that holds it put the model last.
use glam::Quat;

use crate::{Pose3d, Transform3d, vec3};

use super::{
    events::EventRing,
    held::Shrink,
    standing::{Placed, Showing},
};

pub(crate) use crate::definition::spot::Spot;
pub use crate::definition::spot::Spot3d;

impl Spot3d {
    /// What the screen calls the entity that it is on.
    pub(super) fn of(self, showing: Showing<'_>) -> Option<u128> {
        match self.0 {
            Spot::At(_) => None,
            Spot::On(entity, _) => Some(showing.standing.called(entity)),
        }
    }
}

/// Where one picture has a spot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spotted {
    pub(crate) at: [f32; 3],
    /// How the entity is turned there, whose ahead is `-z`. `None` for a plain place.
    pub(crate) turn: Option<Quat>,
    /// For a spot on a held thing, what stays on it. `at` is for what leaves it.
    pub(crate) held: Option<InHand>,
}

/// A spot on a thing the player holds, for what is drawn as the thing is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InHand {
    /// Where the hand has the spot. [`Spotted::at`] is the point of the world that shows at the same
    /// place of the screen.
    pub(crate) at: [f32; 3],
    pub(crate) shrink: Shrink,
}

impl From<[f32; 3]> for Spotted {
    fn from(at: [f32; 3]) -> Self {
        Self {
            at,
            turn: None,
            held: None,
        }
    }
}

impl Showing<'_> {
    /// Where this picture has a spot, or `None` for one on an entity that never stood in 3D or
    /// has been gone for longer than an event is kept. Ask after the picture's view is final.
    pub(crate) fn spot(self, spot: Spot3d, events: Option<&EventRing>) -> Option<Spotted> {
        let (entity, [x, y, z]) = match spot.0 {
            Spot::At(at) => return Some(at.into()),
            Spot::On(entity, point) => (entity, point),
        };
        let stood = if let Some(handle) = self.standing.handle(entity) {
            self.shown::<Transform3d>(handle, entity)?
        } else {
            let at = events?.departed(entity)?;
            Transform3d::stand(None, Pose3d::sample(at, None, 1.0, false, false))
        };
        let [across, up, back] = stood.scale;
        let away = stood
            .pose
            .rotation
            .rotate(vec3(x * across, y * up, z * back))
            .f32();
        let at = std::array::from_fn(|axis| stood.pose.position[axis] + away[axis]);
        let held = self.shrink(stood.held);
        let (turn, real) = stood.pose.rotation.to_quaternion();
        let [i, j, k] = turn.f32();
        Some(Spotted {
            at: held.map_or(at, |held| held.seen(at)),
            turn: Some(Quat::from_xyzw(i, j, k, real.float())),
            held: held.map(|shrink| InHand { at, shrink }),
        })
    }
}
