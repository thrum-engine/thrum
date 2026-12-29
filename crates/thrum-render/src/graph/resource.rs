//! Resource and view descriptors, attachment and storage access validation.

use std::ops::Range;

use crate::{error::graph::GraphError, pass_key::resource::ResourceId};

/// Immutable physical properties required to reuse a transient allocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResourceDescriptor {
    /// A device-owned acceleration structure, with a single unit of validity.
    AccelerationStructure,
    /// A buffer, with ranges expressed in bytes.
    Buffer {
        /// Total byte capacity.
        bytes: u64,
        /// All permitted uses, including copy operations.
        usage: wgpu::BufferUsages,
    },
    /// A texture. Ranges flatten `(mip * layers + layer)`; one unit is
    /// a complete mip/layer. Depth/stencil aspects are conservatively unified.
    Texture {
        /// Physical kind; a volume's depth is not an array layer count.
        dimension: TextureKind,
        /// Base level extent.
        width: u32,
        /// Base level extent.
        height: u32,
        /// Array layers.
        layers: u32,
        /// Mip count.
        mips: u32,
        /// Sample count.
        samples: u32,
        /// Exact format; differently encoded formats cannot alias.
        format: wgpu::TextureFormat,
        /// All permitted uses.
        usage: wgpu::TextureUsages,
    },
}

impl ResourceDescriptor {
    /// Declare the graph resource that mirrors `texture`: always a 2D texture, with the texture's own extent,
    /// layers, mips, samples, format and usage. A cube or a volume is declared by hand.
    pub fn of_texture(texture: &wgpu::Texture) -> Self {
        Self::Texture {
            dimension: TextureKind::D2,
            width: texture.width(),
            height: texture.height(),
            layers: texture.depth_or_array_layers(),
            mips: texture.mip_level_count(),
            samples: texture.sample_count(),
            format: texture.format(),
            usage: texture.usage(),
        }
    }

    pub(super) fn units(&self) -> u64 {
        match self {
            Self::AccelerationStructure => 1,
            Self::Buffer { bytes, .. } => *bytes,
            Self::Texture {
                layers,
                mips,
                width,
                height,
                samples,
                dimension,
                ..
            } => {
                if *width == 0
                    || *height == 0
                    || *mips == 0
                    || !matches!(samples, 1 | 2 | 4 | 8 | 16)
                    || *mips > 32 - (*width).max(*height).max(dimension.depth()).leading_zeros()
                    || (*samples != 1 && (*mips != 1 || *layers != 1))
                {
                    0
                } else {
                    u64::from(*layers) * u64::from(*mips)
                }
            }
        }
    }

    pub(crate) fn validate_access(
        &self,
        range: &Range<u64>,
        kind: AccessKind,
        view: Option<wgpu::TextureViewDimension>,
        pass: usize,
    ) -> Result<(), GraphError> {
        if range.start >= range.end || range.end > self.units() {
            return Err(GraphError::InvalidRange { pass });
        }
        validate_access(self, range, kind, view, pass)?;
        if !self.supports(kind) {
            return Err(GraphError::UsageMismatch { pass });
        }
        Ok(())
    }

    fn supports(&self, kind: AccessKind) -> bool {
        match self {
            Self::AccelerationStructure => {
                matches!(kind, AccessKind::AccelerationBuild | AccessKind::RayQuery)
            }
            Self::Buffer { usage, .. } => match kind {
                AccessKind::CopyRead => usage.contains(wgpu::BufferUsages::COPY_SRC),
                AccessKind::CopyWrite => usage.contains(wgpu::BufferUsages::COPY_DST),
                AccessKind::StorageRead
                | AccessKind::StorageWrite
                | AccessKind::StorageReadWrite => usage.contains(wgpu::BufferUsages::STORAGE),
                AccessKind::UniformRead => usage.contains(wgpu::BufferUsages::UNIFORM),
                AccessKind::VertexRead => usage.contains(wgpu::BufferUsages::VERTEX),
                AccessKind::IndexRead => usage.contains(wgpu::BufferUsages::INDEX),
                AccessKind::IndirectRead => usage.contains(wgpu::BufferUsages::INDIRECT),
                AccessKind::AccelerationInput => usage.contains(wgpu::BufferUsages::BLAS_INPUT),
                _ => false,
            },
            Self::Texture { usage, format, .. } => match kind {
                AccessKind::CopyRead => usage.contains(wgpu::TextureUsages::COPY_SRC),
                AccessKind::CopyWrite => usage.contains(wgpu::TextureUsages::COPY_DST),
                AccessKind::SampledRead => usage.contains(wgpu::TextureUsages::TEXTURE_BINDING),
                AccessKind::StorageRead
                | AccessKind::StorageWrite
                | AccessKind::StorageReadWrite => {
                    usage.contains(wgpu::TextureUsages::STORAGE_BINDING)
                }
                AccessKind::AttachmentClear | AccessKind::AttachmentLoad => {
                    usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
                }
                AccessKind::DepthAttachmentRead => {
                    format.has_depth_aspect()
                        && usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
                }
                _ => false,
            },
        }
    }
}

