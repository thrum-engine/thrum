//! Forward depth and primitive identity contracts and device admission.
//! Callers supply the buffers, packing and code ranges before any pass records.
use crate::{
    capabilities::DeviceContext,
    render_config::{DEPTH_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT, SCENE_FORMAT},
};
use std::fmt;

/// Texture format of the winning opaque primitive code attachment (`R32Uint`).
pub const IDENTITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;

/// Number of colour targets required by the four-target identity continuation pass.
pub const IDENTITY_COLOR_TARGETS: u32 = 4;

/// Colour attachment formats of the four-target identity continuation pass in order.
pub const IDENTITY_COLOR_FORMATS: [wgpu::TextureFormat; 4] = [
    SCENE_FORMAT,
    MOTION_FORMAT,
    REACTIVE_FORMAT,
    IDENTITY_FORMAT,
];

/// Bytes per sample required by [`IDENTITY_COLOR_FORMATS`] under WebGPU/wgpu
/// alignment rules: 8 (`Rgba16Float`) + 4 (`Rg16Float`) + 1 (`R8Unorm`, aligned
/// to 4 for the next target -> 16) + 4 (`R32Uint`) = 20 bytes.
pub const IDENTITY_COLOR_BYTES_PER_SAMPLE: u32 = color_bytes_per_sample(&IDENTITY_COLOR_FORMATS);

/// Compute the WebGPU/wgpu per-sample colour attachment byte cost for
/// [`IDENTITY_COLOR_FORMATS`], aligning each format's offset to its required alignment.
const fn color_bytes_per_sample(formats: &[wgpu::TextureFormat]) -> u32 {
    let mut total = 0u32;
    let mut i = 0;
    while i < formats.len() {
        let (size, align) = match formats[i] {
            wgpu::TextureFormat::Rgba16Float => (8, 4),
            wgpu::TextureFormat::R8Unorm => (1, 1),
            _ => (4, 4),
        };
        let rem = total % align;
        if rem != 0 {
            total += align - rem;
        }
        total += size;
        i += 1;
    }
    total
}

/// Layers requested from the forward opaque pass before later effects or reconstruction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ForwardObservationRequest {
    /// Copy the forward view's single-sample reversed `Depth32Float` attachment.
    pub depth: bool,
    /// Copy the winning opaque primitive's `R32Uint` code alongside depth.
    /// Requesting identity always includes depth.
    pub identity: bool,
}

impl ForwardObservationRequest {
    /// No forward observation requested; keeps the ordinary graph and usages.
    pub const NONE: Self = Self {
        depth: false,
        identity: false,
    };

    /// Request forward depth copy only (no identity target or draw changes).
    pub const DEPTH: Self = Self {
        depth: true,
        identity: false,
    };

    /// Request both forward depth and winning-primitive identity code copies.
    pub const DEPTH_AND_IDENTITY: Self = Self {
        depth: true,
        identity: true,
    };

    /// Whether any observation layer is requested.
    #[must_use]
    pub const fn any(self) -> bool {
        self.depth || self.identity
    }

    /// Whether depth is requested (explicitly or because identity includes depth).
    #[must_use]
    pub const fn wants_depth(self) -> bool {
        self.depth || self.identity
    }

    /// Whether identity is requested.
    #[must_use]
    pub const fn wants_identity(self) -> bool {
        self.identity
    }
}

/// Internal graph compilation mode for forward observation variants.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ForwardObservationMode {
    /// Ordinary frame: no observation copy or identity continuation.
    #[default]
    None,
    /// Depth-only copy after the ordinary forward pass.
    Depth,
    /// Four-target identity continuation pass followed by depth and identity copies.
    DepthAndIdentity,
}

impl ForwardObservationMode {
    #[must_use]
    pub(crate) const fn copies_depth(self) -> bool {
        matches!(self, Self::Depth | Self::DepthAndIdentity)
    }

    #[must_use]
    pub(crate) const fn has_identity(self) -> bool {
        matches!(self, Self::DepthAndIdentity)
    }
}

