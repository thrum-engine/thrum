//! Identities of individual passes within a feature. Graph builders and recorders
//! share the discriminants, diagnostic labels and pipeline indices.

/// Maximum halving mip levels in the bloom pyramid.
pub(crate) const MAX_MIPS: usize = 8;

/// One pass of the bloom stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum BloomStage {
    /// 13-tap downsample into mip `level` (`0..MAX_MIPS`). Level 0 reads the full picture and
    /// limits each texel's light first.
    Downsample(u32),
    /// 9-tap tent upsample of the sum so far from `level + 1`, added to `level`.
    Upsample(u32),
}

const DOWNSAMPLE_NAMES: [&str; MAX_MIPS] = [
    "camera bloom downsample 0",
    "camera bloom downsample 1",
    "camera bloom downsample 2",
    "camera bloom downsample 3",
    "camera bloom downsample 4",
    "camera bloom downsample 5",
    "camera bloom downsample 6",
    "camera bloom downsample 7",
];

const UPSAMPLE_NAMES: [&str; MAX_MIPS - 1] = [
    "camera bloom upsample 0",
    "camera bloom upsample 1",
    "camera bloom upsample 2",
    "camera bloom upsample 3",
    "camera bloom upsample 4",
    "camera bloom upsample 5",
    "camera bloom upsample 6",
];

impl BloomStage {
    /// Stable diagnostic and GPU-timing pass name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Downsample(level) => DOWNSAMPLE_NAMES[level as usize],
            Self::Upsample(level) => UPSAMPLE_NAMES[level as usize],
        }
    }

    /// Pipeline role slot within `PipelineRole::CameraBloom`.
    pub(crate) const fn slot(self) -> u32 {
        match self {
            Self::Downsample(0) => 2,
            Self::Downsample(_) => 0,
            Self::Upsample(_) => 1,
        }
    }
}

/// Named compute passes for the probe volume.
pub(crate) const GENERATE_PASS: &str = "probe volume generate";
/// Named GPU pass for probe-volume ray tracing.
const TRACE_PASS: &str = "probe volume ray trace";
pub(crate) const BLEND_PASS: &str = "probe volume blend";
pub(crate) const WRITE_PASS: &str = "probe volume write";
const FILL_PASS: &str = "probe volume fill";

/// Compute stage inside the scene frame graph.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum ProbeVolumeStage {
    Generate,
    Trace,
    Blend,
    Write,
    /// The steps of a fill, in place of the picture's own. In most pictures there are none.
    Fill,
}

impl ProbeVolumeStage {
    pub(crate) const fn slot(self) -> u32 {
        match self {
            Self::Generate => 0,
            Self::Trace => 1,
            Self::Blend => 2,
            Self::Write => 3,
            Self::Fill => 4,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Generate => GENERATE_PASS,
            Self::Trace => TRACE_PASS,
            Self::Blend => BLEND_PASS,
            Self::Write => WRITE_PASS,
            Self::Fill => FILL_PASS,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum ScreenOcclusionStage {
    Depth,
    Mip(u32),
    Gather,
    Resolve,
    /// LIGHTING's filter, which settles the bounce and the occlusion in one pass.
    BounceResolve,
}

impl ScreenOcclusionStage {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Depth => "screen-space occlusion depth",
            Self::Mip(1) => "screen-space occlusion depth mip 1",
            Self::Mip(_) => "screen-space occlusion depth mip 2",
            Self::Gather => "screen-space occlusion gather",
            Self::Resolve => "screen-space occlusion resolve",
            Self::BounceResolve => "screen-space bounce resolve",
        }
    }

    pub(crate) const fn slot(self) -> u32 {
        match self {
            Self::Depth => 0,
            Self::Mip(_) => 1,
            Self::Gather => 2,
            Self::Resolve => 3,
            Self::BounceResolve => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum AmbientStage {
    Trace,
    Filter,
}

impl AmbientStage {
    pub(crate) const ALL: [Self; 2] = [Self::Trace, Self::Filter];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Trace => "traced ambient visibility",
            Self::Filter => "traced ambient visibility filter",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum SoftSunStage {
    Trace,
    Reduce,
    Accumulate,
    Filter,
}

impl SoftSunStage {
    pub(crate) const ALL: [Self; 4] = [Self::Trace, Self::Reduce, Self::Accumulate, Self::Filter];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Trace => "traced Sun visibility trace",
            Self::Reduce => "traced Sun visibility neighbourhood",
            Self::Accumulate => "traced Sun visibility accumulation",
            Self::Filter => "traced Sun visibility filter",
        }
    }
}

pub(crate) const COMBINED_TRACE: &str = "traced Sun and ambient visibility trace";

/// Pass name for the frame-keeping copy of colour, depth and storage scale.
pub(crate) const COPY_PASS: &str = "screen-space reflection frame copy";