/// Lifetime authority. Persistent resources never enter the transient alias pool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceScope {
    /// Uninitialized allocation local to this graph execution.
    Transient,
    /// An external owner retains lifetime beyond this graph.
    Imported {
        /// Whether all declared units are initialized on entry.
        initialized: bool,
    },
    /// A named persistent owner and invalidation epoch.
    Persistent {
        /// Stable owner identity.
        owner: u64,
        /// Content/history epoch; pass removal cannot release the owner.
        epoch: u64,
        /// Whether all units contain valid data for this epoch.
        initialized: bool,
    },
    /// One side of a retained history pair. The executor binds the last
    /// submitted side for reads and the alternate side for publication.
    History {
        /// Stable owner identity for the pair.
        owner: u64,
        /// Invalidation epoch shared by both sides.
        epoch: u64,
        /// Whether the physical side has defined contents on entry.
        initialized: bool,
    },
}

/// Declared GPU usage. Attachment load both reads and writes its subresource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    /// Vertex or index input to an acceleration structure build.
    AccelerationInput,
    /// Acceleration structure produced by a build.
    AccelerationBuild,
    /// Read of a completed acceleration structure by a shader.
    RayQuery,
    /// Copy source.
    CopyRead,
    /// Copy destination, defining the full selected range.
    CopyWrite,
    /// Sampled texture.
    SampledRead,
    /// Read-only storage.
    StorageRead,
    /// Storage write, defining the full selected range.
    StorageWrite,
    /// Storage operation consuming and replacing the range.
    StorageReadWrite,
    /// Uniform buffer.
    UniformRead,
    /// Vertex stream.
    VertexRead,
    /// Index stream.
    IndexRead,
    /// Indirect draw/dispatch arguments.
    IndirectRead,
    /// Attachment clear followed by writes.
    AttachmentClear,
    /// Attachment load followed by writes.
    AttachmentLoad,
    /// Depth testing against an attachment without writing it.
    DepthAttachmentRead,
}
impl AccessKind {
    pub(super) fn writes(self) -> bool {
        matches!(
            self,
            Self::CopyWrite
                | Self::AccelerationBuild
                | Self::StorageWrite
                | Self::StorageReadWrite
                | Self::AttachmentClear
                | Self::AttachmentLoad
        )
    }
    pub(super) fn reads(self) -> bool {
        !matches!(
            self,
            Self::CopyWrite | Self::StorageWrite | Self::AttachmentClear | Self::AccelerationBuild
        )
    }
    pub(super) fn compatible_buffer_usage(self, other: Self) -> bool {
        // wgpu tracks pass usage for the whole buffer. Read-only usages may
        // combine, but an exclusive write usage cannot combine with another
        // usage even when the declared byte ranges are disjoint. Both storage
        // write declarations map to wgpu's STORAGE_READ_WRITE usage.
        (!self.writes() && !other.writes())
            || self == other
            || matches!(
                (self, other),
                (Self::StorageWrite, Self::StorageReadWrite)
                    | (Self::StorageReadWrite, Self::StorageWrite)
            )
    }
}

/// One initialized range contract. A write must define every selected unit;
/// partial buffer updates must declare only their actually written byte range.
#[derive(Clone, Debug)]
pub struct Access {
    /// Explicit texture binding view. `None` uses the descriptor's natural view
    /// dimension (cube for cubes); a storage range may then cover successive
    /// single-mip views reused in one binding slot, as in a depth-pyramid pass.
    /// `Some` describes one view. Cube storage must select `D2Array` explicitly.
    /// Ignored for copies; buffers must leave this unset.
    pub view: Option<wgpu::TextureViewDimension>,
    /// Resource from the same graph.
    pub resource: ResourceId,
    /// Half-open bytes or flattened mip/layers.
    pub range: Range<u64>,
    /// Usage.
    pub kind: AccessKind,
    /// Retain a published attachment on an external pass; otherwise attachment
    /// store is derived from later readers and persistent/history scope.
    pub store: bool,
}

impl Access {
    /// Declare a full write or retained read using the resource's natural view.
    /// Set `view` explicitly for cube face writes and `store` for publication rules.
    #[must_use]
    pub fn new(resource: ResourceId, range: Range<u64>, kind: AccessKind) -> Self {
        Self {
            resource,
            range,
            kind,
            store: true,
            view: None,
        }
    }
}

/// Physical texture kind. Cube faces are layers; volume depth shrinks per mip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextureKind {
    /// Two-dimensional texture or array, selected by the descriptor's layers.
    D2,
    /// Three-dimensional texture with one logical layer.
    D3 {
        /// Base-level depth.
        depth: u32,
    },
    /// Six square faces, sampled as a cube and written through array views.
    Cube,
}
impl TextureKind {
    pub(super) fn depth(self) -> u32 {
        match self {
            Self::D3 { depth } => depth,
            Self::D2 | Self::Cube => 1,
        }
    }
    pub(super) fn physical(self) -> wgpu::TextureDimension {
        match self {
            Self::D3 { .. } => wgpu::TextureDimension::D3,
            Self::D2 | Self::Cube => wgpu::TextureDimension::D2,
        }
    }
    fn view(self, layers: u32) -> wgpu::TextureViewDimension {
        match self {
            Self::D3 { .. } => wgpu::TextureViewDimension::D3,
            Self::Cube => wgpu::TextureViewDimension::Cube,
            Self::D2 if layers == 1 => wgpu::TextureViewDimension::D2,
            Self::D2 => wgpu::TextureViewDimension::D2Array,
        }
    }
}