/// Why a requested forward observation layer was declined before creating or running its variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForwardObservationRefusal {
    /// The device's `max_color_attachments` limit is below the 4 targets identity requires.
    ColorAttachmentLimit {
        /// Enabled device limit.
        limit: u32,
        /// Required target count (4).
        required: u32,
    },
    /// The device's `max_color_attachment_bytes_per_sample` limit is below 20 bytes.
    ColorAttachmentBytesPerSample {
        /// Enabled device limit.
        limit: u32,
        /// Required bytes per sample (20).
        required: u32,
    },
    /// `R32Uint` lacks required `RENDER_ATTACHMENT | COPY_SRC` usages on this device.
    UnsupportedIdentityFormatUsage,
    /// `Depth32Float` lacks required `RENDER_ATTACHMENT | COPY_SRC` usages on this device.
    UnsupportedDepthFormatUsage,
    /// The forward pipeline layout exceeds enabled per-stage binding limits.
    PipelineLayoutLimit,
    /// At least one opaque contribution in the scene does not support the identity draw surface.
    UnsupportedOpaqueContributor,
    /// The target was not prepared with the requested observation variant.
    VariantNotPrepared,
    /// The caller's destination buffer is missing, misaligned, too small, or lacks `COPY_DST`.
    InvalidDestination,
    /// The frame's code-range grants are overlapping, zero-based, or do not match demands.
    InvalidCodeGrant,
}

impl fmt::Display for ForwardObservationRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ColorAttachmentLimit { limit, required } => write!(
                f,
                "forward identity requires {required} colour attachments, device allows {limit}"
            ),
            Self::ColorAttachmentBytesPerSample { limit, required } => write!(
                f,
                "forward identity requires {required} colour bytes per sample, device allows {limit}"
            ),
            Self::UnsupportedIdentityFormatUsage => write!(
                f,
                "R32Uint identity format lacks required RENDER_ATTACHMENT | COPY_SRC usages"
            ),
            Self::UnsupportedDepthFormatUsage => write!(
                f,
                "Depth32Float format lacks required RENDER_ATTACHMENT | COPY_SRC usages"
            ),
            Self::PipelineLayoutLimit => write!(
                f,
                "forward pipeline layout exceeds enabled per-stage binding limits"
            ),
            Self::UnsupportedOpaqueContributor => write!(
                f,
                "at least one opaque contribution does not support the forward identity surface"
            ),
            Self::VariantNotPrepared => write!(
                f,
                "target was not prepared with the requested forward observation variant"
            ),
            Self::InvalidDestination => write!(
                f,
                "forward observation destination buffer is missing, misaligned, too small or lacks COPY_DST"
            ),
            Self::InvalidCodeGrant => write!(
                f,
                "forward identity code grants are invalid, overlapping or do not match contributor demands"
            ),
        }
    }
}

impl std::error::Error for ForwardObservationRefusal {}

/// Admitted forward observation layers and refusal reasons for any declined layer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ForwardObservationSelection {
    /// Depth copy is admitted.
    pub depth: bool,
    /// Reason depth was refused, if requested and not admitted.
    pub depth_refusal: Option<ForwardObservationRefusal>,
    /// Identity continuation and copy are admitted.
    pub identity: bool,
    /// Reason identity was refused, if requested and not admitted.
    pub identity_refusal: Option<ForwardObservationRefusal>,
}

/// Evaluate forward observation admission against explicit limits, format usages,
/// pipeline layout fit, and contributor support.
///
/// Refusing identity leaves a valid depth request available. Refusing depth
/// also refuses identity because winning identity requires depth.
#[must_use]
pub fn select_forward_observation(
    request: ForwardObservationRequest,
    limits: &wgpu::Limits,
    depth_allowed_usages: wgpu::TextureUsages,
    identity_allowed_usages: wgpu::TextureUsages,
    pipeline_layout_fits: bool,
    contributor_supports_identity: bool,
) -> ForwardObservationSelection {
    if !request.any() {
        return ForwardObservationSelection::default();
    }

    let required_usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let depth_refusal = if depth_allowed_usages.contains(required_usage) {
        None
    } else {
        Some(ForwardObservationRefusal::UnsupportedDepthFormatUsage)
    };
    let depth = depth_refusal.is_none();

    if !request.wants_identity() {
        return ForwardObservationSelection {
            depth,
            depth_refusal,
            identity: false,
            identity_refusal: None,
        };
    }

    let identity_refusal = if let Some(reason) = depth_refusal {
        Some(reason)
    } else if limits.max_color_attachments < IDENTITY_COLOR_TARGETS {
        Some(ForwardObservationRefusal::ColorAttachmentLimit {
            limit: limits.max_color_attachments,
            required: IDENTITY_COLOR_TARGETS,
        })
    } else if limits.max_color_attachment_bytes_per_sample < IDENTITY_COLOR_BYTES_PER_SAMPLE {
        Some(ForwardObservationRefusal::ColorAttachmentBytesPerSample {
            limit: limits.max_color_attachment_bytes_per_sample,
            required: IDENTITY_COLOR_BYTES_PER_SAMPLE,
        })
    } else if !identity_allowed_usages.contains(required_usage) {
        Some(ForwardObservationRefusal::UnsupportedIdentityFormatUsage)
    } else if !pipeline_layout_fits {
        Some(ForwardObservationRefusal::PipelineLayoutLimit)
    } else if !contributor_supports_identity {
        Some(ForwardObservationRefusal::UnsupportedOpaqueContributor)
    } else {
        None
    };

    ForwardObservationSelection {
        depth,
        depth_refusal,
        identity: identity_refusal.is_none(),
        identity_refusal,
    }
}

