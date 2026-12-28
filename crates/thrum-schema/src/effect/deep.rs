//! Checks specific to volumetric effects.
use super::{DeepSpec, Diagnostic, EmitFrom3d, field_error};
use std::path::Path;

pub(super) const FIELDS: &[&str] = &[
    "sprite", "look", "count", "rate", "from", "life", "speed", "cone", "spin", "gravity", "drag",
    "size", "stretch", "flat", "color", "glow", "follows",
];

/// Whether an effect file is an `Effect3d`.
pub(super) fn is_deep(text: &str) -> bool {
    first_word(text) == "Effect3d"
}

/// The first word of a file that is no comment.
pub(super) fn first_word(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        rest = if let Some(line) = rest.strip_prefix("//") {
            line.split_once('\n').map_or("", |(_, rest)| rest)
        } else if let Some(block) = rest.strip_prefix("/*") {
            block.split_once("*/").map_or("", |(_, rest)| rest)
        } else {
            let end = rest.find(|letter: char| !letter.is_alphanumeric());
            return &rest[..end.unwrap_or(rest.len())];
        }
        .trim_start();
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
