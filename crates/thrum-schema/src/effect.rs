//! Shared source and catalog contracts for plane and volume particle effects.
use crate::{Diagnostic, at, at_offset, distance};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};
mod deep;

const FIELDS: &[&str] = &[
    "sprite",
    "count",
    "rate",
    "from",
    "life",
    "speed",
    "direction",
    "spread",
    "spin",
    "gravity",
    "drag",
    "size",
    "color",
    "glow",
    "unlit",
    "layer",
    "follows",
];

/// Whether this file is named as an authored particle effect.
pub fn is_effect(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".effect.ron"))
}

/// Diagnose an effect whose file name would hide it from the catalog.
pub fn misnamed(root: &Path, path: &Path, text: &str) -> Option<Diagnostic> {
    let word = deep::first_word(text);
    let among_effects = || {
        let folder = path.strip_prefix(root).ok().and_then(Path::parent);
        folder.is_some_and(|folder| folder.starts_with("effects"))
    };
    if word != "Effect3d" && !(word == "Effect" && among_effects()) {
        return None;
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = name.split('.').next().unwrap_or_default();
    Some(at_offset(
        path,
        text,
        0,
        "this file holds an effect, and an effect is found by a name that ends in .effect.ron"
            .to_owned(),
        Some(format!("Name it {name}.effect.ron.")),
    ))
}

/// A stable asset name relative to the project root.
pub fn logical_name(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    let stripped = relative.strip_suffix(".effect.ron")?;
    Some(stripped.replace(std::path::MAIN_SEPARATOR, "/"))
}

/// A catalog entry for an authored particle effect.
#[derive(Deserialize, Serialize)]
pub struct EffectRecord {
    /// Asset name relative to the project root.
    pub effect: String,
    /// Normalized effect data.
    pub spec: EffectSpec,
}

/// The named artwork from the project's validated sheets.
#[derive(Default)]
pub struct Names {
    frames: BTreeSet<String>,
    clips: BTreeSet<String>,
}

impl Names {
    /// Add one sheet before resolving references to its artwork.
    pub fn add_sheet<'a>(
        &mut self,
        name: &str,
        frames: &[String],
        clips: impl Iterator<Item = &'a String>,
    ) {
        self.frames
            .extend(frames.iter().map(|frame| format!("{name}/{frame}")));
        self.clips
            .extend(clips.map(|clip| format!("{name}/{clip}")));
    }

    /// Parse either kind of effect, validate it, and put the keys in time order.
    ///
    /// # Errors
    /// Invalid RON, a field outside its domain or a missing frame or clip.
    pub fn load(&self, path: &Path, text: &str) -> Result<EffectSpec, Diagnostic> {
        let effect = parse_effect(path, text)?;
        validate(path, text, effect, &self.frames, &self.clips)
    }
}

/// Endpoints of an authored scalar or pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Range {
    /// Lower inclusive endpoint.
    pub min: f32,
    /// Upper inclusive endpoint.
    pub max: f32,
}

/// Art resolved against a named frame or clip.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum EffectSprite {
    /// A single frame on a sheet.
    Frame(String),
    /// Choose among these frames at birth.
    Frames(Vec<String>),
    /// Play a sequence during the particle lifetime.
    Clip(String),
}

/// Where particles start on a plane.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub enum EmitFrom {
    /// The origin.
    #[default]
    Point,
    /// A circle of this radius.
    Circle(f32),
    /// A rectangle of this width and height.
    Rect(f32, f32),
    /// The segment between two endpoints.
    Line((f32, f32), (f32, f32)),
}

