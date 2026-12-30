use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2::rc::autoreleasepool;
use objc2_metal::{MTLCounterSampleBufferDescriptor, MTLCounterSet, MTLDevice, MTLStorageMode};

#[cfg(feature = "creation-counters")]
use crate::device::timestamp::{TimestampProbe, TimestampQueryRequestStage};
use crate::error::timing::TimingError;

static ADMISSION: Mutex<()> = Mutex::new(());

#[expect(
    unsafe_code,
    reason = "Trial allocation on a retained Metal device using the same valid sample counts as wgpu"
)]
pub(super) fn admit<const N: usize>(
    device: &wgpu::Device,
    counts: &[u32; N],
    #[cfg(feature = "creation-counters")] probe: Option<&TimestampProbe>,
) -> Result<Option<MutexGuard<'static, ()>>, TimingError> {
    // SAFETY: The guard keeps the device live for the trial. We only allocate
    // independent temporary buffers, with no changes to wgpu's resources.
    let Some(native) = (unsafe { device.as_hal::<wgpu::hal::api::Metal>() }) else {
        return Ok(None);
    };
    // Avoid holding a wgpu HAL guard while waiting on another requester or
    // when making the subsequent wgpu calls.
    let raw = native.raw_device().clone();
    drop(native);

    #[cfg(feature = "creation-counters")]
    if let Some(observer) = probe {
        observer.notify(TimestampQueryRequestStage::Waiting);
    }
    let admission = ADMISSION.lock().unwrap_or_else(PoisonError::into_inner);
    autoreleasepool(|_| {
        let sets = raw
            .counterSets()
            .ok_or(TimingError::TimestampQueriesUnavailable)?;
        let timestamp = sets
            .iter()
            .find(|set| &*set.name() == objc2_foundation::ns_string!("timestamp"))
            .ok_or(TimingError::TimestampQueriesUnavailable)?;
        let descriptor = MTLCounterSampleBufferDescriptor::new();
        descriptor.setCounterSet(Some(&timestamp));
        descriptor.setStorageMode(MTLStorageMode::Shared);
        let mut trial = [const { None }; N];
        for (place, &count) in trial.iter_mut().zip(counts) {
            // SAFETY: Admission has already checked the count against the
            // same limits used for the subsequent wgpu timestamp query set.
            unsafe { descriptor.setSampleCount(count as usize) };
            let buffer = raw
                .newCounterSampleBufferWithDescriptor_error(&descriptor)
                .map_err(|_| TimingError::TimestampQuerySetsExhausted)?;
            *place = Some(buffer);
        }
        Ok(())
    })?;
    #[cfg(feature = "creation-counters")]
    if let Some(observer) = probe {
        observer.notify(TimestampQueryRequestStage::Admitted);
    }
    Ok(Some(admission))
}
