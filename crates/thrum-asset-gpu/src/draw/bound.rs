//! Bound scene drawing and ray-instance helpers for [`Bound`].

use super::{
    Bound, BoundMesh, ContributionFrame, IndirectMesh, Instant, ModelPass, RigidMainView,
    main_view, members,
};

impl Bound {
    /// Lend the set's new finishes only after the switch actually submitted.
    pub(crate) fn submit_models(&mut self) {
        self.programs.submitted();
    }

    pub(crate) fn ray_instances(
        &self,
        instances: &mut thrum_render::contribution::RayInstances<'_>,
    ) {
        for mesh in self.meshes.iter().filter(|mesh| mesh.view.auxiliary) {
            if let Some(ray) = &mesh.ray_mesh {
                let transform = std::array::from_fn(|index| mesh.model.row(index / 4)[index % 4]);
                let mask = mesh.ray_mask | thrum_render::contribution::RAY_MASK_REFLECTED;
                ray.offer(instances, [transform; 2], mask, mesh.reflection_colour);
            }
        }
        if let Some(copies) = &self.instances {
            copies.ray_instances(instances);
        }
    }

    /// Whether a frame drawing this set dispatches any rigid meshlet cull work.
    pub(crate) fn culls(&self, views: &[thrum_render::contribution::SecondaryViewFrame]) -> bool {
        self.culls_main() || self.culls_views(views)
    }

    /// Whether the main view culls the meshlets of at least one visible placement.
    pub(super) fn culls_main(&self) -> bool {
        self.visible.is_some() && self.main_culled().next().is_some()
    }

    /// Visible placements whose meshlets the main view culls on the GPU.
    pub(super) fn main_culled(&self) -> impl Iterator<Item = (&BoundMesh, &IndirectMesh)> {
        self.meshes
            .iter()
            .filter(|mesh| mesh.view.visible.get() && mesh.meshlets != 0)
            .filter_map(|mesh| Some((mesh, mesh.indirect.as_ref()?)))
    }

    /// Whether a frame drawing this set dispatches far-skin selection compute work.
    pub(crate) fn selects_far(&self) -> bool {
        self.skins
            .iter()
            .any(crate::skin::draw::Instance::selects_far)
    }

    /// Whether a frame drawing this set dispatches compute-once skinning work.
    pub(crate) fn skins_compute(&self) -> bool {
        self.skins
            .iter()
            .any(crate::skin::draw::Instance::needs_compute_skin)
    }

    /// Test ungrouped placements against the main view, then select each surface's placement
    /// through the shared ground selection, which the view's readers pin.
    pub(crate) fn select_views(&self, frame: &ContributionFrame, culling: crate::RigidCulling) {
        main_view::select(&self.meshes, frame, culling);
        if self.ground_lods.is_empty() {
            return;
        }
        let mut ground = self.ground.borrow_mut();
        let (selector, history) = &mut *ground;
        let (publication, generations) = &self.ground_generation;
        let selection = selector.select(
            &self.ground_lods,
            &self.ground_layout,
            frame,
            *publication,
            generations,
        );
        for ((lod, stitches), page) in self.lods.iter().zip(&self.stitches).zip(selection.pages()) {
            main_view::select_surface(
                &self.meshes,
                members(lod, stitches).map(|(_, index)| index),
                self.slots[page.placement],
                page.visible,
                culling,
            );
        }
        history.record(std::sync::Arc::clone(selection));
    }

    /// Accept the selected meshes' and ground selection's history; returns the accepted
    /// selection.
    pub(crate) fn accept_history(&self) -> Option<std::sync::Arc<crate::ground::GroundSelection>> {
        self.continued.set(true);
        for (lod, stitches) in self.lods.iter().zip(&self.stitches) {
            main_view::accept(&self.meshes, members(lod, stitches).map(|(_, index)| index));
        }
        let mut ground = self.ground.borrow_mut();
        ground.1.submitted();
        ground.1.accepted().cloned()
    }

    /// Main-view rigid work of the current selection.
    pub(crate) fn rigid_main_view(&self) -> RigidMainView {
        main_view::count(&self.meshes)
    }

    pub(crate) fn lod_binding_bytes(&self) -> u64 {
        self.meshes
            .iter()
            .map(|mesh| mesh.instance.size() + mesh.material_bytes)
            .sum()
    }

    pub(crate) fn report_lods(&self, samples: &mut Vec<crate::MeshLodSample>) {
        for (surface, (lod, stitches)) in self.lods.iter().zip(&self.stitches).enumerate() {
            main_view::report(&self.meshes, surface, members(lod, stitches), samples);
        }
    }

    /// Whether a draw of this set can bind a group at index 2.
    pub(super) fn binds_material(&self) -> bool {
        !self.meshes.is_empty()
            || !self.skins.is_empty()
            || self.instances.is_some()
            || self.volume.is_some()
            || !self.foliage.is_empty()
            || !self.impostors.is_empty()
    }

    pub(super) fn has_rigid_meshes(&self) -> bool {
        !self.meshes.is_empty()
    }