/// Normalized catalog value for either kind of effect.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EffectSpec {
    /// Source art, if supplied.
    #[serde(default)]
    pub sprite: Option<EffectSprite>,
    /// Particles per burst.
    #[serde(default)]
    pub count: u32,
    /// Particles per second of continuous emission.
    #[serde(default)]
    pub rate: f32,
    /// Region of emission for 2D effects.
    #[serde(default)]
    pub from: EmitFrom,
    /// Lifetime in seconds.
    #[serde(default = "default_life")]
    pub life: Range,
    /// Launch speed.
    #[serde(default)]
    pub speed: Range,
    /// Initial direction in radians.
    #[serde(default)]
    pub direction: Range,
    /// Variation around the initial direction.
    #[serde(default)]
    pub spread: Range,
    /// Angular speed.
    #[serde(default)]
    pub spin: Range,
    /// Acceleration along the two axes.
    #[serde(default)]
    pub gravity: (f32, f32),
    /// Rate of velocity decay.
    #[serde(default)]
    pub drag: f32,
    /// Size keys over normalized lifetime.
    #[serde(default = "default_size")]
    pub size: Vec<(f32, f32)>,
    /// RGBA keys over normalized lifetime.
    #[serde(default = "default_color")]
    pub color: Vec<(f32, (f32, f32, f32, f32))>,
    /// Emission in multiples of paper white.
    #[serde(default)]
    pub glow: f32,
    /// Ignore scene illumination.
    #[serde(default)]
    pub unlit: bool,
    /// 2D compositing layer.
    #[serde(default = "default_layer")]
    pub layer: i32,
    /// Move with the source after birth.
    #[serde(default)]
    pub follows: bool,
    /// What only an `Effect3d` file says. Without it this is a 2D effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deep: Option<DeepSpec>,
}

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

fn default_life() -> Range {
    Range {
        min: 0.25,
        max: 0.25,
    }
}

fn default_size() -> Vec<(f32, f32)> {
    vec![(0.0, 0.15), (1.0, 0.15)]
}

fn default_color() -> Vec<(f32, (f32, f32, f32, f32))> {
    vec![(0.0, (1.0, 1.0, 1.0, 1.0))]
}

fn default_layer() -> i32 {
    2
}

#[derive(Deserialize)]
#[serde(rename = "Effect", deny_unknown_fields)]
struct RonEffect {
    #[serde(default, deserialize_with = "present")]
    sprite: Option<EffectSprite>,
    #[serde(default)]
    count: u32,
    #[serde(default)]
    rate: f32,
    #[serde(default)]
    from: EmitFrom,
    #[serde(default = "default_life_ron")]
    life: RonRange,
    #[serde(default)]
    speed: RonRange,
    #[serde(default)]
    direction: RonRange,
    #[serde(default)]
    spread: RonRange,
    #[serde(default)]
    spin: RonRange,
    #[serde(default)]
    gravity: (f32, f32),
    #[serde(default)]
    drag: f32,
    #[serde(default = "default_size")]
    size: Vec<(f32, f32)>,
    #[serde(default = "default_color")]
    color: Vec<(f32, (f32, f32, f32, f32))>,
    #[serde(default)]
    glow: f32,
    #[serde(default)]
    unlit: bool,
    #[serde(default = "default_layer")]
    layer: i32,
    #[serde(default)]
    follows: bool,
}

#[derive(Default)]
struct RonRange(Range);

impl<'de> Deserialize<'de> for RonRange {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = RonRange;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a number or (min, max) tuple")
            }
            fn visit_f32<E: serde::de::Error>(self, v: f32) -> Result<Self::Value, E> {
                Ok(RonRange(Range { min: v, max: v }))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                #[expect(clippy::cast_possible_truncation, reason = "RON range scalar")]
                let v = v as f32;
                Ok(RonRange(Range { min: v, max: v }))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                #[expect(clippy::cast_precision_loss, reason = "RON range scalar")]
                let v = v as f32;
                Ok(RonRange(Range { min: v, max: v }))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                #[expect(clippy::cast_precision_loss, reason = "RON range scalar")]
                let v = v as f32;
                Ok(RonRange(Range { min: v, max: v }))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let min: f32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let max: f32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::invalid_length(3, &self));
                }
                Ok(RonRange(Range { min, max }))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn default_life_ron() -> RonRange {
    RonRange(default_life())
}

