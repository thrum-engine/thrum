//! Declarations and ranges for cloud quality controls.
use crate::Error;
use std::ops::RangeInclusive;
use thrum_render::contribution::{QualityInvalidation, QualityKnob, QualitySettings};

pub(super) const WEATHER: &str = "cloud weather map cadence";
pub(super) const SUN: [&str; 3] = [
    "cloud near Sun path cadence",
    "cloud middle Sun path cadence",
    "cloud far Sun path cadence",
];
pub(super) const REFRESH: &str = "cloud refresh exponent";
pub(super) const LIGHT: &str = "cloud local light samples";
pub(super) const READER: &str = "cloud heaped density reader";
pub(super) const ATTRIBUTION: &str = "cloud cost attribution";
pub(super) const LOCAL_LIGHT: &str = "cloud local light";
/// Weather seconds before the local light cache refreshes unchanged light.
pub(super) const LOCAL_LIGHT_AGE: &str = "cloud local light age";
/// Work the local light cache's steady refresh takes a frame.
pub(super) const LOCAL_LIGHT_FILL: &str = "cloud local light fill";
/// Multi-scale relief in the light of billows (0 off, 1 on).
pub(super) const BILLOW_DETAIL: &str = "cloud billow detail";
/// Ticks each reader holds when the diagnostic selection alternates them.
pub(super) const ALTERNATE_TICKS: u64 = 120;
pub(super) const SCALE: &str = "cloud layer scale";
pub(super) const STEP: &str = "cloud trace step length";
pub(super) const SUNLIGHT: &str = "cloud sunlight";
pub(super) const LENGTHEN: &str = "cloud trace step doubling";
pub(super) const CAP: &str = "cloud trace sample cap";
pub(super) const OVERLAY: &str = "cloud sky overlay cadence";
pub(super) const GROUND_BAND: &str = "cloud ground band cadence";
pub(super) const MEDIUM: &str = "cloud medium coefficients cadence";
pub(super) const PLACED: &str = "cloud placed range";

fn knob(
    name: &str,
    effect: &'static str,
    value: u32,
    range: RangeInclusive<u32>,
    invalidation: QualityInvalidation,
) -> QualityKnob {
    QualityKnob {
        name: name.into(),
        effect,
        value,
        range,
        invalidation,
        governor_steps: None,
    }
}

pub(super) fn base(coarse_levels: bool) -> Result<QualitySettings, Error> {
    let age = |name| {
        knob(
            name,
            "Maximum row age as percent of the profile",
            100,
            50..=200,
            QualityInvalidation::Age,
        )
    };
    // The formation walk is a diagnostic selection for comparison with the
    // coarse levels, never a governor step.
    let reader = coarse_levels.then(|| {
        knob(
            READER,
            "Distant heaped density: 0 coarse levels, 1 formation walk, 2 alternating every 120 ticks",
            0,
            0..=2,
            QualityInvalidation::None,
        )
    });
    // The tap path is the local light cache's diagnostic selection, never a
    // governor step.
    let local_light = coarse_levels.then(|| {
        knob(
            LOCAL_LIGHT,
            "Valley local light: 0 the local light cache, 1 the local light taps, 2 alternating every 120 ticks",
            0,
            0..=2,
            QualityInvalidation::None,
        )
    });
    // The refresh age trades the fill's steady cost against how long light
    // may lag a sky that changes without a new key. The governor leaves it alone.
    let local_light_age = coarse_levels.then(|| {
        knob(
            LOCAL_LIGHT_AGE,
            "Weather seconds before the local light cache refreshes unchanged light",
            4,
            1..=16,
            QualityInvalidation::None,
        )
    });
    // The steady refresh is the clouds' largest cost that no picture size
    // lowers. A sweep takes the cache's columns and bricks at this many a frame.
    let local_light_fill = coarse_levels.then(|| {
        knob(
            LOCAL_LIGHT_FILL,
            "Columns and bricks of local light the steady refresh fills a frame",
            crate::layer::light_cache::DEFAULT_FILL,
            32..=1024,
            QualityInvalidation::None,
        )
    });
    // The in-run cost attribution is a diagnostic too (`attribution.rs`).
    let attribution = coarse_levels.then(|| {
        knob(
            ATTRIBUTION,
            "Diagnostic: 1 switches one cloud source off at a time, 60 ticks each; 2 does so with land traced every frame; 3 removes one more of the sky march's sources every 120 ticks",
            0,
            0..=3,
            QualityInvalidation::None,
        )
    });
    let billow_detail = coarse_levels.then(|| {
        knob(
            BILLOW_DETAIL,
            "Multi-scale relief in the light of billows: 0 off, 1 on",
            1,
            0..=1,
            QualityInvalidation::None,
        )
    });
    settings(
        std::iter::once(age(WEATHER))
            .chain(SUN.map(age))
            .chain(reader)
            .chain(local_light)
            .chain(local_light_age)
            .chain(local_light_fill)
            .chain(attribution)
            .chain(billow_detail)
            .collect(),
    )
}

pub(super) fn scale(ground: bool) -> QualityKnob {
    let (effect, range) = if ground {
        (
            "Ground traces a stop for each scene render pixel",
            100..=100,
        )
    } else {
        ("Percent of prepared layer width and height", 50..=100)
    };
    knob(
        SCALE,
        effect,
        100,
        range,
        QualityInvalidation::EffectHistory,
    )
}

pub(super) fn sky(profile: crate::SkyProfile, ground: bool) -> [QualityKnob; 8] {
    let reset = QualityInvalidation::EffectHistory;
    [
        knob(
            REFRESH,
            "Refresh every cloud texel within 4^value frames",
            profile.refresh_stride.trailing_zeros(),
            0..=2,
            reset,
        ),
        knob(
            LIGHT,
            "Samples used for each cloud local light",
            profile.light_samples,
            0..=3,
            reset,
        ),
        scale(ground),
        knob(
            STEP,
            "Minimum march step as percent of the profile",
            100,
            50..=200,
            reset,
        ),
        knob(
            CAP,
            "Maximum samples per visible ray",
            crate::layer::MAX_TRACE_SAMPLES,
            256..=1024,
            reset,
        ),
        knob(
            LENGTHEN,
            "Samples after which a long ray's step has doubled; 0 keeps the step",
            0,
            0..=64,
            reset,
        ),
        knob(
            SUNLIGHT,
            "Percent of the usual sunlight that lit clouds return by day",
            100,
            50..=400,
            reset,
        ),
        knob(
            OVERLAY,
            "Submissions per full refresh of the sky overlay",
            crate::layer::DEFAULT_OVERLAY_SLICES,
            1..=16,
            QualityInvalidation::Age,
        ),
    ]
}

pub(super) fn ground_cadence() -> [QualityKnob; 2] {
    let cadence = |name, max| {
        knob(
            name,
            "Maximum submissions between whole-output refreshes",
            1,
            1..=max,
            QualityInvalidation::Age,
        )
    };
    [cadence(GROUND_BAND, 4), cadence(MEDIUM, 2)]
}

pub(super) fn placed() -> QualityKnob {
    knob(
        PLACED,
        "Percent of the authored placed range",
        100,
        25..=100,
        QualityInvalidation::EffectHistory,
    )
}

pub(super) fn settings(knobs: Vec<QualityKnob>) -> Result<QualitySettings, Error> {
    QualitySettings::new(knobs).map_err(|_| Error::Unsupported("cloud quality declaration"))
}
