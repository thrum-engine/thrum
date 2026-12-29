//! Copy format, row pitch and storage shared by every colour and depth capture.

use crate::{error::RenderError, records::EXPOSURE_SAMPLE_BYTES};

/// Prepared engine texture copied by the submitted-image tap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CaptureSource {
    /// Final tone-mapped, sRGB-encoded RGBA8 engine output.
    #[default]
    Sdr,
    /// Display-linear RGBA16Float copied from the written EDR drawable.
    Edr,
    /// Pre-tone scene-linear RGBA16Float, including the prepared star composite.
    SceneLinear,
    /// Labelled copy/select diagnostic output, never an ordinary scene baseline.
    NativeOutput,
    /// Labelled copy/select next history for this submitted candidate.
    NativeHistory,
}

impl CaptureSource {
    /// Stored bytes per pixel, including alpha.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Sdr => 4,
            Self::Edr | Self::SceneLinear | Self::NativeOutput | Self::NativeHistory => 8,
        }
    }
}

/// Row pitch in the mapped buffer. Keep the wide result when estimating rejected requests.
pub(super) fn padded_bytes(width: u32, texel_bytes: u32) -> u64 {
    (u64::from(width) * u64::from(texel_bytes))
        .next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))
}

impl CaptureSource {
    /// Each staging slot holds aligned rows and exposure. The CPU keeps only the texels.
    pub(crate) fn buffer_bytes(self, [width, height]: [u32; 2]) -> (u64, u64) {
        let row = u64::from(width) * u64::from(self.bytes_per_pixel());
        let padded = padded_bytes(width, self.bytes_per_pixel());
        (
            padded
                .saturating_mul(u64::from(height))
                .saturating_add(EXPOSURE_SAMPLE_BYTES),
            row.saturating_mul(u64::from(height)),
        )
    }
}

/// A copy's image, encoded format and device row pitch travel together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaptureLayout {
    extent: [u32; 2],
    source: CaptureSource,
    row_bytes: u32,
}

impl CaptureLayout {
    pub(crate) fn for_extent(extent: [u32; 2], source: CaptureSource) -> Result<Self, RenderError> {
        let row_bytes = u32::try_from(padded_bytes(extent[0], source.bytes_per_pixel()))
            .map_err(|_| RenderError::TargetExtent)?;
        Ok(Self {
            extent,
            source,
            row_bytes,
        })
    }

    pub(crate) fn new(
        extent: [u32; 2],
        source: CaptureSource,
        limits: &wgpu::Limits,
    ) -> Result<Self, RenderError> {
        let layout = Self::for_extent(extent, source)?;
        layout.validate(limits)?;
        Ok(layout)
    }

    pub(crate) fn validate(self, limits: &wgpu::Limits) -> Result<(), RenderError> {
        if self
            .extent
            .into_iter()
            .any(|side| side == 0 || side > limits.max_texture_dimension_2d)
            || self.staging_bytes() > limits.max_buffer_size
        {
            return Err(RenderError::TargetExtent);
        }
        Ok(())
    }

    pub(crate) fn extent(self) -> [u32; 2] {
        self.extent
    }
    pub(crate) fn source(self) -> CaptureSource {
        self.source
    }

    pub(super) fn row_bytes(self) -> u32 {
        self.row_bytes
    }

    pub(crate) fn staging_bytes(self) -> u64 {
        // The aligned pitch is a u32. Even the largest pitch and height leave room for the sample.
        u64::from(self.row_bytes) * u64::from(self.extent[1]) + EXPOSURE_SAMPLE_BYTES
    }
}