    pub(crate) fn has_meshes(&self) -> bool {
        !self.meshes.is_empty() || !self.foliage.is_empty() || !self.impostors.is_empty()
    }

    #[cfg(feature = "draw-probe")]
    pub(crate) fn probe_resources(&self) -> (usize, bool) {
        let count = self
            .meshes
            .iter()
            .flat_map(|mesh| {
                mesh.indirect
                    .as_ref()
                    .map(|indirect| &indirect.draws)
                    .into_iter()
                    .chain(
                        mesh.probe
                            .as_ref()
                            .and_then(crate::draw_probe::Bound::indirect_buffer),
                    )
            })
            .filter(|buffer| buffer.usage().contains(wgpu::BufferUsages::INDIRECT))
            .count();
        (
            count,
            self.visible.is_some() || self.meshes.iter().any(|mesh| mesh.indirect.is_some()),
        )
    }

    #[cfg(feature = "draw-probe")]
    pub(super) fn draw_residency(&self) -> crate::draw_probe::DrawResidency {
        let mut sizes = crate::draw_probe::DrawResidency {
            visibility: self.visible.as_ref().map_or(0, wgpu::Buffer::size),
            volume_uniform: self.volume.as_ref().map_or(0, |(_, buffer)| buffer.size()),
            ..Default::default()
        };
        for mesh in &self.meshes {
            sizes.instances += mesh.instance.size();
            sizes.materials += mesh.material_bytes;
            for indirect in mesh.indirect.iter().chain(&mesh.secondary) {
                sizes.indirect_arguments += indirect.draws.size();
                sizes.cull_uniforms += indirect.cull_uniform.size();
            }
            if let Some(buffer) = mesh
                .probe
                .as_ref()
                .and_then(crate::draw_probe::Bound::indirect_buffer)
            {
                sizes.indirect_arguments += buffer.size();
            }
        }
        sizes
    }

    #[cfg(feature = "draw-probe")]
    pub(crate) fn probe_commands(&self) -> Vec<String> {
        self.meshes
            .iter()
            .enumerate()
            .map(|(index, mesh)| {
                let command = if let Some(probe) = &mesh.probe {
                    probe.description()
                } else if mesh.stage.is_some() {
                    format!(
                        "draw_mesh_tasks x={}",
                        crate::mesh_stages::groups(mesh.meshlets)
                    )
                } else if let Some(parts) = mesh.look.model() {
                    format!("{} model parts", parts.len())
                } else if mesh.indirect.is_some() {
                    format!(
                        "multi_draw_indexed_indirect offset=0 count={}",
                        mesh.meshlets
                    )
                } else {
                    format!(
                        "draw_indexed range=0..{} base_vertex=0 instances=0..1",
                        mesh.index_count
                    )
                };
                format!("placement {index}: {command}")
            })
            .collect()
    }

    pub(crate) fn commit_foliage(&self) {
        let start = Instant::now();
        let mut stats = self.foliage_staging.get();
        for batch in &self.foliage {
            batch.submitted(&mut stats);
        }
        for batch in &self.impostors {
            batch.submitted(&mut stats);
        }
        stats.staging_cpu_ns = stats
            .staging_cpu_ns
            .saturating_add(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
        self.foliage_staging.set(stats);
    }

    pub(crate) fn reset_foliage_history(&self) {
        for batch in &self.foliage {
            batch.reset_history();
        }
    }

    /// Meshlets submitted to the main view's indexed compute cull.
    pub(crate) fn meshlets(&self) -> u32 {
        self.main_culled().fold(0_u32, |total, (mesh, _)| {
            total.saturating_add(mesh.meshlets)
        })
    }

    /// Mesh-stage, indexed indirect and indexed direct draws of the main forward pass.
    pub(crate) fn draw_counts(&self) -> (usize, usize, usize) {
        let foliage = self.foliage.iter().filter(|batch| batch.visible()).count();
        let mut counts = (0, 0, foliage);
        for mesh in self.meshes.iter().filter(|mesh| mesh.view.visible.get()) {
            if mesh.stage.is_some() {
                counts.0 += 1;
            } else if mesh.indirect.is_some() {
                counts.1 += mesh.meshlets as usize;
            } else {
                counts.2 += mesh.look.model().map_or(1, <[_]>::len);
            }
        }
        counts
    }
}

impl Bound {
    /// Draw every model `admits` through `view`; `indirect` finds the arguments that view culled.
    pub(super) fn draw_models(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: Option<ModelPass<'_>>,
        admits: impl Fn(&BoundMesh) -> bool,
        indirect: impl Fn(&BoundMesh) -> Option<&IndirectMesh>,
    ) -> usize {
        let Some(view) = view else { return 0 };
        let mut drawn = 0;
        for mesh in self.meshes.iter().filter(|mesh| admits(mesh)) {
            if let Some(parts) = mesh.look.model() {
                mesh.draw_parts(parts, pass, view, indirect(mesh));
                drawn += 1;
            }
        }
        drawn
    }
}
