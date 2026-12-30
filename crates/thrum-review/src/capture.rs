//! One submission, the view that produced it and the picture it may have left.
//! Sequences, take manifests and comparisons all refer to the same captured frames.

use std::fmt;

use serde::{Deserialize, Serialize};
use thrum_asset::ContentHash;

use crate::identity::ContentIdentity;

/// The three kinds of capture, which are never shown as one another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// Selected paused checkpoints. Never continuous motion.
    #[default]
    Sampled,
    /// One paused frame for every committed tick of a span, in simulated time.
    Fixed,
    /// Submitted frames of a world running on its clock, in elapsed host or browser time.
    Realtime,
}

impl CaptureMode {
    /// Stable name used in manifests, tool replies and error messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sampled => "sampled",
            Self::Fixed => "fixed",
            Self::Realtime => "realtime",
        }
    }
}

impl fmt::Display for CaptureMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The view a submission was drawn with, so two pictures can be known to frame the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum CameraDescriptor {
    /// A 2D view.
    #[serde(rename = "2d")]
    Flat {
        /// World point at the middle of the view.
        centre: [f64; 2],
        /// Pixels one world unit covers.
        pixels_per_unit: f64,
    },
    /// A 3D view.
    #[serde(rename = "3d")]
    Solid {
        /// Where the camera is.
        eye: [f64; 3],
        /// The way it looks.
        forward: [f64; 3],
        /// The way that is up in the picture.
        up: [f64; 3],
        /// Its vertical field of view, in degrees.
        fov: f64,
    },
}

/// `T2-CAPTURE` submission identity for one captured frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRef {
    /// Capture session identifier from `T2-CAPTURE`.
    pub session: u64,
    /// Submission order within `session`.
    pub submission: u64,
    /// Device generation that produced the submission.
    pub device_generation: u64,
    /// World epoch identifier reported by the submission.
    pub world_epoch: String,
    /// Replay branch the submission drew. It goes up at each rewind, so it separates two
    /// submissions of one tick on different branches.
    pub timeline: u64,
}

/// Content-addressed reference to a picture blob stored separately from the take's frame record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureRef {
    /// BLAKE3-256 hash of the picture bytes in the store's `pictures/` directory.
    pub hash: ContentHash,
    /// SHA-256 hex digest of the encoded PNG bytes (matching `experiment` replies).
    pub sha256: String,
    /// Media type (for example `"image/png"`).
    pub mime: String,
}

#[derive(Serialize, Deserialize)]
struct PictureRefWire {
    hash: String,
    sha256: String,
    mime: String,
}

impl Serialize for PictureRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        PictureRefWire {
            hash: self.hash.to_hex(),
            sha256: self.sha256.clone(),
            mime: self.mime.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PictureRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = PictureRefWire::deserialize(deserializer)?;
        let hash = ContentHash::from_hex(&wire.hash)
            .ok_or_else(|| serde::de::Error::custom("invalid picture content hash"))?;
        Ok(Self {
            hash,
            sha256: wire.sha256,
            mime: wire.mime,
        })
    }
}

/// Availability of a frame's picture blob when a take is opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PictureStatus {
    /// The frame record had no picture attached.
    None,
    /// The picture blob is present on disk and verified against its content hash.
    Available {
        /// Reference to the verified picture blob.
        reference: PictureRef,
    },
    /// The picture blob was removed from disk; the frame record remains intact and readable.
    Unavailable {
        /// Reference whose picture blob is no longer on disk.
        reference: PictureRef,
    },
}

/// One indexed frame record within a take, kept separately from its picture bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    /// Unique zero-based frame index within the take.
    pub frame_index: u32,
    /// Tick offset from the take's start tick.
    pub offset: u64,
    /// `T2-CAPTURE` session and submission identity.
    pub capture: CaptureRef,
    /// Older committed tick interpolated by this submission.
    pub older_tick: u64,
    /// Newer committed tick interpolated by this submission.
    pub newer_tick: u64,
    /// Interpolation fraction between `older_tick` and `newer_tick`.
    pub fraction: f64,
    /// Drawn cooked-content publication identity, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_publication: Option<ContentIdentity>,
    /// Named view that produced this submission (for example `"main"`).
    pub view: String,
    /// Pixel extent `[width, height]` of the submission.
    pub extent: [u32; 2],
    /// Camera the view was drawn with, when the capture reported one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraDescriptor>,
    /// Elapsed time since a realtime capture's first submission, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<f64>,
    /// Optional content-addressed picture reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureRef>,
}

/// Frame data passed when creating a new take.
#[derive(Clone, Debug)]
pub struct FrameInput {
    /// Tick offset from the take's start tick.
    pub offset: u64,
    /// `T2-CAPTURE` session and submission identity.
    pub capture: CaptureRef,
    /// Older committed tick interpolated by this submission.
    pub older_tick: u64,
    /// Newer committed tick interpolated by this submission.
    pub newer_tick: u64,
    /// Interpolation fraction between `older_tick` and `newer_tick`.
    pub fraction: f64,
    /// Drawn cooked-content publication identity, if any.
    pub drawn_publication: Option<ContentIdentity>,
    /// Named view that produced this submission.
    pub view: String,
    /// Pixel extent `[width, height]` of the submission.
    pub extent: [u32; 2],
    /// Camera the view was drawn with, when the capture reported one.
    pub camera: Option<CameraDescriptor>,
    /// Elapsed time since a realtime capture's first submission, in milliseconds.
    pub elapsed_ms: Option<f64>,
    /// Optional encoded PNG picture bytes to store under `pictures/`.
    pub picture_png: Option<Vec<u8>>,
}