/// Evaluate forward observation admission against a generation's [`DeviceContext`].
#[must_use]
pub fn select_forward_observation_for_capabilities(
    request: ForwardObservationRequest,
    capabilities: &DeviceContext,
    pipeline_layout_fits: bool,
    contributor_supports_identity: bool,
) -> ForwardObservationSelection {
    let features = capabilities.features();
    let depth_usages = DEPTH_FORMAT
        .guaranteed_format_features(features)
        .allowed_usages;
    let identity_usages = IDENTITY_FORMAT
        .guaranteed_format_features(features)
        .allowed_usages;
    select_forward_observation(
        request,
        capabilities.limits(),
        depth_usages,
        identity_usages,
        pipeline_layout_fits,
        contributor_supports_identity,
    )
}

/// Pipeline target description for the four-target forward identity continuation pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForwardIdentitySurface {
    /// Colour attachments in order: scene radiance, motion, reactive, and `R32Uint` code.
    pub color_formats: [wgpu::TextureFormat; 4],
    /// Reverse-Z depth format (`Depth32Float`), loaded from sky and built-in geometry.
    pub depth_format: wgpu::TextureFormat,
}

impl ForwardIdentitySurface {
    /// Standard four-target forward identity surface description.
    pub const STANDARD: Self = Self {
        color_formats: IDENTITY_COLOR_FORMATS,
        depth_format: DEPTH_FORMAT,
    };
}

/// Opaque producer-assigned key identifying one drawable primitive in a forward identity draw.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct ForwardIdentityPrimitiveKey {
    /// Opaque producer identifier.
    pub producer: u64,
    /// Opaque primitive identifier within that producer for this draw.
    pub primitive: u64,
}

/// One participating contributor's code demand for the selected main view's identity draw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForwardIdentityDemand {
    /// Number of nonzero codes needed (local indices `0..count`).
    pub count: u32,
    /// Opaque primitive key for each local index `0..count`, in local-index order.
    pub primitives: Vec<ForwardIdentityPrimitiveKey>,
}

impl ForwardIdentityDemand {
    /// Construct a validated demand whose primitive keys match `count`.
    ///
    /// # Panics
    /// Panics if `primitives.len()` exceeds `u32::MAX`.
    #[must_use]
    pub fn new(primitives: Vec<ForwardIdentityPrimitiveKey>) -> Self {
        let count = u32::try_from(primitives.len()).expect("identity demand fits u32");
        Self { count, primitives }
    }
}

/// Disjoint nonzero code range granted to one participating contributor for a frame.
///
/// Code `0` is reserved for sky (at clear depth) or unavailable (at occupied depth).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForwardIdentityGrant {
    /// First nonzero code assigned to this participant (`>= 1`).
    pub base_code: u32,
    /// Number of codes granted (local indices `0..count` map to `base_code..base_code + count`).
    pub count: u32,
}

impl ForwardIdentityGrant {
    /// Validate that every grant has a nonzero base code, does not overflow `u32`,
    /// and that no two grants overlap.
    ///
    /// # Errors
    /// Returns [`ForwardObservationRefusal::InvalidCodeGrant`] on any violation.
    pub fn validate_disjoint(grants: &[Self]) -> Result<(), ForwardObservationRefusal> {
        let mut ranges = Vec::with_capacity(grants.len());
        for grant in grants {
            if grant.count == 0 {
                continue;
            }
            if grant.base_code == 0 {
                return Err(ForwardObservationRefusal::InvalidCodeGrant);
            }
            let end = grant
                .base_code
                .checked_add(grant.count)
                .ok_or(ForwardObservationRefusal::InvalidCodeGrant)?;
            ranges.push((grant.base_code, end));
        }
        ranges.sort_unstable_by_key(|&(start, _)| start);
        for pair in ranges.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(ForwardObservationRefusal::InvalidCodeGrant);
            }
        }
        Ok(())
    }

    /// Pop one grant from the front of `grants` and verify its count and range.
    ///
    /// # Errors
    /// Returns [`ForwardObservationRefusal::InvalidCodeGrant`] if missing, mismatched or invalid.
    pub fn take_for_demand(
        grants: &mut &[Self],
        expected_count: u32,
    ) -> Result<Self, ForwardObservationRefusal> {
        let (first, rest) = grants
            .split_first()
            .ok_or(ForwardObservationRefusal::InvalidCodeGrant)?;
        if first.count != expected_count
            || (first.count > 0
                && (first.base_code == 0 || first.base_code.checked_add(first.count).is_none()))
        {
            return Err(ForwardObservationRefusal::InvalidCodeGrant);
        }
        *grants = rest;
        Ok(*first)
    }
}