impl From<RonEffect> for EffectSpec {
    fn from(value: RonEffect) -> Self {
        Self {
            sprite: value.sprite,
            count: value.count,
            rate: value.rate,
            from: value.from,
            life: value.life.0,
            speed: value.speed.0,
            direction: value.direction.0,
            spread: value.spread.0,
            spin: value.spin.0,
            gravity: value.gravity,
            drag: value.drag,
            size: value.size,
            color: value.color,
            glow: value.glow,
            unlit: value.unlit,
            layer: value.layer,
            follows: value.follows,
            deep: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "Effect3d", deny_unknown_fields)]
struct RonEffect3d {
    #[serde(default, deserialize_with = "present")]
    sprite: Option<EffectSprite>,
    #[serde(default)]
    look: Look3d,
    #[serde(default)]
    count: u32,
    #[serde(default)]
    rate: f32,
    #[serde(default)]
    from: EmitFrom3d,
    #[serde(default = "default_life_ron")]
    life: RonRange,
    #[serde(default)]
    speed: RonRange,
    #[serde(default, deserialize_with = "present")]
    cone: Option<f32>,
    #[serde(default)]
    spin: RonRange,
    #[serde(default)]
    gravity: (f32, f32, f32),
    #[serde(default)]
    drag: f32,
    #[serde(default = "default_size")]
    size: Vec<(f32, f32)>,
    #[serde(default)]
    stretch: f32,
    #[serde(default)]
    flat: bool,
    #[serde(default = "default_color")]
    color: Vec<(f32, (f32, f32, f32, f32))>,
    #[serde(default, deserialize_with = "present")]
    glow: Option<f32>,
    #[serde(default)]
    follows: bool,
}

impl From<RonEffect3d> for EffectSpec {
    fn from(value: RonEffect3d) -> Self {
        Self {
            sprite: value.sprite,
            count: value.count,
            rate: value.rate,
            life: value.life.0,
            speed: value.speed.0,
            spin: value.spin.0,
            drag: value.drag,
            size: value.size,
            color: value.color,
            follows: value.follows,
            deep: Some(DeepSpec {
                look: value.look,
                from: value.from,
                cone: value.cone,
                gravity: value.gravity,
                stretch: value.stretch,
                flat: value.flat,
                glow: value.glow,
            }),
            ..Self::default()
        }
    }
}

impl Default for EffectSpec {
    fn default() -> Self {
        Self {
            sprite: None,
            count: 0,
            rate: 0.0,
            from: EmitFrom::default(),
            life: default_life(),
            speed: Range::default(),
            direction: Range::default(),
            spread: Range::default(),
            spin: Range::default(),
            gravity: (0.0, 0.0),
            drag: 0.0,
            size: default_size(),
            color: default_color(),
            glow: 0.0,
            unlit: false,
            layer: default_layer(),
            follows: false,
            deep: None,
        }
    }
}

impl EffectSpec {
    /// Interpolated size at a fraction of the lifetime.
    pub fn sample_size(&self, u: f32) -> f32 {
        let keys = &self.size;
        if keys.is_empty() {
            return 0.15;
        }
        if u <= keys[0].0 {
            return keys[0].1;
        }
        for pair in keys.windows(2) {
            let (t0, v0) = pair[0];
            let (t1, v1) = pair[1];
            if u <= t1 {
                let span = t1 - t0;
                if span <= 1e-9 {
                    return v1;
                }
                let f = ((u - t0) / span).clamp(0.0, 1.0);
                return v0 + (v1 - v0) * f;
            }
        }
        keys[keys.len() - 1].1
    }

    /// Interpolated color at a fraction of the lifetime.
    pub fn sample_color(&self, u: f32) -> [f32; 4] {
        let keys = &self.color;
        if keys.is_empty() {
            return [1.0; 4];
        }
        if u <= keys[0].0 {
            let (r, g, b, a) = keys[0].1;
            return [r, g, b, a];
        }
        for pair in keys.windows(2) {
            let (t0, c0) = pair[0];
            let (t1, c1) = pair[1];
            if u <= t1 {
                let span = t1 - t0;
                if span <= 1e-9 {
                    return [c1.0, c1.1, c1.2, c1.3];
                }
                let f = ((u - t0) / span).clamp(0.0, 1.0);
                return [
                    c0.0 + (c1.0 - c0.0) * f,
                    c0.1 + (c1.1 - c0.1) * f,
                    c0.2 + (c1.2 - c0.2) * f,
                    c0.3 + (c1.3 - c0.3) * f,
                ];
            }
        }
        let (r, g, b, a) = keys[keys.len() - 1].1;
        [r, g, b, a]
    }
}
fn field_offset(text: &str, field: &str) -> usize {
    let needle = format!("{field}:");
    text.find(&needle).or_else(|| text.find(field)).unwrap_or(0)
}

fn field_error(
    path: &Path,
    text: &str,
    field: &str,
    message: String,
    suggested_fix: Option<String>,
) -> Diagnostic {
    at_offset(
        path,
        text,
        field_offset(text, field),
        message,
        suggested_fix,
    )
}

fn nearest<'a>(needle: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    candidates
        .into_iter()
        .min_by_key(|candidate| distance(needle, candidate))
        .map(str::to_owned)
}

