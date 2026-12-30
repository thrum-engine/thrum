//! A scene may start with submitted immutable products from other worlds. It must still
//! resolve its own publication and validate every use. No previous head, demand, mutable row,
//! placement tint, remote source or font-size decision travels with these products.

use super::Loader;
use super::resident::{Confirmed, Demand, ResidentSet};
use crate::ray_mesh::RayDemand;
use thrum_render::{
    device::{DeviceGeneration, DevicePool, PoolLease, ProductSerial},
    memory::MemoryTally,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Streams {
    indirect: bool,
    mesh_stages: bool,
    rays: RayDemand,
}

struct Reusable {
    streams: Streams,
    products: Confirmed,
}

/// The world borrows from one generation for the lifetime of the scene, including across
/// pipeline and surface changes. The device keeps only a bounded set after its last draw.
pub(crate) struct Residency {
    pool: DevicePool,
    streams: Streams,
    live: Option<PoolLease<Reusable>>,
}

impl Residency {
    pub(crate) fn new(pool: DevicePool, loader: &Loader) -> Self {
        Self {
            pool,
            streams: Streams {
                indirect: loader.indirect,
                mesh_stages: loader.mesh_stage_limits.is_some(),
                rays: loader.rays,
            },
            live: None,
        }
    }

    pub(crate) fn device(&self) -> &DeviceGeneration {
        self.pool.generation()
    }

    /// The material program is already resident. It shares the device's
    /// publication order without displacing reusable geometry or maps.
    pub(crate) fn publish_material(&self) -> ProductSerial {
        self.pool.publish_unpooled()
    }

    pub(crate) fn start(&self) -> Confirmed {
        let mut next = Confirmed::default();
        for lease in self.pool.recent::<Reusable>().into_iter().rev() {
            let Some(reusable) = lease.get(self.device()) else {
                continue;
            };
            let source = &reusable.products;
            if self.streams.rays.colours() {
                next.hit_colours.include(&source.hit_colours);
            }
            if reusable.streams == self.streams {
                next.meshes.extend(
                    source
                        .meshes
                        .iter()
                        .map(|(key, value)| (*key, std::sync::Arc::clone(value))),
                );
            }
            next.textures.extend(
                source
                    .textures
                    .iter()
                    .map(|(key, value)| (*key, std::sync::Arc::clone(value))),
            );
            next.skins.extend(
                source
                    .skins
                    .iter()
                    .map(|(key, value)| (key.clone(), std::sync::Arc::clone(value))),
            );
            next.details.extend(
                source
                    .details
                    .iter()
                    .map(|(key, value)| (*key, value.clone())),
            );
        }
        next
    }

    /// The frame just submitted the upload. A prepared, refused or abandoned set never gets here.
    pub(crate) fn publish(&mut self, set: &ResidentSet) -> ProductSerial {
        let mut products = Confirmed::for_set(set);
        products.head = None;
        products.demand = Demand::default();
        products.rows.clear();
        products.fonts.clear();
        products.row_base_colours.clear();
        let mut held = MemoryTally::default();
        for texture in products.textures.values() {
            held.texture("images", &texture.texture);
        }
        for mesh in products.meshes.values() {
            for buffer in [&mesh.positions, &mesh.attributes, &mesh.indices]
                .into_iter()
                .chain(mesh.material_attributes.iter())
                .chain(mesh.ranges.iter())
                .chain(mesh.bounds.iter())
                .chain(mesh.mesh_stage_streams.iter().flatten())
            {
                held.buffer("geometry", buffer);
            }
            if mesh.ray_mesh.is_some() {
                // A portable charge for the acceleration structure. Metal's working set
                // measurement remains the authority for preparing a second scene.
                held.bytes("ray geometry", mesh.positions.size() + mesh.indices.size());
            }
        }
        for skin in products.skins.values() {
            skin.tally(&mut held);
        }
        let bytes = held.finish("immutable products", None).bytes();
        let lease = self.pool.publish(
            Reusable {
                streams: self.streams,
                products,
            },
            bytes,
        );
        let serial = lease.serial();
        self.live = Some(lease);
        serial
    }
}