/// Padded copy layout for one forward observation plane (`Depth32Float` or `R32Uint`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForwardObservationPlaneLayout {
    /// Full attachment extent `[width, height]` copied into the destination buffer.
    pub extent: [u32; 2],
    /// Active rendered rectangle `[x, y, width, height]` inside `extent`.
    pub active_rect: [u32; 4],
    /// Padded bytes per row (multiple of `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`, 256).
    pub bytes_per_row: u32,
    /// Total bytes copied (`u64::from(bytes_per_row) * u64::from(extent[1])`).
    pub byte_size: u64,
    /// Texture format copied (`Depth32Float` or `R32Uint`).
    pub format: wgpu::TextureFormat,
}

/// Active validated copy targets bound for one encoded frame.
pub(crate) struct ActiveForwardObservation<'a> {
    pub(crate) depth: Option<(&'a wgpu::Buffer, u64, ForwardObservationPlaneLayout)>,
    pub(crate) identity: Option<(&'a wgpu::Buffer, u64, ForwardObservationPlaneLayout)>,
}

impl ForwardObservationPlaneLayout {
    /// Compute the padded copy layout for a 4-byte-per-texel observation plane
    /// (`Depth32Float` or `R32Uint`).
    ///
    /// # Errors
    /// Returns [`ForwardObservationRefusal::InvalidDestination`] if extent is empty or overflows limits.
    pub fn new(
        extent: [u32; 2],
        active_rect: [u32; 4],
        format: wgpu::TextureFormat,
        limits: &wgpu::Limits,
    ) -> Result<Self, ForwardObservationRefusal> {
        let [width, height] = extent;
        if width == 0
            || height == 0
            || width > limits.max_texture_dimension_2d
            || height > limits.max_texture_dimension_2d
        {
            return Err(ForwardObservationRefusal::InvalidDestination);
        }
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes_per_row = width
            .checked_mul(4)
            .and_then(|value| value.checked_add(alignment - 1))
            .map(|value| value / alignment * alignment)
            .ok_or(ForwardObservationRefusal::InvalidDestination)?;
        let byte_size = u64::from(bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(ForwardObservationRefusal::InvalidDestination)?;
        if byte_size > limits.max_buffer_size {
            return Err(ForwardObservationRefusal::InvalidDestination);
        }
        Ok(Self {
            extent,
            active_rect,
            bytes_per_row,
            byte_size,
            format,
        })
    }

    /// Validate that `buffer` at `offset` can receive this plane copy.
    ///
    /// # Errors
    /// Returns [`ForwardObservationRefusal::InvalidDestination`] if usage, alignment or size fails.
    pub fn validate_destination(
        self,
        buffer: &wgpu::Buffer,
        offset: u64,
    ) -> Result<(), ForwardObservationRefusal> {
        if !buffer.usage().contains(wgpu::BufferUsages::COPY_DST)
            || !offset.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
        {
            return Err(ForwardObservationRefusal::InvalidDestination);
        }
        let end = offset
            .checked_add(self.byte_size)
            .ok_or(ForwardObservationRefusal::InvalidDestination)?;
        if end > buffer.size() {
            return Err(ForwardObservationRefusal::InvalidDestination);
        }
        Ok(())
    }
}

/// Caller-lent bounded copy destination for one selected main-view frame.
pub struct ForwardObservationDestination<'a> {
    /// Requested layers for this frame.
    pub request: ForwardObservationRequest,
    /// Destination buffer and byte offset for the full `Depth32Float` subresource copy.
    pub depth: Option<(&'a wgpu::Buffer, u64)>,
    /// Destination buffer and byte offset for the full `R32Uint` subresource copy.
    pub identity: Option<(&'a wgpu::Buffer, u64)>,
}

/// Per-frame observation inputs lent to [`crate::synthetic::PreparedSynthetic::encode_with_forward_observation`].
pub struct ForwardObservationFrame<'a> {
    /// Caller-lent bounded copy destination.
    pub destination: ForwardObservationDestination<'a>,
    /// Disjoint code ranges assigned to participating contributors for this frame.
    pub grants: &'a [ForwardIdentityGrant],
}

/// Outcome returned to the caller after admitting or refusing a frame's forward observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForwardObservationResult {
    /// Admitted layers and any refusal reasons.
    pub selection: ForwardObservationSelection,
    /// Full attachment extent `[width, height]`.
    pub attachment_extent: [u32; 2],
    /// Active drawn rectangle `[x, y, width, height]` inside `attachment_extent`.
    pub active_rect: [u32; 4],
    /// Copy layout for the depth plane, when depth was admitted and copied.
    pub depth: Option<ForwardObservationPlaneLayout>,
    /// Copy layout for the identity plane, when identity was admitted and copied.
    pub identity: Option<ForwardObservationPlaneLayout>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forward_observation_selection_limits_usages_and_refusals() {
        assert_eq!(IDENTITY_COLOR_TARGETS, 4);
        assert_eq!(IDENTITY_COLOR_BYTES_PER_SAMPLE, 20);
        assert_eq!(color_bytes_per_sample(&IDENTITY_COLOR_FORMATS), 20);

        let full_usages = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let exact_limits = wgpu::Limits {
            max_color_attachments: 4,
            max_color_attachment_bytes_per_sample: 20,
            ..wgpu::Limits::default()
        };

        // Fits at exactly 4 colour targets and 20 bytes per sample.
        let admitted = select_forward_observation(
            ForwardObservationRequest::DEPTH_AND_IDENTITY,
            &exact_limits,
            full_usages,
            full_usages,
            true,
            true,
        );
        assert!(admitted.depth && admitted.depth_refusal.is_none());
        assert!(admitted.identity && admitted.identity_refusal.is_none());

        // One fewer target declines identity with a reason, leaving depth valid.
        let three_targets = wgpu::Limits {
            max_color_attachments: 3,
            ..exact_limits.clone()
        };
        let refused_targets = select_forward_observation(
            ForwardObservationRequest::DEPTH_AND_IDENTITY,
            &three_targets,
            full_usages,
            full_usages,
            true,
            true,
        );
        assert!(refused_targets.depth && refused_targets.depth_refusal.is_none());
        assert!(!refused_targets.identity);
        assert_eq!(
            refused_targets.identity_refusal,
            Some(ForwardObservationRefusal::ColorAttachmentLimit {
                limit: 3,
                required: 4
            })
        );

        // One fewer byte declines identity with a reason, leaving depth valid.
        let nineteen_bytes = wgpu::Limits {
            max_color_attachment_bytes_per_sample: 19,
            ..exact_limits.clone()
        };
        let refused_bytes = select_forward_observation(
            ForwardObservationRequest::DEPTH_AND_IDENTITY,
            &nineteen_bytes,
            full_usages,
            full_usages,
            true,
            true,
        );
        assert!(refused_bytes.depth && refused_bytes.depth_refusal.is_none());
        assert!(!refused_bytes.identity);
        assert_eq!(
            refused_bytes.identity_refusal,
            Some(ForwardObservationRefusal::ColorAttachmentBytesPerSample {
                limit: 19,
                required: 20
            })
        );

        // Unsupported identity usage declines identity with a reason, leaving depth valid.
        for bad_usage in [
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            wgpu::TextureUsages::COPY_SRC,
            wgpu::TextureUsages::TEXTURE_BINDING,
        ] {
            let refused_usage = select_forward_observation(
                ForwardObservationRequest::DEPTH_AND_IDENTITY,
                &exact_limits,
                full_usages,
                bad_usage,
                true,
                true,
            );
            assert!(refused_usage.depth && refused_usage.depth_refusal.is_none());
            assert!(!refused_usage.identity);
            assert_eq!(
                refused_usage.identity_refusal,
                Some(ForwardObservationRefusal::UnsupportedIdentityFormatUsage)
            );
        }

        // Pipeline layout limit declines identity, leaving depth valid.
        let refused_layout = select_forward_observation(
            ForwardObservationRequest::DEPTH_AND_IDENTITY,
            &exact_limits,
            full_usages,
            full_usages,
            false,
            true,
        );
        assert!(refused_layout.depth && refused_layout.depth_refusal.is_none());
        assert_eq!(
            refused_layout.identity_refusal,
            Some(ForwardObservationRefusal::PipelineLayoutLimit)
        );
    }
}
