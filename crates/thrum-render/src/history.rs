//! Explicit submitted-sample and accepted-history metadata. No global frame
//! parity, skipped draw or submission completion can manufacture valid history.

/// How a new view relates to the last submitted one. A camera cut also
/// resets temporal filters while an ordinary history reset keeps the pose.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum ViewDiscontinuity {
    #[default]
    None,
    HistoryReset,
    CameraCut,
}

impl ViewDiscontinuity {
    pub(crate) fn resets_history(self) -> bool {
        self != Self::None
    }
}

/// Use the same time the camera actually integrated, clamped exactly as
/// in pack_step. Ten slow (dark) time constants leave less than 0.005%
/// of the initial gap. Never wait for a synchronous GPU readback.
#[derive(Default)]
pub(crate) struct EyeAdaptation(f32);

impl EyeAdaptation {
    pub(crate) const LONGEST_STEP: f32 = 0.25;

    pub(crate) fn advance(&mut self, step: f32) {
        self.0 += step.clamp(0.0, Self::LONGEST_STEP);
    }

    pub(crate) fn settled(&self) -> bool {
        self.0 >= 10.0 * 1.1
    }
}

/// Stable camera identity. Extent changes may reset a camera, but two equal extents never
/// make one camera. Offscreen inspectors are distinct from the ordinary player view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RenderViewId(u64);

impl RenderViewId {
    /// The first player and the single-camera default.
    pub const PRIMARY: Self = Self(0);
    /// An offscreen inspector looking through the first player's eyes.
    /// Its other seats and monitors keep the same high bit, so even identical
    /// pictures use independent history keys and temporal scalers.
    pub const AGENT: Self = Self(1_u64 << 63);

    /// Player seat, starting at zero.
    #[must_use]
    pub const fn player(index: u8) -> Option<Self> {
        Self::PRIMARY.for_seat(index)
    }

    pub(crate) const fn for_seat(self, index: u8) -> Option<Self> {
        if index < 4 {
            Some(Self((self.0 & Self::AGENT.0) | index as u64))
        } else {
            None
        }
    }

    /// A mirror or monitor belongs to both its owner view and the declared slot.
    #[must_use]
    pub fn monitor(self, slot: u32) -> Self {
        let monitor = 4 + (self.0 & 7) * (1_u64 << 32) + u64::from(slot);
        Self((self.0 & Self::AGENT.0) | monitor)
    }

    /// The primary camera historically occupies key one.
    pub(crate) const fn history_key(self) -> u64 {
        self.0.wrapping_add(1)
    }

    /// The first seat composes and captures the complete picture in either host.
    pub(crate) const fn is_root(self) -> bool {
        self.0 & !Self::AGENT.0 == 0
    }

    /// Each seat can drive a local lighting cluster, including during inspection.
    pub(crate) const fn is_seat(self) -> bool {
        self.0 & !Self::AGENT.0 < 4
    }

    /// Inspecting a seat keeps its dressed appearance. Monitors see canonical rows.
    #[must_use]
    pub const fn audience(self) -> u8 {
        if self.is_seat() {
            1 << (self.0 & 3)
        } else {
            128
        }
    }
}

/// All epochs whose changes invalidate this bounded spatial/temporal handoff.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryKey {
    /// Stable view identity, independent of profile identity.
    pub view: u64,
    /// Effect/geometry history provider.
    pub provider: u64,
    /// Output pixel grid; render scale alone does not invalidate history.
    pub extent: [u32; 2],
    /// Device generation.
    pub device_generation: u64,
    /// Source/product semantic revision.
    pub content_epoch: u64,
    /// Selected prepared presentation profile.
    pub profile_epoch: u64,
    /// Origin convention epoch.
    pub origin_epoch: u64,
    /// Incremented on camera cut or invalid correspondence.
    pub correspondence_epoch: u64,
}

/// One immutable sample. Times belong to presentation/extraction, not host parity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Monotonic within the source epoch.
    pub serial: u64,
    /// Finite presentation seconds.
    pub time_seconds: f64,
    /// Committed endpoint identity supplied by the world producer.
    pub committed_endpoint: u64,
}

/// Tracks successful single-queue submission-order acceptance.
#[derive(Clone, Debug)]
pub struct ViewHistory {
    key: HistoryKey,
    submitted: Option<Sample>,
    accepted: Option<Sample>,
}
impl ViewHistory {
    /// Start without usable prior history.
    pub fn new(key: HistoryKey) -> Self {
        Self {
            key,
            submitted: None,
            accepted: None,
        }
    }
    /// Reset all metadata on any key change. Reprojection needs a separately
    /// documented conversion and is intentionally absent from this first profile.
    pub fn synchronize(&mut self, key: HistoryKey) {
        if self.key != key {
            *self = Self::new(key);
        }
    }
    /// Advance submitted metadata only after the executor actually submits this
    /// exact view. Reject nonfinite times, wrong epochs and stale/duplicate serials.
    pub fn submitted(&mut self, key: HistoryKey, sample: Sample) -> bool {
        if key != self.key
            || !sample.time_seconds.is_finite()
            || self
                .submitted
                .is_some_and(|old| sample.serial <= old.serial)
        {
            return false;
        }
        self.submitted = Some(sample);
        // A single queue orders this history write before its successor's read.
        // Delayed execution faults reset the entire device generation.
        self.accepted = Some(sample);
        true
    }
    /// Accept only the latest exact submitted sample. Queue completion alone
    /// must not call this: acceptance belongs to the history-producing provider.
    pub fn accept(&mut self, key: HistoryKey, sample: Sample) -> bool {
        if key != self.key || self.submitted != Some(sample) {
            return false;
        }
        self.accepted = Some(sample);
        true
    }
    /// Latest actually submitted sample; skips/failures leave it unchanged.
    pub fn last_submitted(&self) -> Option<Sample> {
        self.submitted
    }
    /// Explicitly accepted usable image/pose sample, or reset/unknown.
    pub fn accepted(&self) -> Option<Sample> {
        self.accepted
    }
}

/// What a picture was drawn from, as far as the one before it is made up from that.
#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "only MetalFX makes a picture up")
)]
pub(crate) struct Drawn<'a> {
    pub(crate) depth: &'a wgpu::TextureView,
    pub(crate) motion: &'a wgpu::TextureView,
    /// How many pixels of both were drawn.
    pub(crate) extent: [u32; 2],
    /// How near the camera sees, its view from top to bottom in degrees and how much wider than high that is.
    pub(crate) camera: Option<[f32; 3]>,
    /// The seconds since the picture before.
    pub(crate) seconds: f32,
    /// Whether that one says nothing about this one.
    pub(crate) reset: bool,
}
