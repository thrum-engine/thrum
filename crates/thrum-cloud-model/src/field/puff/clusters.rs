//! Reuse a site and its neighbours for rays through the same heaped field.
use super::shape::{HeapedCell, HeapedShape};
use std::sync::{OnceLock, PoisonError, RwLock, RwLockWriteGuard};

/// Power of the ordinary, uneroded heaped profile.
pub const HEAPED_FIRM_POWER: f64 = 0.6;

pub(super) struct Cluster {
    pub(super) cell: HeapedCell,
    pub(super) shape: HeapedShape,
}

impl Cluster {
    pub(super) fn contains_column(&self, air: [f64; 2]) -> bool {
        let centre = self.cell.cell.centre;
        (air[0] - centre[0]).powi(2) + (air[1] - centre[1]).powi(2) < self.shape.reach.powi(2)
    }

    /// Height of the cell's top at its present strength.
    pub(super) fn top(&self) -> f64 {
        self.shape.top + self.cell.lift(&self.shape)
    }

    pub(super) fn profile(&self, air: [f64; 2], height: f64, fade: f64) -> f64 {
        let lift = self.cell.lift(&self.shape);
        self.shape
            .spheres
            .iter()
            .map(|puff| {
                let centre = puff.centre[1] + lift;
                let distance_squared =
                    puff.horizontal_distance_squared(air) + (height - centre).powi(2);
                interior(puff.radius, distance_squared)
            })
            .fold(0.0, f64::max)
            .min(height)
            .min(fade)
            / fade
    }
}

pub(super) fn interior(radius: f64, distance_squared: f64) -> f64 {
    let inside = radius.powi(2) - distance_squared;
    if inside > 0.0 {
        inside / (radius + distance_squared.sqrt())
    } else {
        0.0
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Key {
    pub(super) fade: f64,
    pub(super) site: [i64; 2],
    pub(super) time: f64,
    pub(super) coverage: f64,
    pub(super) share: f64,
}

struct CachedClusters {
    key: Key,
    clusters: Vec<Cluster>,
}

// The coarsest game map crosses about ninety sites per row. Let the scan
// retain that row of neighbourhoods for the next row in the same sites.
const CACHE_SLOTS: u16 = 256;
type Slot = RwLock<Option<CachedClusters>>;

#[derive(Default)]
pub(in crate::field) struct Neighbourhoods(OnceLock<Box<[Slot]>>);

impl Neighbourhoods {
    pub(super) fn evaluate<R>(
        &self,
        key: Key,
        build: impl FnOnce() -> Vec<Cluster>,
        evaluate: impl FnOnce(&[Cluster]) -> R,
    ) -> R {
        let slot = usize::try_from(
            key.site[0]
                .wrapping_add(17_i64.wrapping_mul(key.site[1]))
                .rem_euclid(i64::from(CACHE_SLOTS)),
        )
        .expect("nonnegative cache slot");
        let lanes = self
            .0
            .get_or_init(|| (0..CACHE_SLOTS).map(|_| RwLock::new(None)).collect());
        let lane = &lanes[slot];
        let read = lane.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = read.as_ref().filter(|cached| cached.key == key) {
            return evaluate(&cached.clusters);
        }
        drop(read);
        // Another ray may have filled the same site while this reader waited.
        let mut write = lane.write().unwrap_or_else(PoisonError::into_inner);
        if write.as_ref().is_none_or(|cached| cached.key != key) {
            *write = Some(CachedClusters {
                key,
                clusters: build(),
            });
        }
        let read = RwLockWriteGuard::downgrade(write);
        evaluate(&read.as_ref().expect("populated cache entry").clusters)
    }
}

pub(super) fn firm(profile: f64) -> f64 {
    profile.clamp(0.0, 1.0).powf(HEAPED_FIRM_POWER)
}
