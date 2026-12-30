//! What a skin tells the Sun's maps: where the last submitted picture cast it, and how far it has
//! moved since.

use glam::{Mat4, Vec3};
use thrum_render::contribution::{CasterChanges, ShadowBounds};

use super::poses::{Pose, Poses};
use crate::records::FarRecord;
use crate::skin::resident::Resident;
use std::cell::RefCell;

/// How far a limb travels in one cycle of a gait, in radii of the skin.
const STRIDE: f32 = 3.0;

/// A skin as the last submitted picture cast it.
#[derive(Default)]
pub(super) struct Cast {
    bounds: Option<ShadowBounds>,
    /// Whether the cascades had it, and not the height map alone.
    near: bool,
    model: Mat4,
    pose: Pose,
    far: Option<FarRecord>,
}

/// Borrow the palette only for a body contributed by the near path.
pub(super) struct Current<'a> {
    pub(super) bounds: Option<ShadowBounds>,
    pub(super) near: bool,
    pub(super) far: Option<FarRecord>,
    pub(super) poses: &'a RefCell<Poses>,
}

impl Cast {
    pub(super) fn changes(
        &self,
        current: &Current<'_>,
        resident: &Resident,
        changes: &mut CasterChanges,
    ) {
        let (was, now) = match (self.bounds, current.bounds) {
            (Some(was), Some(now)) if self.near == current.near => (was, now),
            (was, now) => {
                for bounds in was.into_iter().chain(now) {
                    changes.replaced(bounds);
                }
                return;
            }
        };
        let bounds = was.union(now);
        let radius = resident.product.radius();
        let whole = |a: Mat4, b: Mat4| {
            let by = b - a;
            let turned = by.x_axis.length() + by.y_axis.length() + by.z_axis.length();
            by.w_axis.truncate().length() + turned * radius
        };
        match (self.far, current.far) {
            (None, None) => {
                let poses = current.poses.borrow();
                let (pose, model) = poses.current();
                if self.pose.same_sample(pose) && self.model == model {
                    return;
                }
                let world = |model: Mat4, palette: &[Mat4]| {
                    palette.iter().map(move |joint| model * *joint).collect()
                };
                let then: Vec<_> = world(self.model, self.pose.palette());
                let now: Vec<_> = world(model, pose.palette());
                let moved = resident.limbs().moved(then.into_iter(), now.into_iter());
                changes.moved(bounds, moved);
            }
            (Some(then), Some(now)) => {
                let model = |record: &FarRecord| Mat4::from_cols_array_2d(&record.model);
                let phase = (now.phase - then.phase).abs().fract();
                let stride = if then.clip == now.clip {
                    phase.min(1.0 - phase) * STRIDE
                } else {
                    1.0
                };
                let scale = Vec3::from(now.model[0].first_chunk::<3>().map_or([1.0; 3], |x| *x));
                let moved = whole(model(&then), model(&now)) + stride * radius * scale.length();
                changes.moved(bounds, moved);
            }
            (None, Some(_)) | (Some(_), None) => changes.other_detail(bounds),
        }
    }

    pub(super) fn commit(&mut self, current: &Current<'_>) {
        self.bounds = current.bounds;
        if self.bounds.is_none() {
            return;
        }
        self.near = current.near;
        self.far = current.far;
        if self.far.is_some() {
            return;
        }
        let poses = current.poses.borrow();
        let (pose, model) = poses.current();
        self.pose.follow(pose);
        self.model = model;
    }
}