pub(super) fn validate_descriptor(descriptor: &ResourceDescriptor) -> Result<(), GraphError> {
    if let ResourceDescriptor::Texture {
        dimension,
        width,
        height,
        layers,
        samples,
        ..
    } = descriptor
    {
        match dimension {
            TextureKind::D3 { depth } if *depth == 0 || *layers != 1 || *samples != 1 => {
                return Err(GraphError::InvalidVolume);
            }
            TextureKind::Cube if *width != *height || *layers != 6 || *samples != 1 => {
                return Err(GraphError::InvalidCube);
            }
            _ => (),
        }
    }
    Ok(())
}

fn storage(kind: AccessKind) -> bool {
    matches!(
        kind,
        AccessKind::StorageRead | AccessKind::StorageWrite | AccessKind::StorageReadWrite
    )
}

pub(crate) fn validate_storage_textures<'a>(
    accesses: impl IntoIterator<Item = (&'a ResourceDescriptor, AccessKind)>,
    limits: &wgpu::Limits,
    features: wgpu::Features,
    pass: usize,
) -> Result<(), GraphError> {
    let mut count = 0;
    for (descriptor, kind) in accesses {
        if let ResourceDescriptor::Texture { format, .. } = descriptor
            && storage(kind)
        {
            count += 1;
            let facts = format.guaranteed_format_features(features);
            let flag = match kind {
                AccessKind::StorageRead => wgpu::TextureFormatFeatureFlags::STORAGE_READ_ONLY,
                AccessKind::StorageWrite => wgpu::TextureFormatFeatureFlags::STORAGE_WRITE_ONLY,
                _ => wgpu::TextureFormatFeatureFlags::STORAGE_READ_WRITE,
            };
            if !facts
                .allowed_usages
                .contains(wgpu::TextureUsages::STORAGE_BINDING)
                || !facts.flags.contains(flag)
            {
                return Err(GraphError::StorageFormat { pass });
            }
        }
    }
    if count > limits.max_storage_textures_per_shader_stage {
        return Err(GraphError::StorageTextureLimit { pass });
    }
    Ok(())
}

pub(super) fn validate_access(
    descriptor: &ResourceDescriptor,
    range: &Range<u64>,
    kind: AccessKind,
    explicit_view: Option<wgpu::TextureViewDimension>,
    pass: usize,
) -> Result<(), GraphError> {
    let ResourceDescriptor::Texture {
        dimension,
        layers,
        samples,
        ..
    } = descriptor
    else {
        return if explicit_view.is_some() {
            Err(GraphError::InvalidTextureView { pass })
        } else {
            Ok(())
        };
    };
    if matches!(kind, AccessKind::CopyRead | AccessKind::CopyWrite) {
        return Ok(());
    }
    let attachment = matches!(
        kind,
        AccessKind::AttachmentClear | AccessKind::AttachmentLoad | AccessKind::DepthAttachmentRead
    );
    if attachment && matches!(dimension, TextureKind::D3 { .. }) {
        return Err(GraphError::VolumeAttachment { pass });
    }
    let view = explicit_view.unwrap_or_else(|| dimension.view(*layers));
    if storage(kind)
        && matches!(
            view,
            wgpu::TextureViewDimension::Cube | wgpu::TextureViewDimension::CubeArray
        )
    {
        return Err(GraphError::CubeStorageView { pass });
    }
    let count = range.end - range.start;
    let one_mip = range.start / u64::from(*layers) == (range.end - 1) / u64::from(*layers);
    let compatible = match view {
        wgpu::TextureViewDimension::D3 => matches!(dimension, TextureKind::D3 { .. }),
        wgpu::TextureViewDimension::D2 => {
            !matches!(dimension, TextureKind::D3 { .. })
                && (*layers == 1 || (one_mip && count == 1))
        }
        wgpu::TextureViewDimension::D2Array => {
            !matches!(dimension, TextureKind::D3 { .. })
                && (one_mip
                    || (range.start.is_multiple_of(u64::from(*layers))
                        && count.is_multiple_of(u64::from(*layers))))
        }
        wgpu::TextureViewDimension::Cube => {
            *dimension == TextureKind::Cube
                && count.is_multiple_of(6)
                && range.start.is_multiple_of(6)
        }
        _ => false,
    };
    if !compatible
        || (storage(kind) && (*samples != 1 || (explicit_view.is_some() && !one_mip)))
        || (attachment
            && (!one_mip
                || !matches!(
                    view,
                    wgpu::TextureViewDimension::D2 | wgpu::TextureViewDimension::D2Array
                )))
    {
        return Err(GraphError::InvalidTextureView { pass });
    }
    Ok(())
}
