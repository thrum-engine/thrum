//! Structural failures in a frame graph.

use crate::pass_key::resource::ResourceId;

/// Why a declaration cannot execute safely.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GraphError {
    /// Native writes require preinitialized, externally retained resources and
    /// cannot declare render-attachment operations.
    NativeResource {
        /// Offending native pass.
        pass: usize,
    },
    /// A native segment must never access the platform surface.
    NativeSurface {
        /// Offending native pass.
        pass: usize,
    },
    /// A volume has array layers or multisampling.
    InvalidVolume,
    /// A cube must have six square, single-sampled faces.
    InvalidCube,
    /// Binding view is incompatible with the resource or selected range.
    InvalidTextureView {
        /// Offending pass.
        pass: usize,
    },
    /// Storage bindings cannot select a cube view.
    CubeStorageView {
        /// Offending pass.
        pass: usize,
    },
    /// Volume textures cannot be render attachments.
    VolumeAttachment {
        /// Offending pass.
        pass: usize,
    },
    /// Texture extent exceeds the generation's enabled limits.
    TextureExtentLimit,
    /// Format does not permit the requested storage access on this generation.
    StorageFormat {
        /// Offending pass.
        pass: usize,
    },
    /// A pass exceeds the generation's storage-texture binding limit.
    StorageTextureLimit {
        /// Offending pass.
        pass: usize,
    },
    /// A declared acquisition phase disagrees with surface dependencies.
    SurfacePhase,
    /// A zero extent/capacity or invalid texture descriptor.
    EmptyResource,
    /// A retained identity names more than one independent resource.
    DuplicatePersistentOwner {
        /// Conflicting stable owner identity.
        owner: u64,
    },
    /// Missing/empty/out-of-bounds resource range.
    InvalidRange {
        /// Offending pass.
        pass: usize,
    },
    /// Descriptor flags do not authorize this access.
    UsageMismatch {
        /// Offending pass.
        pass: usize,
    },
    /// A same-pass pair has overlapping writes, or incompatible whole-buffer
    /// usages even when its byte ranges are disjoint. Use separate passes for
    /// incompatible usages; merge an overlapping storage read/write declaration.
    ConflictingPassAccess {
        /// Offending pass.
        pass: usize,
    },
    /// Read/load consumes undefined or discarded contents.
    UninitializedRead {
        /// Offending pass.
        pass: usize,
        /// Resource being read.
        resource: ResourceId,
    },
    /// Required tuple is absent or belongs to an old device generation.
    PipelineNotReady {
        /// Offending pass.
        pass: usize,
    },
    /// An explicit dependency names a missing pass or points to itself.
    InvalidDependency,
    /// Overlapping writes leave a read's producer unspecified.
    AmbiguousProducer {
        /// Reading pass.
        pass: usize,
        /// Resource with multiple possible producers.
        resource: ResourceId,
    },
    /// Live pass dependencies form a cycle.
    DependencyCycle,
    /// A recorder names a pass that was removed or does not exist.
    UnknownRecorder {
        /// Offending declaration index.
        pass: usize,
    },
    /// More than one recorder was bound to the same live pass.
    DuplicateRecorder {
        /// Offending declaration index.
        pass: usize,
    },
    /// A live pass has no record closure.
    MissingRecorder {
        /// Offending declaration index.
        pass: usize,
    },
    /// A recorder's encoder family disagrees with the declared accesses.
    RecorderKindMismatch {
        /// Offending declaration index.
        pass: usize,
    },
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NativeResource { pass } => write!(
                f,
                "Native pass {pass} requires retained resources and cannot use render attachments"
            ),
            Self::NativeSurface { pass } => {
                write!(f, "Native pass {pass} cannot access a platform surface")
            }
            Self::InvalidVolume => {
                f.write_str("Volume texture cannot have array layers or multisampling")
            }
            Self::InvalidCube => {
                f.write_str("Cube texture requires six square single-sampled faces")
            }
            Self::InvalidTextureView { pass } => {
                write!(f, "Pass {pass} uses an incompatible texture view")
            }
            Self::CubeStorageView { pass } => write!(f, "Pass {pass} uses a cube view for storage"),
            Self::VolumeAttachment { pass } => {
                write!(f, "Pass {pass} uses a volume texture as an attachment")
            }
            Self::TextureExtentLimit => f.write_str("Texture extent exceeds device limits"),
            Self::StorageFormat { pass } => write!(
                f,
                "Pass {pass} uses a format that does not support the requested storage access"
            ),
            Self::StorageTextureLimit { pass } => {
                write!(f, "Pass {pass} exceeds the storage-texture binding limit")
            }
            Self::SurfacePhase => {
                f.write_str("Acquisition phase conflicts with surface dependencies")
            }
            Self::EmptyResource => f.write_str("Resource descriptor has an empty or invalid range"),
            Self::DuplicatePersistentOwner { owner } => {
                write!(f, "Persistent owner {owner} names multiple resources")
            }
            Self::InvalidRange { pass } => write!(
                f,
                "Pass {pass} uses a missing, empty or out-of-bounds resource range"
            ),
            Self::UsageMismatch { pass } => write!(
                f,
                "Resource usage does not permit the access in pass {pass}"
            ),
            Self::ConflictingPassAccess { pass } => {
                write!(f, "Pass {pass} declares conflicting resource accesses")
            }
            Self::UninitializedRead { pass, resource } => write!(
                f,
                "Pass {pass} reads undefined or discarded resource {resource:?}"
            ),
            Self::PipelineNotReady { pass } => {
                write!(f, "Pass {pass} requires a missing or retired pipeline")
            }
            Self::InvalidDependency => {
                f.write_str("Explicit dependency points to a missing pass or to itself")
            }
            Self::AmbiguousProducer { pass, resource } => write!(
                f,
                "Pass {pass} does not select a producer for resource {resource:?}"
            ),
            Self::DependencyCycle => f.write_str("Live pass dependencies form a cycle"),
            Self::UnknownRecorder { pass } => {
                write!(f, "Recorder refers to missing or removed pass {pass}")
            }
            Self::DuplicateRecorder { pass } => write!(f, "Pass {pass} has more than one recorder"),
            Self::MissingRecorder { pass } => write!(f, "Pass {pass} has no recorder"),
            Self::RecorderKindMismatch { pass } => write!(
                f,
                "Recorder for pass {pass} cannot encode its declared accesses"
            ),
        }
    }
}

impl std::error::Error for GraphError {}
