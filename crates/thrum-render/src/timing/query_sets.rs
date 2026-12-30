//! Admission for every timestamp query set created by the frame runtime.

use crate::error::timing::TimingError;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod metal;
#[cfg(all(
    feature = "creation-counters",
    any(target_os = "macos", target_os = "ios")
))]
pub use crate::device::timestamp::{TimestampProbe, TimestampQueryRequestStage};

#[cfg(all(
    feature = "creation-counters",
    any(target_os = "macos", target_os = "ios")
))]
/// Allocate with a caller-provided observer for contention tests.
///
/// # Errors
/// The same capacity, feature and allocation checks as [`create_timestamp_query_set`].
pub fn observed_timestamp_query_set(
    device: &wgpu::Device,
    label: &str,
    count: u32,
    witness: &TimestampProbe,
) -> Result<wgpu::QuerySet, TimingError> {
    let [query] = allocate(device, label, [count], Some(witness))?;
    Ok(query)
}

/// Allocate a timestamp query set on a device with timestamp queries enabled.
/// Use this for all timestamp allocations that share a process with the frame
/// runtime. On Metal it serializes admission and creation with other callers.
///
/// # Errors
///
/// Returns an error for an invalid count, a device without timestamp queries,
/// or insufficient Metal counter sample buffers in the process.
pub fn create_timestamp_query_set(
    device: &wgpu::Device,
    label: &str,
    count: u32,
) -> Result<wgpu::QuerySet, TimingError> {
    let [query] = allocate(
        device,
        label,
        [count],
        #[cfg(all(
            feature = "creation-counters",
            any(target_os = "macos", target_os = "ios")
        ))]
        None,
    )?;
    Ok(query)
}

pub(super) fn allocate<const N: usize>(
    device: &wgpu::Device,
    label: &str,
    counts: [u32; N],
    #[cfg(all(
        feature = "creation-counters",
        any(target_os = "macos", target_os = "ios")
    ))]
    probe: Option<&TimestampProbe>,
) -> Result<[wgpu::QuerySet; N], TimingError> {
    if counts
        .iter()
        .any(|count| !(1..=wgpu::QUERY_SET_MAX_QUERIES).contains(count))
    {
        return Err(TimingError::InvalidCapacity);
    }
    if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return Err(TimingError::TimestampQueriesUnavailable);
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    let _admission = metal::admit(
        device,
        &counts,
        #[cfg(feature = "creation-counters")]
        probe,
    )?;

    Ok(counts.map(|count| {
        device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some(label),
            ty: wgpu::QueryType::Timestamp,
            count,
        })
    }))
}
