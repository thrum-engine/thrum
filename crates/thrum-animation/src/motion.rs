//! Committed choices and transforms carried from the rules to the animation.

use glam::{Mat4, Quat, Vec3};

/// A name a rule writes for a body, as a rig names its stances and activities. It is compared
/// by a hash of the name, so it is a small copyable value a tick can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Label(u64);

impl Label {
    /// The label of `name`.
    #[must_use]
    pub const fn new(name: &str) -> Self {
        // FNV-1a, 64 bits.
        let bytes = name.as_bytes();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut i = 0;
        while i < bytes.len() {
            hash ^= bytes[i] as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        Self(hash)
    }
}

/// What holds a body up on a tick (ANIMATION mechanism 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Support {
    /// It stands or travels on the ground.
    #[default]
    Ground,
    /// It is in the air.
    Air,
    /// A rule says it neither stands nor flies: a bird on a perch, a character on a ladder or
    /// carried.
    Held,
}

/// An entity's committed transform as one published tick gave it, with what the game chose for
/// the body on that tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Published {
    /// World position of the entity's origin.
    pub position: Vec3,
    /// Heading about world up, in radians. Zero faces the skeleton's rest forward.
    pub yaw: f32,
    /// How much further it is still turning, in radians, to face the way it is told to. A body goes
    /// forwards or backwards by the way it is told to face, and not by how far round it is.
    pub turning: f32,
    /// What the entity watches, in world space, if anything: its look target.
    pub look: Option<Vec3>,
    /// What the body is doing, if anything: its activity.
    pub activity: Option<Label>,
    /// The body's stance, if any: it chooses the locomotion set whose gaits play.
    pub stance: Option<Label>,
    /// What holds the body up.
    pub support: Support,
}

impl Published {
    /// A transform at `position` facing `yaw`.
    #[must_use]
    pub const fn new(position: Vec3, yaw: f32) -> Self {
        Self {
            position,
            yaw,
            turning: 0.0,
            look: None,
            activity: None,
            stance: None,
            support: Support::Ground,
        }
    }

    /// The same transform, doing `activity`.
    #[must_use]
    pub const fn doing(mut self, activity: Option<Label>) -> Self {
        self.activity = activity;
        self
    }

    /// The same transform, in `stance`.
    #[must_use]
    pub const fn in_stance(mut self, stance: Option<Label>) -> Self {
        self.stance = stance;
        self
    }

    /// The same transform, held up by `support`.
    #[must_use]
    pub const fn supported(mut self, support: Support) -> Self {
        self.support = support;
        self
    }

    /// The same transform, still turning `rest` radians further.
    #[must_use]
    pub const fn turning(mut self, rest: f32) -> Self {
        self.turning = rest;
        self
    }

    /// The same transform, watching `target`.
    #[must_use]
    pub const fn looking_at(mut self, target: Option<Vec3>) -> Self {
        self.look = target;
        self
    }

    /// A transform at `position`, given as an array, facing `yaw`.
    #[must_use]
    pub const fn at(position: [f32; 3], yaw: f32) -> Self {
        Self::new(Vec3::from_array(position), yaw)
    }

    /// The transform the entity is drawn with, on a placement whose own transform is `base`.
    /// It matches the skinned draw's model: base translation plus position, then yaw about the
    /// placement origin, then the base's rotation and scale.
    #[must_use]
    pub fn world(self, base: Mat4) -> Mat4 {
        let mut linear = base;
        let origin = linear.w_axis.truncate();
        linear.w_axis = glam::Vec4::W;
        Mat4::from_translation(origin + self.position) * Mat4::from_quat(self.rotation()) * linear
    }

    /// The heading as a rotation about world up.
    #[must_use]
    pub fn rotation(self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    /// Interpolate published motion for view selection before posing the body.
    #[must_use]
    pub fn lerp(self, to: Self, alpha: f32) -> Self {
        Self {
            position: self.position.lerp(to.position, alpha),
            yaw: self.yaw + wrap(to.yaw - self.yaw) * alpha,
            ..to
        }
    }
}

/// An angle wrapped to `[-pi, pi)`.
pub(crate) fn wrap(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}
