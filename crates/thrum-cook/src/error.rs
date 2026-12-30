use std::{fmt, path::PathBuf};

/// A native texture encoder refusal. The upstream ASTC code has no `Error` or `Display`
/// implementation, so this adapter retains its typed code without stringifying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureEncodeError {
    /// Inspect the code, repair the configuration/input or select another profile.
    Astc(astcenc_rs::Error),
}

impl fmt::Display for TextureEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Astc(code) => write!(f, "ASTC encoder refused: {code:?}"),
        }
    }
}
impl std::error::Error for TextureEncodeError {}

/// An origin cannot be admitted to the development server's allow list.
#[derive(Debug, PartialEq, Eq)]
pub enum OriginError {
    /// Supply exactly the browser's HTTP or HTTPS origin, without a path or credentials.
    InvalidOrigin(String),
}

impl fmt::Display for OriginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOrigin(origin) => write!(
                f,
                "allowed origin `{origin}` must be http://host[:port] or https://host[:port], exactly as the page's Origin header (no path or trailing slash)"
            ),
        }
    }
}
impl std::error::Error for OriginError {}

/// A measured run regressed, or its passing record could not be saved.
#[derive(Debug)]
pub enum TripwireError {
    /// Inspect the report and investigate the metrics that crossed their tripwires.
    Regression {
        /// All metrics and their outcomes, including every regression.
        report: String,
    },
    /// Repair access to the history file before recording the passing run again.
    History {
        /// History file that could not be appended.
        path: PathBuf,
        /// Passing metrics that were not recorded.
        report: String,
        /// Failure from appending the record.
        source: std::io::Error,
    },
}

impl fmt::Display for TripwireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Regression { report } => f.write_str(report),
            Self::History {
                path,
                report,
                source,
            } => write!(
                f,
                "{report}history {} not appended: {source}",
                path.display()
            ),
        }
    }
}
impl std::error::Error for TripwireError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::History { source, .. } => Some(source),
            Self::Regression { .. } => None,
        }
    }
}

/// Failure of the cooker itself. Per-asset failures are reported in [`crate::CookReport::failed`].
#[derive(Debug)]
pub enum CookError {
    /// Retry the source on the next sweep; it changed after planning.
    SourceChanged,
    /// Filesystem failure.
    Io(std::io::Error),
    /// A source file could not be imported.
    Source(String),
    /// A glTF file holds something no reader of it can use.
    Unreadable {
        /// What is wrong with the file.
        reason: String,
        /// What its author can do about it, as one instruction.
        remedy: &'static str,
    },
    /// A model's `.figure.ron`, or a motion file that it names, cannot be used.
    Figure {
        /// The `.figure.ron`.
        file: PathBuf,
        /// The line and column it is about, from 1.
        place: [usize; 2],
        /// What is wrong, as one sentence without its full stop.
        reason: String,
        /// What its author can do about it, as one instruction.
        remedy: String,
    },
    /// A mesh source could not be parsed or its buffers imported.
    MeshImport {
        /// Source path when the import is from a file rather than planned bytes.
        path: Option<PathBuf>,
        /// Original glTF parser or importer failure.
        source: gltf::Error,
    },
    /// An authored texture could not be decoded.
    ImageImport(image::ImageError),
    /// A texture encoder refused its configuration or input.
    TextureEncode(TextureEncodeError),
    /// A cooked product failed runtime validation.
    Product(thrum_asset::AssetError),
    /// An audio product failed runtime validation.
    AudioProduct(thrum_asset::audio::AudioProductError),
    /// The filesystem watcher failed.
    Watch(notify::Error),
    /// The filesystem event stream ended; restart the watcher.
    WatchDisconnected,
    /// A profile cannot represent this source, so the asset publishes without that profile's
    /// product and loaders select its portable one.
    Refused(String),
}

impl fmt::Display for CookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceChanged => {
                f.write_str("source changed during cook; retry on the next sweep")
            }
            Self::Io(error) => write!(f, "cook I/O failed: {error}"),
            Self::Source(reason) => write!(f, "source import failed: {reason}"),
            Self::Unreadable { reason, remedy } => {
                write!(f, "source import failed: {reason}. {remedy}")
            }
            Self::Figure {
                file,
                place: [line, column],
                reason,
                remedy,
            } => write!(
                f,
                "{}:{line}:{column}: T0625: {reason}. {remedy}",
                file.display()
            ),
            Self::MeshImport { path, source } => {
                // An error of a file names the file itself.
                if let Some(path) = path
                    && !matches!(source, gltf::Error::Io(_))
                {
                    write!(f, "source import failed: {}: {source}", path.display())
                } else {
                    write!(f, "source import failed: {source}")
                }
            }
            Self::ImageImport(source) => write!(f, "source image import failed: {source}"),
            Self::TextureEncode(source) => write!(f, "texture encode failed: {source}"),
            Self::Product(error) => write!(f, "cooked product refused: {error}"),
            Self::AudioProduct(error) => write!(f, "cooked product refused: {error}"),
            Self::Watch(reason) => write!(f, "watcher failed: {reason}"),
            Self::WatchDisconnected => {
                f.write_str("watcher event stream disconnected; restart the watcher")
            }
            Self::Refused(reason) => write!(f, "profile refused: {reason}"),
        }
    }
}

impl std::error::Error for CookError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Product(error) => Some(error),
            Self::AudioProduct(error) => Some(error),
            Self::Watch(error) => Some(error),
            Self::MeshImport { source, .. } => Some(source),
            Self::ImageImport(error) => Some(error),
            Self::TextureEncode(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for CookError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<thrum_asset::AssetError> for CookError {
    fn from(error: thrum_asset::AssetError) -> Self {
        Self::Product(error)
    }
}

impl From<thrum_asset::audio::AudioProductError> for CookError {
    fn from(error: thrum_asset::audio::AudioProductError) -> Self {
        Self::AudioProduct(error)
    }
}
