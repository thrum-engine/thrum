//! Residency belongs to the device generation. A published group of immutable products can
//! be borrowed by several worlds. The cache holds recent groups, independently of live leases.
//! No pending upload, command encoder, mutable view target or device context belongs in a group.

use std::{
    any::Any,
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Identity survives clones. Independent wgpu instances can reuse both raw IDs and generation
/// numbers, so neither of those alone can authorize reusing GPU objects.
#[derive(Clone, Debug)]
pub struct DeviceGeneration(Arc<()>);

impl PartialEq for DeviceGeneration {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for DeviceGeneration {}

/// A submitted product publication within one device generation. Zero is never issued.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ProductSerial(u64);

/// A strong reference for the lifetime of a scene. Dropping cache ownership does not revoke
/// submitted work. A different device can never read a lease.
#[derive(Debug)]
pub struct PoolLease<T> {
    device: DeviceGeneration,
    serial: ProductSerial,
    product: Arc<T>,
}

impl<T> Clone for PoolLease<T> {
    fn clone(&self) -> Self {
        Self {
            device: self.device.clone(),
            serial: self.serial,
            product: Arc::clone(&self.product),
        }
    }
}

impl<T> PoolLease<T> {
    /// Identity of the publication, even if a replacement has the same number of rows.
    #[must_use]
    pub const fn serial(&self) -> ProductSerial {
        self.serial
    }

    /// Access requires the live device identity at the point of use.
    #[must_use]
    pub fn get(&self, device: &DeviceGeneration) -> Option<&T> {
        (self.device == *device).then_some(&self.product)
    }
}

trait Retained: Any + wgpu::WasmNotSendSync {}
impl<T: Any + wgpu::WasmNotSendSync> Retained for T {}

struct Entry {
    bytes: u64,
    lease: Box<dyn Retained>,
}

struct Cache {
    limit: u64,
    bytes: u64,
    last: u64,
    retired: bool,
    queue: VecDeque<Entry>,
}

impl Cache {
    // At most this many whole publications. The byte limit also applies to a single group.
    // Product lookup within each group uses its producer's immutable content keys.
    const GROUPS: usize = 32;

    fn trim(&mut self, to: u64) -> Vec<Entry> {
        let mut removed = Vec::new();
        while self.bytes > to || self.queue.len() > Self::GROUPS {
            let Some(entry) = self.queue.pop_front() else {
                break;
            };
            self.bytes -= entry.bytes;
            removed.push(entry);
        }
        removed
    }
}

/// Storage shared by every world and replacement candidate on this generation. The lock is
/// taken at publication, scene entry and retirement. Drawing and lease reads never take it.
#[derive(Clone)]
pub struct DevicePool {
    device: DeviceGeneration,
    cache: Arc<Mutex<Cache>>,
}

impl fmt::Debug for DevicePool {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.debug_struct("DevicePool")
            .field("retained_bytes", &self.retained_bytes())
            .finish_non_exhaustive()
    }
}

impl DevicePool {
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "single threaded WebGPU uses the same generation ownership as native devices"
        )
    )]
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            device: DeviceGeneration(Arc::new(())),
            cache: Arc::new(Mutex::new(Cache {
                limit,
                bytes: 0,
                last: 0,
                retired: false,
                queue: VecDeque::new(),
            })),
        }
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Unforgeable identity for checking leases.
    #[must_use]
    pub const fn generation(&self) -> &DeviceGeneration {
        &self.device
    }

    /// Adopt a group only once its upload has been submitted. An over-budget group can still
    /// be leased by that scene but does not displace other cached content.
    ///
    /// # Panics
    /// Publishing more than u64::MAX groups on one device exhausts its serial numbers.
    #[must_use]
    pub fn publish<T: Any + wgpu::WasmNotSendSync>(&self, product: T, bytes: u64) -> PoolLease<T> {
        let product = Arc::new(product);
        let mut cache = self.cache();
        cache.last = cache
            .last
            .checked_add(1)
            .expect("exhausted product serials");
        let lease = PoolLease {
            device: self.device.clone(),
            serial: ProductSerial(cache.last),
            product,
        };
        let limit = cache.limit;
        if !cache.retired && bytes <= limit {
            cache.bytes += bytes;
            cache.queue.push_back(Entry {
                bytes,
                lease: Box::new(lease.clone()),
            });
            let evicted = cache.trim(limit);
            drop(cache);
            drop(evicted);
        }
        lease
    }

    /// Newest eligible publications first. Filtering and any resource creation happen after
    /// returning, without holding the pool lock.
    #[must_use]
    pub fn recent<T: Any + wgpu::WasmNotSendSync>(&self) -> Vec<PoolLease<T>> {
        self.cache()
            .queue
            .iter()
            .rev()
            .filter_map(|entry| {
                let erased: &dyn Any = entry.lease.as_ref();
                erased.downcast_ref::<PoolLease<T>>().cloned()
            })
            .collect()
    }

    /// Retained charge, including entries that are still held by a live scene.
    #[must_use]
    pub fn retained_bytes(&self) -> u64 {
        self.cache().bytes
    }

    /// Under memory pressure release the oldest ownership first. Leases in flight stay valid.
    pub fn trim(&self, budget: u64) {
        let released = self.cache().trim(budget);
        drop(released);
    }

    /// Drop every cache reference in one operation and close this generation to late uploads.
    pub(crate) fn retire(&self) {
        let mut cache = self.cache();
        cache.retired = true;
        cache.bytes = 0;
        let old = std::mem::take(&mut cache.queue);
        drop(cache);
        drop(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_publications_keep_live_leases_and_never_cross_device_loss() {
        let device = DevicePool::new(16);
        let neighbour = device.clone();
        let other = DevicePool::new(16);
        let first = device.publish("morning", 12);
        let second = neighbour.publish("night", 8);
        assert!(first.serial() < second.serial());
        assert_eq!(device.retained_bytes(), 8);
        assert_eq!(first.get(device.generation()), Some(&"morning"));
        assert!(first.get(other.generation()).is_none());
        assert!(other.recent::<&str>().is_empty());
        assert!(neighbour.recent::<u32>().is_empty());
        let heavy = device.publish(45_u32, 24);
        assert_eq!(heavy.get(device.generation()), Some(&45));
        assert_eq!(device.recent::<&str>()[0].serial(), second.serial());
        neighbour.trim(0);
        assert_eq!(device.retained_bytes(), 0);
        let _third = neighbour.publish(9_u32, 4);
        device.retire();
        let _late = neighbour.publish(23_u32, 4);
        assert!(device.recent::<u32>().is_empty());
        assert!(neighbour.recent::<&str>().is_empty());
    }
}
