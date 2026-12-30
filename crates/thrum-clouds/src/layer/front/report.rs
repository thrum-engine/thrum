/// Statistics from the latest submitted convective sky. These are counts,
/// independent of timestamp availability or the presentation cadence.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrontReport {
    /// Actual selected quality level, including any governor change.
    pub quality: u32,
    /// Trace rectangle in texels, before reconstruction.
    pub extent: [u32; 2],
    /// Number of contributing parcels at this weather tick.
    pub parcels: usize,
    /// Airborne rain concentration at the eye, dimensionless in [0,1].
    pub rain: f32,
    /// Instances submitted for nearby rain. Zero outside the shaft.
    pub streaks: u32,
    /// Bytes written to GPU buffers during this submission.
    pub upload_bytes: u64,
    /// Sum of active ground-row extinction bounds in 1/m, before
    /// erosion and surface affinity. None without a local layer.
    pub ground_peak: Option<f32>,
    /// Wake samples in the current density upload.
    pub air_wakes: usize,
}
