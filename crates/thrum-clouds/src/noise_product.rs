//! Only the initialized, read-only noise volumes can cross a scene boundary.
//! The weather map, camera targets and initialization commands stay with their owners.

use crate::noise::{DETAIL_SIZE, Noise, SHAPE_SIZE};
use thrum_render::{
    contribution::{EffectAccess, SceneSurface},
    device::{DeviceGeneration, DevicePool, PipelineDevice, PoolLease},
    graph::{ResourceDescriptor, ResourceScope},
};

// The format, filtering and mip chain are fixed by Noise::new. Keep the exact
// built-in program in the key. Watched shaders and trials always run the bake.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Recipe {
    program: &'static str,
    entry: &'static str,
    seed: u32,
    size: u32,
}

struct Product {
    recipe: Recipe,
    samples: Noise,
}

struct Pending {
    device: PipelineDevice,
    pool: DevicePool,
    recipe: Recipe,
}

enum Residency {
    Private,
    Pending(Box<Pending>),
    Shared { _lease: PoolLease<Product> },
}

pub(crate) struct PreparedNoise {
    samples: Noise,
    residency: Residency,
}

impl PreparedNoise {
    // A prepared reader may bind or describe the product. Keep the underlying
    // Noise private because its preparation writes every level of the texture.
    pub(crate) fn bind(&self, binding: u32) -> wgpu::BindGroupEntry<'_> {
        self.samples.bind(binding)
    }

    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.samples.sampler
    }

    pub(crate) fn resource(&self) -> (ResourceDescriptor, ResourceScope) {
        self.samples.resource()
    }

    pub(crate) fn read(&self, resource: usize) -> EffectAccess {
        self.samples.read(resource)
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.samples.bytes()
    }

    pub(crate) fn tally(&self, tally: &mut thrum_render::memory::MemoryTally) {
        self.samples.tally(tally);
    }

    /// A replacement may prepare bindings while the accepted layer still owns
    /// the one pending publication or lease. Installation transfers that owner.
    pub(crate) fn for_rebuild(&self) -> Self {
        Self {
            samples: self.samples.clone(),
            residency: Residency::Private,
        }
    }

    /// The initialization can sit in a candidate until the first accepted
    /// queue submission. Neither installation nor recording proves it ran.
    pub(crate) fn submitted(&mut self) {
        let Residency::Pending(pending) = &self.residency else {
            return;
        };
        self.residency = if pending.device.can_share_baked_products(&pending.pool) {
            let product = Product {
                recipe: pending.recipe,
                samples: self.samples.clone(),
            };
            Residency::Shared {
                _lease: pending.pool.publish(product, self.samples.bytes()),
            }
        } else {
            Residency::Private
        };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct NoiseSite<'a> {
    device: &'a PipelineDevice,
    pool: Option<&'a DevicePool>,
}

impl<'a> NoiseSite<'a> {
    pub(crate) fn standalone(device: &'a PipelineDevice) -> Self {
        Self { device, pool: None }
    }

    pub(crate) fn scene(surface: &'a SceneSurface<'_>) -> Self {
        Self::new(surface.device, surface.pool, surface.device_key)
    }

    pub(crate) fn new(
        device: &'a PipelineDevice,
        pool: &'a DevicePool,
        key: &DeviceGeneration,
    ) -> Self {
        Self {
            device,
            pool: (pool.generation() == key).then_some(pool),
        }
    }

    pub(crate) fn device(self) -> &'a PipelineDevice {
        self.device
    }

    pub(crate) fn shape(
        self,
        seed: u32,
        label: &str,
    ) -> (PreparedNoise, Option<wgpu::CommandBuffer>) {
        self.prepare(seed, SHAPE_SIZE, "shape", label)
    }

    pub(crate) fn detail(self, seed: u32) -> (PreparedNoise, Option<wgpu::CommandBuffer>) {
        self.prepare(seed, DETAIL_SIZE, "detail", "cloud detail noise")
    }

    fn prepare(
        self,
        seed: u32,
        size: u32,
        entry: &'static str,
        label: &str,
    ) -> (PreparedNoise, Option<wgpu::CommandBuffer>) {
        let recipe = Recipe {
            program: include_str!("noise.wgsl"),
            entry,
            seed,
            size,
        };
        let pool = self
            .pool
            .filter(|pool| self.device.can_share_baked_products(pool));
        if let Some(pool) = pool {
            for lease in pool.recent::<Product>() {
                if let Some(product) = lease.get(pool.generation())
                    && product.recipe == recipe
                {
                    return (
                        PreparedNoise {
                            samples: product.samples.clone(),
                            residency: Residency::Shared { _lease: lease },
                        },
                        None,
                    );
                }
            }
        }
        let samples = Noise::new(self.device, size, label);
        let command = samples.prepare(self.device, seed, entry);
        let residency = pool.map_or(Residency::Private, |pool| {
            Residency::Pending(Box::new(Pending {
                device: self.device.clone(),
                pool: pool.clone(),
                recipe,
            }))
        });
        (PreparedNoise { samples, residency }, Some(command))
    }
}