fn nearest_in_sheet(needle: &str, candidates: &BTreeSet<String>) -> Option<String> {
    if let Some((sheet, _)) = needle.rsplit_once('/') {
        let prefix = format!("{sheet}/");
        let same_sheet: Vec<&str> = candidates
            .iter()
            .filter(|name| name.starts_with(&prefix))
            .map(String::as_str)
            .collect();
        if !same_sheet.is_empty() {
            return nearest(needle, same_sheet);
        }
    }
    nearest(needle, candidates.iter().map(String::as_str))
}

fn parse_effect(path: &Path, text: &str) -> Result<EffectSpec, Diagnostic> {
    let deep = deep::is_deep(text);
    let fields = if deep { deep::FIELDS } else { FIELDS };
    let parsed = if deep {
        ron::from_str::<RonEffect3d>(text).map(EffectSpec::from)
    } else {
        ron::from_str::<RonEffect>(text).map(EffectSpec::from)
    };
    parsed.map_err(|error: ron::error::SpannedError| {
        let suggested_fix = match &error.code {
            ron::error::Error::NoSuchStructField { found, .. } => {
                nearest(found, fields.iter().copied())
            }
            _ => None,
        };
        let message = match &error.code {
            ron::error::Error::NoSuchStructField { found, .. } => {
                if let Some(fix) = &suggested_fix {
                    format!("unknown field `{found}` (did you mean `{fix}`?)")
                } else {
                    format!("unknown field `{found}`")
                }
            }
            _ => error.code.to_string(),
        };
        Diagnostic {
            code: "T0610",
            file: path.display().to_string(),
            line: error.span.start.line,
            column: error.span.start.col,
            message,
            suggested_fix,
        }
    })
}

fn validate_range(
    path: &Path,
    text: &str,
    field: &str,
    range: Range,
    min_bound: Option<(f32, bool)>,
) -> Result<(), Diagnostic> {
    if !range.min.is_finite() || !range.max.is_finite() {
        return Err(field_error(
            path,
            text,
            field,
            format!("field `{field}` must have finite range ends"),
            None,
        ));
    }
    if range.min > range.max {
        return Err(field_error(
            path,
            text,
            field,
            format!(
                "field `{field}` has reversed range ends ({} > {})",
                range.min, range.max
            ),
            None,
        ));
    }
    if let Some((bound, strict)) = min_bound {
        let bad = if strict {
            range.min <= bound
        } else {
            range.min < bound
        };
        if bad {
            return Err(field_error(
                path,
                text,
                field,
                format!(
                    "field `{field}` must be {} {bound}",
                    if strict { "greater than" } else { "at least" }
                ),
                None,
            ));
        }
    }
    Ok(())
}

