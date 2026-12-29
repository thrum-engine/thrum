//! Sampling one loop of the set at a cycle phase.
use glam::{Quat, Vec3};

use thrum_asset::animation::LoopRole;

use crate::{Locomotion, Pose};

/// The last phase a clip played once is shown at: just short of one, so a phase that wraps
/// still names its end.
pub(crate) const ONCE_END: f32 = 1.0 - 1e-6;

impl Locomotion {
    /// Count evaluations of loops on this rig from the first observation.
    /// The count is for whole-rig audits. An actor reports its own work
    /// directly so two jobs can sample the same rig at once.
    #[must_use]
    pub fn loop_poses_evaluated(&self) -> u64 {
        self.observed
            .get_or_init(Default::default)
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Write loop `index` at cycle `phase` into `pose`'s local transforms. Frames are evenly spaced
/// over the cycle and the last wraps to the first. A clip played once does not wrap: its frames
/// run from its start to its end, and a phase outside them shows the nearer.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a phase in [0, 1) scaled by a small frame count"
)]
pub(crate) fn sample(locomotion: &Locomotion, index: usize, phase: f32, pose: &mut Pose) -> u32 {
    if let Some(count) = locomotion.observed.get() {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let set = locomotion.set();
    let joints = locomotion.joint_count();
    pose.resize(joints);
    let frames = set.frames(index);
    let count = frames.len() / joints;
    let once = set.loops()[index].role() == LoopRole::Once;
    let phase = if set.loops()[index].reversed() {
        -phase
    } else {
        phase
    };
    let at = if once {
        phase.clamp(0.0, 1.0) * (count - 1) as f32
    } else {
        phase.rem_euclid(1.0) * count as f32
    };
    let first = (at as usize).min(count - 1);
    let next = if once {
        (first + 1).min(count - 1)
    } else {
        (first + 1) % count
    };
    let t = at - first as f32;
    for j in 0..joints {
        let a = frames[first * joints + j];
        let b = frames[next * joints + j];
        let qa = Quat::from_array(a.rotation).normalize();
        let mut qb = Quat::from_array(b.rotation).normalize();
        if qa.dot(qb) < 0.0 {
            qb = -qb;
        }
        pose.rotations[j] = qa.lerp(qb, t).normalize();
        pose.translations[j] = Vec3::from(a.translation).lerp(Vec3::from(b.translation), t);
        pose.scales[j] = Vec3::from(a.scale).lerp(Vec3::from(b.scale), t);
    }
    1
}
