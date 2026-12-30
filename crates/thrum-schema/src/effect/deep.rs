//! Fields and checks specific to volumetric effects.
use crate::{Diagnostic, field_error};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(super) const FIELDS: &[&str] = &[
    "sprite", "look", "count", "rate", "from", "life", "speed", "cone", "spin", "gravity", "drag",
    "size", "stretch", "flat", "color", "glow", "follows",
];

/// What a particle of an `Effect3d` file with no sprite is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Look3d {
    /// A small round mark.
    #[default]
    Dot,
    /// A soft puff of smoke.
    Puff,
    /// A luminous flame.
    Flame,
}

/// Where particles start in 3D.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub enum EmitFrom3d {
    /// The origin.
    #[default]
    Point,
    /// A sphere of this radius.
    Sphere(f32),
    /// A disc of this radius.
    Disc(f32),
}

/// The part of an `Effect3d` file that a 2D effect says in another way or not at all.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DeepSpec {
    /// Shape used without a sprite.
    #[serde(default)]
    pub look: Look3d,
    /// Region of emission.
    #[serde(default)]
    pub from: EmitFrom3d,
    /// Degrees from side to side, or every direction.
    #[serde(default)]
    pub cone: Option<f32>,
    /// World acceleration along the three axes.
    #[serde(default)]
    pub gravity: (f32, f32, f32),
    /// Seconds of flight that one streak is long.
    #[serde(default)]
    pub stretch: f32,
    /// Whether the mark lies on the ground.
    #[serde(default)]
    pub flat: bool,
    /// In times the brightness of white paper in the same picture.
    #[serde(default)]
    pub glow: Option<f32>,
}

/// How bright a flame is unless its file says.
const FLAME: f32 = 3.0;

impl DeepSpec {
    /// Emission in multiples of paper white, including the default for a flame.
    pub fn glow(&self) -> f32 {
        let own = if self.look == Look3d::Flame {
            FLAME
        } else {
            0.0
        };
        self.glow.unwrap_or(own)
    }
}

impl DeepSpec {
    pub(super) fn validate(&self, path: &Path, text: &str) -> Result<(), Diagnostic> {
        let held = |field: &str, good: bool, must: &str| {
            let message = || format!("field `{field}` must be {must}");
            good.then_some(())
                .ok_or_else(|| field_error(path, text, field, message(), None))
        };
        let size = |value: f32| value.is_finite() && value >= 0.0;
        let (EmitFrom3d::Sphere(radius) | EmitFrom3d::Disc(radius)) = self.from else {
            return self.rest(&held);
        };
        held(
            "from",
            size(radius),
            "a radius that is finite and nonnegative",
        )?;
        self.rest(&held)
    }

    fn rest(
        &self,
        held: &dyn Fn(&str, bool, &str) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let (x, y, z) = self.gravity;
        let size = |value: f32| value.is_finite() && value >= 0.0;
        held(
            "cone",
            self.cone.is_none_or(|cone| (0.0..=360.0).contains(&cone)),
            "from 0 to 360 degrees",
        )?;
        held(
            "gravity",
            [x, y, z].into_iter().all(f32::is_finite),
            "finite",
        )?;
        held("stretch", size(self.stretch), "finite and nonnegative")?;
        held("glow", self.glow.is_none_or(size), "finite and nonnegative")?;
        held(
            "flat",
            !(self.flat && self.stretch > 0.0),
            "false for an effect with `stretch`, whose streaks lie along their way",
        )
    }
}
