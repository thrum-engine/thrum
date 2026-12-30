//! A bound rig and its sampling rules, including root tilt at a fixed heading.

use super::{
    bounds,
    rig::{Clip, JointTransform, Skeleton, Skin, ground_forward},
};
use crate::AssetError;
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct RootTilt {
    pitch: f32,
    roll: Quat,
}

impl RootTilt {
    fn new(heading: Quat, rotation: [f32; 4]) -> Self {
        let tilt = heading.conjugate() * Quat::from_array(rotation).normalize();
        let forward = tilt * Vec3::X;
        let pitch = forward.y.atan2(forward.x);
        let roll = Quat::from_rotation_z(-pitch) * tilt;
        // Drop the residual yaw allowed by the authored key tolerance.
        let roll = Quat::from_xyzw(roll.x, 0.0, 0.0, roll.w).normalize();
        Self { pitch, roll }
    }

    fn interpolate(self, to: Self, fraction: f32) -> Self {
        Self {
            pitch: self.pitch + (to.pitch - self.pitch) * fraction,
            roll: self.roll.slerp(to.roll, fraction),
        }
    }

    fn rotation(self, heading: Quat) -> [f32; 4] {
        (heading * Quat::from_rotation_z(self.pitch) * self.roll).to_array()
    }
}

/// An admitted, shared rig, skin and one or more clips. The conservative radius covers all clips,
/// rest and blends without a meshlet sphere or bind-normal cone.
#[derive(Debug)]
pub struct SkinnedProduct {
    skeleton: Skeleton,
    skin: Skin,
    clips: Vec<Arc<Clip>>,
    radius: f32,
    root_heading: Quat,
}

impl SkinnedProduct {
    /// Validate both bindings and compute the animated bound before draw admission.
    ///
    /// # Errors
    /// Refuses an incompatible triple or unrepresentable envelope.
    pub fn new(skeleton: Skeleton, skin: Skin, clip: Clip) -> Result<Self, AssetError> {
        Self::with_clips(skeleton, skin, vec![clip])
    }

    /// Validate a skin and one or more clips against the same skeleton and compute the
    /// conservative animated bound covering every clip and blend.
    ///
    /// # Errors
    /// Refuses an empty clip list, incompatible binding or unrepresentable envelope.
    pub fn with_clips(
        skeleton: Skeleton,
        skin: Skin,
        clips: Vec<Clip>,
    ) -> Result<Self, AssetError> {
        if clips.is_empty() {
            return Err(AssetError::Malformed("skin clip count"));
        }
        skin.bind(&skeleton)?;
        for clip in &clips {
            clip.bind(&skeleton)?;
        }
        let radius = bounds::radius(&skeleton, &skin, &clips);
        if !radius.is_finite() || radius <= 0.0 {
            return Err(AssetError::Malformed("skin animated envelope"));
        }
        let forward =
            ground_forward(Quat::from_array(skeleton.joints()[0].rest.rotation).normalize());
        let root_heading = Quat::from_rotation_y((-forward.z).atan2(forward.x));
        Ok(Self {
            skeleton,
            skin,
            clips: clips.into_iter().map(Arc::new).collect(),
            radius,
            root_heading,
        })
    }

    /// Shared cooked geometry.
    #[must_use]
    pub fn skin(&self) -> &Skin {
        &self.skin
    }

    /// Shared cooked skeleton.
    #[must_use]
    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    /// Primary shared cooked clip.
    #[must_use]
    pub fn clip(&self) -> &Clip {
        &self.clips[0]
    }

    /// All shared cooked clips bound to this skeleton.
    #[must_use]
    pub fn clips(&self) -> &[Arc<Clip>] {
        &self.clips
    }

    /// Radius about the model-space origin.
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// Sample model-space skinning matrices in palette order from the primary clip.
    /// A zero blend samples the bind pose. The caller reuses the storage across frames.
    pub fn sample(
        &self,
        seconds: f32,
        blend: f32,
        global: &mut Vec<Mat4>,
        palette: &mut Vec<Mat4>,
    ) {
        self.sample_clip_from_rest(0, seconds, true, blend, global, palette);
    }

