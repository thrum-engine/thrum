//! Clip frames and timing shared by standing, travelling and airborne motion.
use glam::Quat;
use thrum_asset::animation::{JointTransform, NAME_BYTES};

use super::{joints::above, names::Use, step::Step};
use crate::locomotion::Skeleton;

/// One clip of a model: seconds, and its poses with the last at its end.
pub(crate) struct Motion<'m> {
    pub(crate) name: &'m str,
    pub(crate) seconds: f32,
    pub(crate) poses: &'m [JointTransform],
}

/// One clip that is used, on the way to a loop of the set.
pub(super) struct Used<'m, 'c> {
    pub(super) index: usize,
    /// The set it belongs to: 0 with no stance, and its stance's.
    pub(super) set: usize,
    pub(super) kind: Use,
    pub(super) clip: &'c Motion<'m>,
    pub(super) frames: Vec<Vec<JointTransform>>,
    /// Seconds from one frame to the next.
    pub(super) dt: f32,
    pub(super) step: Step,
}

impl Used<'_, '_> {
    pub(super) fn name(&self) -> String {
        title(self.clip.name)
    }

    /// A clip that is played once, and does not lead to its own first frame.
    pub(super) fn once(&self) -> bool {
        matches!(self.kind, Use::Jump | Use::Land)
    }

    pub(super) fn goes(&self) -> bool {
        matches!(self.kind, Use::Gait(_) | Use::Back(_))
    }

    /// How long its frames last.
    pub(super) fn seconds(&self) -> f32 {
        let steps = self.frames.len() - usize::from(self.once() && self.frames.len() > 1);
        self.dt * steps as f32
    }
}

/// The frames of a clip of `joints` as it is played.
pub(super) fn used<'m, 'c>(
    clip: &'c Motion<'m>,
    index: usize,
    kind: Use,
    joints: usize,
) -> Used<'m, 'c> {
    let whole = clip.poses.len() / joints;
    let dt = clip.seconds / (whole.max(2) as f32 - 1.0);
    let (set, kind) = kind.parted();
    let mut used = Used {
        index,
        set,
        kind,
        clip,
        frames: Vec::new(),
        dt,
        step: Step::default(),
    };
    used.frames = if used.once() {
        clip.poses.chunks_exact(joints).map(<[_]>::to_vec).collect()
    } else {
        frames(clip, joints)
    };
    used
}

/// A clip's name as a set holds it: a long one without its exporter's prefix, or two clips under one
/// long prefix would be cut to the same name.
pub(crate) fn title(name: &str) -> String {
    let own = name.rsplit('|').next().unwrap_or(name);
    let name = if name.len() > NAME_BYTES { own } else { name };
    let mut end = name.len().min(NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

/// A clip's frames for a loop, whose last leads to its first: without the last of a clip that
/// ends as it begins.
pub(super) fn frames(clip: &Motion<'_>, joints: usize) -> Vec<Vec<JointTransform>> {
    let mut frames: Vec<_> = clip.poses.chunks_exact(joints).map(<[_]>::to_vec).collect();
    if frames.len() > 1 {
        let (first, last) = (&frames[0], &frames[frames.len() - 1]);
        let same = first.iter().zip(last).all(|(a, b)| {
            let turn = Quat::from_array(a.rotation).dot(Quat::from_array(b.rotation));
            turn.abs() > 0.999_9
        });
        if same {
            frames.pop();
        }
    }
    frames
}

/// Move the whole body of every frame up by what `by` gives for it.
pub(super) fn raise(
    skeleton: &Skeleton,
    thigh: usize,
    frames: &mut [Vec<JointTransform>],
    by: impl Fn(usize) -> f32,
) {
    // The joint that everything over the legs hangs from. Joint 0 is the origin and stands still.
    let mut top = thigh;
    while let Some(up) = above(skeleton, top) {
        top = up;
    }
    for (index, frame) in frames.iter_mut().enumerate() {
        frame[top].translation[1] += by(index);
    }
}
