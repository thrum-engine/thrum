//! Only a submitted scene lends its immutable pipelines to later scenes.
//! Scene buffers, bind groups, shader modules and live reload owners never enter the pool.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use super::{
    pool::{DevicePool, PoolLease},
    preparation_inputs::Layout,
    program::{Made, Program},
};

pub(super) type Description = Program<Option<Arc<str>>, Arc<Layout>>;

/// Hash the WGSL once per request. A hit still compares the complete program.
#[derive(PartialEq, Eq)]
struct Key {
    hash: u64,
    program: Description,
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

impl Key {
    fn new(program: Description) -> Option<Self> {
        if !program.explicit() || program.modules().any(Option::is_none) {
            return None;
        }
        let mut hash = DefaultHasher::new();
        program.hash(&mut hash);
        Some(Self {
            hash: hash.finish(),
            program,
        })
    }

    /// The driver does not expose a pipeline's allocation. Charge each stage its
    /// full source length, even when two stages share an allocation.
    fn bytes(&self) -> u64 {
        let sources = self
            .program
            .modules()
            .flatten()
            .map(|text| text.len() as u64);
        sources.fold(size_of::<(Self, Made)>() as u64, u64::saturating_add)
    }
}

#[derive(Default)]
struct Products(HashMap<Key, Made>);

#[derive(Default)]
struct Pending {
    used: Vec<PoolLease<Products>>,
    fresh: Products,
}

pub(super) struct Session {
    pool: DevicePool,
    pending: Mutex<Pending>,
}

impl Session {
    fn lock(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn raster(
        &self,
        program: Description,
        build: impl FnOnce() -> wgpu::RenderPipeline,
    ) -> wgpu::RenderPipeline {
        match self.get(program, || Made::Render(build())) {
            Made::Render(pipeline) => pipeline,
            Made::Compute(_) => unreachable!("a raster descriptor yields a render pipeline"),
        }
    }

    pub(super) fn compute(
        &self,
        program: Description,
        build: impl FnOnce() -> wgpu::ComputePipeline,
    ) -> wgpu::ComputePipeline {
        match self.get(program, || Made::Compute(build())) {
            Made::Compute(pipeline) => pipeline,
            Made::Render(_) => unreachable!("a compute descriptor yields a compute pipeline"),
        }
    }

    fn get(&self, program: Description, build: impl FnOnce() -> Made) -> Made {
        // A cloned site can still hold this preparation after the device
        // changes. Its private candidates have no pool lease to check yet.
        if self.pool.generation().is_retired() {
            return build();
        }
        let Some(key) = Key::new(program) else {
            return build();
        };
        if let Some(hit) = self.lock().fresh.0.get(&key) {
            return hit.clone();
        }
        // A scene can wait indefinitely for its first model. Only the groups it
        // actually uses may outlive eviction. Retirement closes new borrows.
        for lease in self.pool.recent::<Products>() {
            if let Some(made) = lease
                .get(self.pool.generation())
                .and_then(|products| products.0.get(&key))
                .cloned()
            {
                let mut pending = self.lock();
                if !pending
                    .used
                    .iter()
                    .any(|held| held.serial() == lease.serial())
                {
                    pending.used.push(lease);
                }
                return made;
            }
        }
        // Compilation can run callbacks. Neither the pool nor the preparation
        // lock may be held across the driver call.
        let made = build();
        self.lock().fresh.0.insert(key, made.clone());
        made
    }
}

/// A scene's pipeline leases. Dropping this before submission discards every
/// candidate. The scene's cloned sites record only until its first submission.
#[derive(Default)]
pub struct PipelineResidency {
    pending: Option<Arc<Session>>,
    leases: Vec<PoolLease<Products>>,
}

impl PipelineResidency {
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "single threaded WebGPU uses the same scene preparation as native devices"
        )
    )]
    pub(super) fn begin(pool: &DevicePool) -> (Self, Weak<Session>) {
        let pending = Arc::new(Session {
            pool: pool.clone(),
            pending: Mutex::new(Pending::default()),
        });
        let handle = Arc::downgrade(&pending);
        (
            Self {
                pending: Some(pending),
                leases: Vec::new(),
            },
            handle,
        )
    }

    /// Publish once, after validation and the first submitted draw. Keep the
    /// used leases for the lifetime of the scene, even through a pool trim.
    pub fn submitted(&mut self) {
        let Some(session) = self.pending.take() else {
            return;
        };
        let mut pending = session.lock();
        self.leases = std::mem::take(&mut pending.used);
        let fresh = std::mem::take(&mut pending.fresh);
        drop(pending);
        if !fresh.0.is_empty() {
            let bytes = fresh.0.keys().map(Key::bytes).fold(0, u64::saturating_add);
            self.leases.push(session.pool.publish(fresh, bytes));
        }
    }
}

#[cfg(test)]
mod tests;
