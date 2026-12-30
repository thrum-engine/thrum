//! The reference pose of the feet, shared by rig admission and terrain fitting.

use glam::Vec3;

/// Where each leg's foot stands in the set's reference pose, and which side of the body it is
/// on, for the plane under the body.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stance {
    /// Each foot's model-space position in the reference pose.
    pub(crate) homes: Vec<Vec3>,
    /// Whether each foot is a fore foot.
    pub(super) fore: Vec<bool>,
    /// Whether each foot is on the left.
    pub(super) left: Vec<bool>,
    /// Model distance between the fore and hind feet's centres, if the body has both.
    pub(super) length: Option<f32>,
    /// Model distance between the left and right feet's centres, if the body has both and fore
    /// and hind feet as well.
    pub(super) width: Option<f32>,
}

impl Stance {
    pub(crate) fn of(homes: Vec<Vec3>, forward: Vec3, leg_length: f32) -> Self {
        let left_axis = Vec3::Y.cross(forward);
        let count = homes.len().max(1);
        #[expect(clippy::cast_precision_loss, reason = "at most eight feet")]
        let mean = homes.iter().copied().sum::<Vec3>() / count as f32;
        let fore: Vec<bool> = homes
            .iter()
            .map(|h| (*h - mean).dot(forward) > 0.0)
            .collect();
        let left: Vec<bool> = homes
            .iter()
            .map(|h| (*h - mean).dot(left_axis) > 0.0)
            .collect();
        let centre = |pick: &dyn Fn(usize) -> bool| {
            let chosen: Vec<Vec3> = (0..homes.len())
                .filter(|&i| pick(i))
                .map(|i| homes[i])
                .collect();
            #[expect(clippy::cast_precision_loss, reason = "at most eight feet")]
            (!chosen.is_empty()).then(|| chosen.iter().copied().sum::<Vec3>() / chosen.len() as f32)
        };
        let length = match (centre(&|i| fore[i]), centre(&|i| !fore[i])) {
            (Some(a), Some(b)) => Some((a - b).dot(forward)).filter(|d| *d > 0.1 * leg_length),
            _ => None,
        };
        let width = match (centre(&|i| left[i]), centre(&|i| !left[i])) {
            (Some(a), Some(b)) if length.is_some() => {
                Some((a - b).dot(left_axis)).filter(|d| *d > 0.05 * leg_length)
            }
            _ => None,
        };
        Self {
            homes,
            fore,
            left,
            length,
            width,
        }
    }
}
