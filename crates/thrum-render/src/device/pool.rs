//! Residency belongs to the device generation. A published group of immutable products can
//! be borrowed by several worlds. The cache holds recent groups, independently of live leases.
//! No pending upload, command encoder, mutable view target or device context belongs in a group.

use std::{
    any::Any,
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Identity survives clones. Independent wgpu instances can reuse both raw IDs and generation
/// numbers, so neither of those alone can authorize reusing GPU objects.
#[derive(Clone, Debug)]
pub struct DeviceGeneration {
    retired: Arc<AtomicBool>,
}

impl DeviceGeneration {
    // A loss callback can close borrowing immediately, without taking a
    // renderer lock or dropping GPU objects on the callback thread.
    pub(crate) fn close(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(crate) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }
}

impl PartialEq for DeviceGeneration {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.retired, &other.retired)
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

    /// Only the live generation can start a borrow. Retirement leaves references
    /// already held by submitted work valid until their leases are released.
    #[must_use]
    pub fn get(&self, device: &DeviceGeneration) -> Option<&T> {
        (self.device == *device && !device.is_retired()).then_some(&self.product)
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
    queue: VecDeque<Entry>,
}

impl Cache {
    // At most this many whole publications. The byte limit also applies to a single group.
    // Product lookup within each group uses its producer's immutable content keys.
    const GROUPS: usize = 32;

    fn next_serial(&mut self) -> ProductSerial {
        self.last = self.last.checked_add(1).expect("exhausted product serials");
        ProductSerial(self.last)
    }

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
            device: DeviceGeneration {
                retired: Arc::new(AtomicBool::new(false)),
            },
            cache: Arc::new(Mutex::new(Cache {
                limit,
                bytes: 0,
                last: 0,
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
    /// After retirement the returned lease retains its serial but cannot be read.
    ///
    /// # Panics
    /// Publishing more than u64::MAX groups on one device exhausts its serial numbers.
    #[must_use]
    pub fn publish<T: Any + wgpu::WasmNotSendSync>(&self, product: T, bytes: u64) -> PoolLease<T> {
        let product = Arc::new(product);
        let mut cache = self.cache();
        let lease = PoolLease {
            device: self.device.clone(),
            serial: cache.next_serial(),
            product,
        };
        let limit = cache.limit;
        if !self.device.is_retired() && bytes <= limit {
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

    /// Identify a submitted replacement with no reusable allocation, such
    /// as a live material program. It occupies no space in the cache.
    ///
    /// # Panics
    /// More than u64::MAX publications on one device exhaust its serial numbers.
    #[must_use]
    pub fn publish_unpooled(&self) -> ProductSerial {
        self.cache().next_serial()
    }

    /// Newest eligible publications first. Filtering and any resource creation happen after
    /// returning, without holding the pool lock.
    #[must_use]
    pub fn recent<T: Any + wgpu::WasmNotSendSync>(&self) -> Vec<PoolLease<T>> {
        let cache = self.cache();
        if self.device.is_retired() {
            return Vec::new();
        }
        cache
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
        self.device.close();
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
    fn a_material_promotion_uses_the_same_clock_without_evicting_any_group() {
        let device = DevicePool::new(16);
        let scene = device.clone();
        let first = scene.publish("morning", 8);
        let mut serial = first.serial();
        for _ in 0..64 {
            let next = device.publish_unpooled();
            assert!(next > serial);
            serial = next;
        }
        let second = scene.publish("night", 8);
        assert!(second.serial() > serial);
        assert_eq!(scene.retained_bytes(), 16);
        let retained = scene.recent::<&str>();
        assert_eq!(retained.len(), 2);
        assert_eq!(retained[1].serial(), first.serial());
    }

    #[test]
    fn retirement_closes_new_lookups_without_disturbing_earlier_reads() {
        let pool = DevicePool::new(16);
        let key = pool.generation().clone();
        let submitted = pool.publish(5_u32, 4);
        let snapshot = pool.recent::<u32>();
        let held = submitted.clone();
        let reading = held.get(&key).expect("live when borrowed");
        pool.clone().retire();
        assert_eq!(*reading, 5);
        assert_eq!(&key, pool.generation());
        assert_eq!(submitted.get(&key), None);
        assert_eq!(snapshot[0].get(pool.generation()), None);
        assert_eq!(held.get(&key), None);
        let next = DevicePool::new(16);
        assert_ne!(&key, next.generation());
        assert_eq!(next.publish(6_u32, 4).get(next.generation()), Some(&6));
    }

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
        assert_eq!(second.get(neighbour.generation()), Some(&"night"));
        let third = neighbour.publish(9_u32, 4);
        device.retire();
        let late = neighbour.publish(23_u32, 4);
        assert!(late.serial() > third.serial());
        assert_eq!(late.get(neighbour.generation()), None);
        assert!(device.recent::<u32>().is_empty());
        assert!(neighbour.recent::<&str>().is_empty());
    }
}
