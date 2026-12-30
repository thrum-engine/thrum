//! Local joint transforms and the parts of a skeleton that move together.

use glam::{Mat4, Quat, Vec3};

/// The last joint that hangs from each: those between hang from it too, but in a skeleton whose
/// joints are in another order, where it is the last of all.
pub(crate) fn lasts(parents: &[Option<usize>]) -> Vec<usize> {
    let count = parents.len();
    let mut lasts: Vec<usize> = (0..count).collect();
    for joint in (0..count).rev() {
        if let Some(parent) = parents[joint] {
            lasts[parent] = lasts[parent].max(lasts[joint]);
        }
    }
    let within = |joint: usize, above: usize| {
        let mut joint = Some(joint);
        while let Some(here) = joint.filter(|here| *here != above) {
            joint = parents[here];
        }
        joint.is_some()
    };
    let ordered = |joint: &usize| (*joint..=lasts[*joint]).all(|below| within(below, *joint));
    let whole: Vec<bool> = (0..count).map(|joint| ordered(&joint)).collect();
    for (last, whole) in lasts.iter_mut().zip(whole) {
        if !whole {
            *last = count - 1;
        }
    }
    lasts
}

/// A pose in model space: each joint's local transform and its model-space matrix.
#[derive(Clone, Debug, Default)]
pub struct Pose {
    /// Parent-relative rotation of each joint.
    pub rotations: Vec<Quat>,
    /// Parent-relative translation of each joint.
    pub translations: Vec<Vec3>,
    /// Parent-relative scale of each joint.
    pub scales: Vec<Vec3>,
    /// Model-space matrix of each joint, filled by [`Pose::globals`].
    pub model: Vec<Mat4>,
}

impl Pose {
    pub(crate) fn resize(&mut self, joints: usize) {
        self.rotations.resize(joints, Quat::IDENTITY);
        self.translations.resize(joints, Vec3::ZERO);
        self.scales.resize(joints, Vec3::ONE);
        self.model.resize(joints, Mat4::IDENTITY);
    }

    /// Recompute every model-space matrix from the local transforms.
    pub fn globals(&mut self, parents: &[Option<usize>]) {
        self.globals_of(parents, 0..=parents.len().saturating_sub(1));
    }

    /// The same for `joints` alone, whose parents outside them have theirs.
    pub(crate) fn globals_of(
        &mut self,
        parents: &[Option<usize>],
        joints: std::ops::RangeInclusive<usize>,
    ) {
        for i in joints.take_while(|joint| *joint < parents.len()) {
            let parent = parents[i];
            let local = Mat4::from_scale_rotation_translation(
                self.scales[i],
                self.rotations[i],
                self.translations[i],
            );
            self.model[i] = parent.map_or(local, |p| self.model[p] * local);
        }
    }

    /// Model-space rotation of joint `i`, from its matrix.
    #[must_use]
    pub fn model_rotation(&self, i: usize) -> Quat {
        let (_, rotation, _) = self.model[i].to_scale_rotation_translation();
        rotation
    }

    /// Model-space position of joint `i`.
    #[must_use]
    pub fn model_position(&self, i: usize) -> Vec3 {
        self.model[i].w_axis.truncate()
    }
}
