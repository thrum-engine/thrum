//! Values shared by readers of local models, rigs and instances.
use serde::Serialize;
use std::{fmt, path::PathBuf};

/// One missing external input referenced by a local source file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MissingInput {
    /// Kind of referenced input (`texture`, `buffer`, `asset`).
    pub kind: String,
    /// Input path as named by the source file.
    pub path: String,
}

/// Errors raised while inspecting a local content file.
#[derive(Debug)]
pub enum InspectError {
    /// Filesystem failure opening or reading the target path.
    Io {
        /// Target path.
        path: PathBuf,
        /// Underlying OS error.
        source: std::io::Error,
    },
    /// The file's format is neither accepted by the cooker nor inspectable.
    UnsupportedFormat {
        /// Target path.
        path: PathBuf,
        /// Observed extension or filename.
        format: String,
        /// Patterns accepted by the installed cooker.
        supported_cooker_formats: Vec<String>,
        /// Patterns accepted by the inspector.
        supported_inspect_formats: Vec<String>,
    },
    /// The file references one or more external inputs that do not exist locally.
    MissingInputs {
        /// Target path.
        path: PathBuf,
        /// Missing referenced inputs.
        missing: Vec<MissingInput>,
    },
    /// The file could not be parsed or failed content validation.
    InvalidSource {
        /// Target path.
        path: PathBuf,
        /// Human-readable reason.
        reason: String,
    },
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "could not read {}: {source}", path.display())
            }
            Self::UnsupportedFormat {
                path,
                format,
                supported_cooker_formats,
                supported_inspect_formats,
            } => write!(
                f,
                "unsupported format `{format}` for {}. Supported cooker formats: {}. Supported inspect formats: {}",
                path.display(),
                supported_cooker_formats.join(", "),
                supported_inspect_formats.join(", ")
            ),
            Self::MissingInputs { path, missing } => {
                let names: Vec<String> = missing
                    .iter()
                    .map(|item| format!("{} `{}`", item.kind, item.path))
                    .collect();
                write!(
                    f,
                    "{}: missing input(s): {}",
                    path.display(),
                    names.join(", ")
                )
            }
            Self::InvalidSource { path, reason } => {
                write!(f, "{}: invalid source: {reason}", path.display())
            }
        }
    }
}

impl std::error::Error for InspectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Axis-aligned 3D bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Bounds3 {
    /// Minimum corner `[x, y, z]`.
    pub min: [f32; 3],
    /// Maximum corner `[x, y, z]`.
    pub max: [f32; 3],
}

impl Bounds3 {
    pub(crate) fn from_points(points: impl IntoIterator<Item = [f32; 3]>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut min = first;
        let mut max = first;
        for p in iter {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        Some(Self { min, max })
    }
}

/// Axis-aligned 3D extent with size along each axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Extent3 {
    /// Minimum corner `[x, y, z]`.
    pub min: [f32; 3],
    /// Maximum corner `[x, y, z]`.
    pub max: [f32; 3],
    /// Span `max - min` along `[x, y, z]`.
    pub size: [f32; 3],
}

/// Summary of one animation clip in a rig source.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClipSummary {
    /// Clip name.
    pub name: String,
    /// Clip duration in seconds.
    pub duration_seconds: f32,
    /// Number of pose frames.
    pub frame_count: usize,
}

/// Read-only inspection summary for a `.thanim` animation rig with clip.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RigInspection {
    /// Root motion convention (e.g. `in_place`).
    pub convention: String,
    /// Number of joints in the bind hierarchy.
    pub joint_count: usize,
    /// Ordered joint names.
    pub joints: Vec<String>,
    /// Bind-pose vertex count.
    pub vertex_count: usize,
    /// Skinned triangle count.
    pub triangle_count: usize,
    /// Bind-pose bounding box.
    pub bounds: Bounds3,
    /// Number of animation clips in the source.
    pub clip_count: usize,
    /// Animation clips carried by the source.
    pub clips: Vec<ClipSummary>,
}