fn validate(
    path: &Path,
    text: &str,
    mut effect: EffectSpec,
    known_frames: &BTreeSet<String>,
    known_clips: &BTreeSet<String>,
) -> Result<EffectSpec, Diagnostic> {
    if let Some(deep) = &effect.deep {
        deep.validate(path, text)?;
    }
    if !effect.rate.is_finite() || effect.rate < 0.0 {
        return Err(field_error(
            path,
            text,
            "rate",
            "field `rate` must be finite and nonnegative".into(),
            None,
        ));
    }
    match effect.from {
        EmitFrom::Point => {}
        EmitFrom::Circle(radius) => {
            if !radius.is_finite() || radius < 0.0 {
                return Err(field_error(
                    path,
                    text,
                    "from",
                    "field `from` Circle radius must be finite and nonnegative".into(),
                    None,
                ));
            }
        }
        EmitFrom::Rect(width, height) => {
            if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
                return Err(field_error(
                    path,
                    text,
                    "from",
                    "field `from` Rect dimensions must be finite and nonnegative".into(),
                    None,
                ));
            }
        }
        EmitFrom::Line((x0, y0), (x1, y1)) => {
            if ![x0, y0, x1, y1].into_iter().all(f32::is_finite) {
                return Err(field_error(
                    path,
                    text,
                    "from",
                    "field `from` Line endpoints must be finite".into(),
                    None,
                ));
            }
        }
    }
    validate_range(path, text, "life", effect.life, Some((0.0, true)))?;
    validate_range(path, text, "speed", effect.speed, Some((0.0, false)))?;
    validate_range(path, text, "direction", effect.direction, None)?;
    validate_range(path, text, "spread", effect.spread, None)?;
    validate_range(path, text, "spin", effect.spin, None)?;

    if !effect.gravity.0.is_finite() || !effect.gravity.1.is_finite() {
        return Err(field_error(
            path,
            text,
            "gravity",
            "field `gravity` must be finite".into(),
            None,
        ));
    }
    if !effect.drag.is_finite() || effect.drag < 0.0 {
        return Err(field_error(
            path,
            text,
            "drag",
            "field `drag` must be finite and nonnegative".into(),
            None,
        ));
    }
    if !effect.glow.is_finite() || !(0.0..=1.0).contains(&effect.glow) {
        return Err(field_error(
            path,
            text,
            "glow",
            "field `glow` must be between 0 and 1".into(),
            None,
        ));
    }

    if effect.size.is_empty() {
        return Err(field_error(
            path,
            text,
            "size",
            "field `size` must have at least one key".into(),
            None,
        ));
    }
    for &(t, value) in &effect.size {
        if !t.is_finite() || !(0.0..=1.0).contains(&t) {
            return Err(field_error(
                path,
                text,
                "size",
                format!("field `size` key time {t} is outside a life of 0 to 1"),
                None,
            ));
        }
        if !value.is_finite() || value < 0.0 {
            return Err(field_error(
                path,
                text,
                "size",
                format!("field `size` value {value} must be finite and nonnegative"),
                None,
            ));
        }
    }
    effect
        .size
        .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    if effect.color.is_empty() {
        return Err(field_error(
            path,
            text,
            "color",
            "field `color` must have at least one key".into(),
            None,
        ));
    }
    for &(t, (r, g, b, a)) in &effect.color {
        if !t.is_finite() || !(0.0..=1.0).contains(&t) {
            return Err(field_error(
                path,
                text,
                "color",
                format!("field `color` key time {t} is outside a life of 0 to 1"),
                None,
            ));
        }
        if ![r, g, b, a].into_iter().all(f32::is_finite) {
            return Err(field_error(
                path,
                text,
                "color",
                "field `color` channels must be finite".into(),
                None,
            ));
        }
    }
    effect
        .color
        .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    if let Some(sprite) = &effect.sprite {
        match sprite {
            EffectSprite::Frame(name) => {
                if !known_frames.contains(name) {
                    let fix = nearest_in_sheet(name, known_frames);
                    return Err(at(
                        path,
                        text,
                        name,
                        format!("field `sprite` names missing frame {name:?}"),
                        fix,
                    ));
                }
            }
            EffectSprite::Frames(names) => {
                if names.is_empty() {
                    return Err(field_error(
                        path,
                        text,
                        "sprite",
                        "field `sprite` Frames list must not be empty".into(),
                        None,
                    ));
                }
                for name in names {
                    if !known_frames.contains(name) {
                        let fix = nearest_in_sheet(name, known_frames);
                        return Err(at(
                            path,
                            text,
                            name,
                            format!("field `sprite` names missing frame {name:?}"),
                            fix,
                        ));
                    }
                }
            }
            EffectSprite::Clip(name) => {
                if !known_clips.contains(name) {
                    let fix = nearest_in_sheet(name, known_clips);
                    return Err(at(
                        path,
                        text,
                        name,
                        format!("field `sprite` names missing clip {name:?}"),
                        fix,
                    ));
                }
            }
        }
    }

    Ok(effect)
}
