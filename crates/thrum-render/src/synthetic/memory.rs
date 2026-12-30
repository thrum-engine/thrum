//! What a prepared scene and its frame targets hold on the GPU.

use super::{OffscreenTarget, PreparedSynthetic};
use crate::memory::{MemoryHeld, MemoryTally};

impl OffscreenTarget {
    /// Attachments released by dropping the frame slots, excluding persistent
    /// histories, feature resources and camera-independent shadows.
    pub(crate) fn tally_transient(&self, tally: &mut MemoryTally) {
        let named = [
            ("depth", Some(&self.plan.ids.depth)),
            ("scene light", Some(&self.plan.ids.scene)),
            ("motion", Some(&self.plan.ids.motion)),
            ("reactive mask", Some(&self.plan.ids.reactive)),
            ("display output", Some(&self.plan.ids.output)),
        ];
        for (name, resource) in named {
            if let Some(texture) = resource.and_then(|id| self.textures.texture(id)) {
                tally.texture(name, texture);
            }
        }
    }

    /// Count this target's textures. Slots share their histories, which count once.
    pub(crate) fn tally(&self, tally: &mut MemoryTally) {
        self.tally_transient(tally);
        if let Some(sun) = &self.shadow {
            tally.texture("Sun shadow maps", sun.array_view.texture());
        }
        if let Some(heights) = &self.air_shadow {
            tally.texture("air shadow", heights);
        }
        for texture in self.textures.allocated() {
            tally.texture("work textures", texture);
        }
        if let Some((texture, _)) = &self.day_depth {
            tally.texture("depth", texture);
        }
        if let Some(texture) = self.identity_texture() {
            tally.texture("identity", texture);
        }
        if let Some(taau) = &self.taau {
            taau.tally(tally);
        }
        if let Some(occlusion) = &self.screen_occlusion {
            occlusion.tally(tally);
        }
        if let Some(ambient) = &self.ambient {
            ambient.tally(tally);
        }
        if let Some(sun) = &self.soft_sun {
            sun.tally(tally);
        }
        if let Some(reflection) = &self.screen_reflection {
            reflection.tally(tally);
        }
    }
}

impl PreparedSynthetic {
    /// The scene's own memory outside its frame targets.
    pub(crate) fn memory(&self) -> Vec<MemoryHeld> {
        let mut meshes = MemoryTally::default();
        self.mesh_arena.tally(&mut meshes);
        meshes.bytes("instances", self.instance_bytes);
        meshes.bytes("materials", self.material_bytes);
        if let Some((sheet, _)) = &self.monitors {
            meshes.texture("in-world cameras", &sheet.texture);
        }
        let mut accounts = vec![meshes.finish("built-in meshes", None)];
        let mut lights = MemoryTally::default();
        lights.bytes("lamps", self.local_light_bytes);
        lights.bytes(
            "lamp clusters",
            self.cluster_head_bytes + self.cluster_index_bytes,
        );
        if let Some(probes) = &self.probe_volume {
            lights.bytes("bounced light probes", probes.memory_bytes());
        }
        for probes in self.shadow_pool.parked() {
            lights.bytes("bounced light probes", probes.memory_bytes());
        }
        if let Some(tree) = &self.ray_tree {
            tree.tally(&mut lights);
        }
        let traced = self
            .ray_structure
            .is_some()
            .then_some("the driver does not say what the ray structures hold");
        accounts.push(lights.finish("lighting", traced));
        if let Some(atmosphere) = &self.mounted.atmosphere {
            let mut air = MemoryTally::default();
            atmosphere.tally(&mut air);
            accounts.push(air.finish("sky and air", None));
        }
        if let Some(bytes) = self.wetness_bytes() {
            let mut ground = MemoryTally::default();
            ground.bytes("wetness", bytes);
            accounts.push(ground.finish("ground", None));
        }
        accounts
    }
}