    /// Sample a selected clip blended from the rest pose (`blend = 0` rest, `blend = 1` clip).
    pub fn sample_clip_from_rest(
        &self,
        clip_index: usize,
        seconds: f32,
        looping: bool,
        blend: f32,
        global: &mut Vec<Mat4>,
        palette: &mut Vec<Mat4>,
    ) {
        global.clear();
        palette.clear();
        let joints = self.skeleton.joints();
        let clip = self.clips.get(clip_index).unwrap_or(&self.clips[0]);
        let (frame, next, fraction) = clip_frame_cursor(clip, joints.len(), seconds, looping);
        let samples = clip.samples();
        let blend = blend.clamp(0.0, 1.0);
        for (index, joint) in joints.iter().enumerate() {
            let start = samples[frame * joints.len() + index];
            let end = samples[next * joints.len() + index];
            let mut local = joint
                .rest
                .interpolate(start.interpolate(end, fraction), blend);
            // A whole-quaternion interpolation can add yaw even when both
            // ends face the same way. Interpolate root tilt at fixed heading
            // both between keys (including wrap) and from the rest pose.
            if index == 0 && blend > 0.0 {
                let bits = |pose: JointTransform| pose.rotation.map(f32::to_bits);
                let rest = bits(joint.rest);
                if bits(start) != rest || bits(end) != rest {
                    let tilt =
                        |pose: JointTransform| RootTilt::new(self.root_heading, pose.rotation);
                    let animated = tilt(start).interpolate(tilt(end), fraction);
                    local.rotation = tilt(joint.rest)
                        .interpolate(animated, blend)
                        .rotation(self.root_heading);
                }
            }
            let world = global
                .get(joint.parent as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY)
                * local.matrix();
            global.push(world);
            palette.push(world * Mat4::from_cols_array_2d(&joint.inverse_bind));
        }
    }

    /// Sample a cross-fade between two bound clips (`blend = 0` samples `from`, `blend = 1` samples `to`).
    #[expect(
        clippy::too_many_arguments,
        reason = "two clip cursors, blend weight and caller-owned output buffers"
    )]
    pub fn sample_clips(
        &self,
        from_clip: usize,
        from_seconds: f32,
        from_loop: bool,
        to_clip: usize,
        to_seconds: f32,
        to_loop: bool,
        blend: f32,
        global: &mut Vec<Mat4>,
        palette: &mut Vec<Mat4>,
    ) {
        let blend = blend.clamp(0.0, 1.0);
        if blend <= 0.0 {
            self.sample_clip_from_rest(from_clip, from_seconds, from_loop, 1.0, global, palette);
            return;
        }
        if blend >= 1.0 {
            self.sample_clip_from_rest(to_clip, to_seconds, to_loop, 1.0, global, palette);
            return;
        }
        global.clear();
        palette.clear();
        let joints = self.skeleton.joints();
        let clip_a = self.clips.get(from_clip).unwrap_or(&self.clips[0]);
        let clip_b = self.clips.get(to_clip).unwrap_or(&self.clips[0]);
        let (fa, na, fraca) = clip_frame_cursor(clip_a, joints.len(), from_seconds, from_loop);
        let (fb, nb, fracb) = clip_frame_cursor(clip_b, joints.len(), to_seconds, to_loop);
        let samples_a = clip_a.samples();
        let samples_b = clip_b.samples();
        for (index, joint) in joints.iter().enumerate() {
            let a0 = samples_a[fa * joints.len() + index];
            let a1 = samples_a[na * joints.len() + index];
            let b0 = samples_b[fb * joints.len() + index];
            let b1 = samples_b[nb * joints.len() + index];
            let pose_a = a0.interpolate(a1, fraca);
            let pose_b = b0.interpolate(b1, fracb);
            let mut local = pose_a.interpolate(pose_b, blend);
            if index == 0 {
                let tilt = |pose: JointTransform| RootTilt::new(self.root_heading, pose.rotation);
                let tilt_a = tilt(a0).interpolate(tilt(a1), fraca);
                let tilt_b = tilt(b0).interpolate(tilt(b1), fracb);
                local.rotation = tilt_a
                    .interpolate(tilt_b, blend)
                    .rotation(self.root_heading);
            }
            let world = global
                .get(joint.parent as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY)
                * local.matrix();
            global.push(world);
            palette.push(world * Mat4::from_cols_array_2d(&joint.inverse_bind));
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "positive phase is bounded by the stored frame count"
)]
fn clip_frame_cursor(
    clip: &Clip,
    joint_count: usize,
    seconds: f32,
    looping: bool,
) -> (usize, usize, f32) {
    let count = clip.samples().len() / joint_count;
    if count <= 1 {
        return (0, 0, 0.0);
    }
    let duration = clip.duration();
    if looping {
        let phase = (seconds.rem_euclid(duration) / duration) * count as f32;
        let frame = (phase as usize).min(count - 1);
        let fraction = (phase - frame as f32).clamp(0.0, 1.0);
        let next = (frame + 1) % count;
        (frame, next, fraction)
    } else {
        let clamped = seconds.clamp(0.0, duration);
        let phase = (clamped / duration) * (count - 1) as f32;
        let frame = (phase as usize).min(count - 1);
        let next = (frame + 1).min(count - 1);
        let fraction = (phase - frame as f32).clamp(0.0, 1.0);
        (frame, next, fraction)
    }
}
