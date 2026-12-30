//! The authored scene and the CPU rows that follow its published frames.

use super::{
    display::LensShader,
    laid,
    marks::Marks,
    mesh_rows,
    mesh_selection::{SyntheticMeshChoice, SyntheticMeshes},
    view::SyntheticView,
};
use crate::{
    abi::{InstanceRecord, MaterialRecord},
    atmosphere::SunOpticalDepth,
    capabilities::{DeviceContext, RayStructureSelection, SunShadowMethod, culling::CullMode},
    error::RenderError,
    lighting::lamps::SyntheticPointLight,
};
use std::sync::Arc;

pub(super) mod apply;

/// A scene recipe, its current instance table and the rows supplied by the last picture.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent scene preparation requests"
)]
pub struct SyntheticScene {
    /// Ask preparation for a scene-wide ray structure for diagnostics.
    /// Preparation falls back to the ordinary scene if the device or recipe cannot trace.
    pub ray_structure: bool,
    /// Optional Sun-path optical-depth provider. Presence is fixed at prepare
    /// time. Metadata and same-sized contents may change on the live frame.
    pub sun_optical_depth: Option<SunOpticalDepth>,
    /// Optional Sun-path illumination, fixed when this scene is prepared.
    pub sun_path: Option<crate::sun_path::SunPathProvider>,
    /// Optional ground wetness field. Its presence and shape are fixed at preparation.
    pub wetness: Option<crate::wetness::WetnessProvider>,
    /// Allocate a world-space cloud sky overlay for a scene contribution.
    pub sky_overlay: bool,
    /// Nonempty storage-buffer material table. Its length is the most rows the
    /// running scene can hold: [`Self::reserve_materials`] adds spare ones, and
    /// [`crate::runtime::SceneSource::sample_materials`] fills and changes them.
    pub materials: Vec<MaterialRecord>,
    /// Nonempty indexed draw instances.
    pub instances: Vec<InstanceRecord>,
    /// First logical part reserved for per-eye appearances. Shadows and rays
    /// only see the preceding canonical slots. Fixed at scene preparation.
    pub override_base: Option<u32>,
    /// Fixed-view local sources for the synthetic diagnostic. Game light
    /// ownership and live extraction belong to the later V3 scene bridge.
    pub local_lights: Vec<SyntheticPointLight>,
    /// The first camera to mount on a fresh preparation. Device recovery,
    /// look changes and pixel omissions clone this recipe, including its owner.
    pub(crate) root_view: crate::history::RenderViewId,
    /// Unjittered camera used for this prepared view.
    pub view: SyntheticView,
    /// Prepare the Sun shadow maps; off avoids their maps and passes.
    pub sun_shadows: bool,
    /// Main view's Sun visibility method, when the Sun casts shadows.
    pub sun_shadow_method: SunShadowMethod,
    /// Prepare soft Sun visibility when the scene resolves to traced Sun shadows.
    pub sun_penumbra: bool,
    /// Ask for hard shadows from the main view's local lights.
    pub lamp_shadows: bool,
    /// Prepare radiance at a hit and its hit table for reflected rays.
    pub ray_hit_radiance: bool,
    /// Ambient occlusion requested for this scene.
    pub ambient_occlusion: crate::capabilities::AmbientOcclusionRequest,
    /// Global illumination requested for this scene (LIGHTING).
    pub global_illumination: crate::capabilities::GlobalIlluminationRequest,
    /// Camera chain stages requested for this scene (POST-PROCESS).
    pub camera_chain: crate::capabilities::CameraChainRequest,
    /// Glossy reflections requested for this scene (LIGHTING).
    pub reflections: crate::capabilities::ReflectionsRequest,
    /// Camera opaque draw: the direct oracle or GPU frustum compaction.
    pub camera_culling: CullMode,
    /// Draw surfaces made by rule, whose rows of the table [`laid::Laid::on`] writes, with these pictures
    /// beside them. Presence is fixed at preparation.
    pub laid: Option<laid::Pictures>,
    /// The game's own surface shaders, which what stands here may wear.
    pub surfaces: Option<crate::hook::SurfaceShaders>,
    /// What the game does to its finished pictures: its own function, and a grade.
    pub picture: Option<crate::hook::PictureShaders>,
    /// What the game marks in its pictures.
    pub marks: Option<Marks>,
    /// Optional immutable unit equatorial directions with incident lux in w.
    pub star_catalogue: Option<&'static [[f32; 4]]>,
    /// The text of a lens, for a scene that some pictures look through one at. A view says what it
    /// does with [`SyntheticView::with_lens`].
    pub lens: Option<LensShader>,
    /// The slots of what stands still in the level, for a scene that it can rain on: in two ranges,
    /// of which one may be empty. They keep the rain off what is under them. A view says how it rains
    /// with [`SyntheticView::with_rain`]. Rain needs the Sun's shadow maps, and a scene without them
    /// stays dry.
    pub rain: Option<[std::ops::Range<u32>; 2]>,
    /// Each instance slot's stable mesh choice. A live selection prepares the
    /// newest committed geometry on reconstruction. `None` draws the unit cube.
    pub meshes: Option<Arc<SyntheticMeshes>>,
    /// Authored row indices in [`SyntheticMeshes::meshes`] that are aloft.
    /// They cast into the Sun cascades that admit their width and are omitted from the terrain
    /// horizon. The mark is fixed at preparation and survives row replacement.
    /// Preparation refuses indices outside the selected mesh table.
    pub aloft_mesh_rows: Vec<u32>,
    /// The extraction `instances` last followed.
    applied: Option<u64>,
    /// Slots the last picture placed for itself.
    pictured: Vec<u32>,
    /// The slots that are somebody who carries a lamp in this picture, or are worn or held by them.
    carried: Vec<u32>,
}

impl SyntheticScene {
    /// Logical rows omitted when casting the shadow of the lamp they carry.
    pub(super) fn carried(&self) -> &[u32] {
        &self.carried
    }

    pub(crate) fn keeps_changing(&self) -> bool {
        self.surfaces
            .as_ref()
            .is_some_and(crate::hook::SurfaceShaders::keeps_changing)
            || self
                .picture
                .as_ref()
                .is_some_and(crate::hook::PictureShaders::keeps_changing)
    }

    pub(crate) fn ray_admission(&self, capabilities: &DeviceContext) -> RayStructureSelection {
        self.ray_admission_with_contribution(capabilities, false)
    }

    pub(crate) fn ray_admission_with_contribution(
        &self,
        capabilities: &DeviceContext,
        contribution_requests_hit_radiance: bool,
    ) -> RayStructureSelection {
        capabilities.resolve_ray_structure(
            self.ray_structure
                || self.ray_hit_radiance
                || contribution_requests_hit_radiance
                || self.view.traced_geometry()
                || self.view.traced_reflection()
                || self.sun_shadow_method == SunShadowMethod::Traced
                || self.lamp_shadows
                || matches!(
                    self.ambient_occlusion,
                    crate::capabilities::AmbientOcclusionRequest::Radius {
                        preferred: crate::capabilities::AmbientOcclusionMethod::Traced,
                        ..
                    }
                )
                || matches!(
                    self.global_illumination,
                    crate::capabilities::GlobalIlluminationRequest::Probes { .. }
                ),
        )
    }

    /// Empty CPU storage for a host that never enters the 3D renderer.
    pub(crate) fn empty() -> Self {
        Self {
            ray_structure: false,
            ray_hit_radiance: false,
            sun_shadow_method: SunShadowMethod::Maps,
            sun_penumbra: false,
            lamp_shadows: false,
            ambient_occlusion: crate::capabilities::AmbientOcclusionRequest::Off,
            global_illumination: crate::capabilities::GlobalIlluminationRequest::Off,
            camera_chain: crate::capabilities::CameraChainRequest::NONE,
            reflections: crate::capabilities::ReflectionsRequest::Off,
            sun_optical_depth: None,
            wetness: None,
            sun_path: None,
            sky_overlay: false,
            materials: Vec::new(),
            instances: Vec::new(),
            local_lights: Vec::new(),
            view: SyntheticView::default(),
            sun_shadows: false,
            camera_culling: CullMode::Direct,
            star_catalogue: None,
            laid: None,
            surfaces: None,
            picture: None,
            marks: None,
            lens: None,
            rain: None,
            meshes: None,
            aloft_mesh_rows: Vec::new(),
            override_base: None,
            root_view: crate::history::RenderViewId::PRIMARY,
            applied: None,
            pictured: Vec::new(),
            carried: Vec::new(),
        }
    }

    /// A scene for a game whose rows say everything: `slots` places that start
    /// empty, the material table, and the meshes a row chooses among. A row
    /// that names no mesh draws the first one.
    ///
    /// ```
    /// use thrum_render::abi::MaterialRecord;
    /// use thrum_render::synthetic::{SyntheticMesh, SyntheticScene, SyntheticVertex};
    /// use thrum_render::synthetic::mesh_rows::MeshRows;
    ///
    /// let triangle = SyntheticMesh {
    ///     vertices: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    ///         .map(|position| SyntheticVertex {
    ///             position,
    ///             normal: [0.0, 0.0, 1.0],
    ///             uv: [0.0; 2],
    ///             tangent: [1.0, 0.0, 0.0, 1.0],
    ///         })
    ///         .to_vec(),
    ///     indices: vec![0, 1, 2],
    /// };
    /// // Room for 500 things, 8 more meshes and 32 more materials. Keep a clone
    /// // of `meshes` to add to while the scene runs.
    /// let meshes = MeshRows::new(vec![triangle]).with_spare_meshes(8);
    /// let mut scene = SyntheticScene::for_rows(500, vec![MaterialRecord::default()], &meshes)?;
    /// scene.reserve_materials(32);
    /// scene.sun_shadows = true;
    /// assert!(scene.instances.iter().all(|slot| !slot.is_active()));
    /// # Ok::<(), thrum_render::error::RenderError>(())
    /// ```
    ///
    /// # Errors
    /// Refuses zero slots or more than one million.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "the browser device is not Send; the browser host is single-threaded"
        )
    )]
    pub fn for_rows(
        slots: u32,
        materials: Vec<MaterialRecord>,
        meshes: &mesh_rows::MeshRows,
    ) -> Result<Self, RenderError> {
        let mut scene = Self::grid(slots)?;
        for (slot, instance) in (0..).zip(&mut scene.instances) {
            *instance = InstanceRecord::identity(slot, 0);
            instance.deactivate();
        }
        scene.materials = materials;
        let authored = meshes.authored();
        let first = if authored.is_empty() {
            SyntheticMeshChoice::Cube
        } else {
            SyntheticMeshChoice::Mesh(0)
        };
        scene.meshes = Some(Arc::new(SyntheticMeshes {
            meshes: authored,
            slots: vec![first; scene.instances.len()],
            updates: Some(meshes.clone()),
        }));
        Ok(scene)
    }

    /// Generate a bounded regular grid. Instance IDs remain stable; one draw
    /// renders the active prefix. The default view uses the historical orthographic
    /// diagnostic coordinates; callers may supply a checked perspective view.
    /// # Errors
    /// Refuses zero instances or more than one million diagnostic instances.
    pub fn grid(count: u32) -> Result<Self, RenderError> {
        if count == 0 || count > 1_000_000 {
            return Err(RenderError::GridInstanceCount);
        }
        let side = (count - 1).isqrt() + 1;
        let cell = 1.8 / side as f32;
        let materials = vec![
            MaterialRecord {
                base_rgba: [0.8, 0.2, 0.1, 1.0],
                ..Default::default()
            },
            MaterialRecord {
                base_rgba: [0.1, 0.5, 0.9, 1.0],
                surface: [1.0, 0.3, 0.2, 1.0],
                ..Default::default()
            },
        ];
        let instances = (0..count)
            .map(|index| {
                let mut instance = InstanceRecord::identity(index, index % 2);
                // A fixed orthonormal rotation exposes three differently lit faces.
                let (sx, cx) = 0.35_f32.sin_cos();
                let (sy, cy) = 0.5_f32.sin_cos();
                let columns = [
                    [cy, 0.0, -sy],
                    [sy * sx, cx, cy * sx],
                    [sy * cx, -sx, cy * cx],
                ];
                let scale = (cell * 0.3).min(0.3);
                for (axis, column) in columns.into_iter().enumerate() {
                    for (row, value) in column.into_iter().enumerate() {
                        instance.current[axis][row] = value * scale;
                        instance.normal[axis][row] = value / scale;
                    }
                }
                instance.current[3][2] = 0.5;
                instance.current[3][0] = -0.9 + cell * (index % side) as f32 + cell * 0.5;
                instance.current[3][1] = -0.9 + cell * (index / side) as f32 + cell * 0.5;
                instance.previous = instance.current;
                instance
            })
            .collect();
        Ok(Self {
            sun_optical_depth: None,
            wetness: None,
            sun_path: None,
            sky_overlay: false,
            materials,
            instances,
            local_lights: Vec::new(),
            view: SyntheticView::default(),
            sun_shadows: false,
            sun_shadow_method: SunShadowMethod::Maps,
            sun_penumbra: false,
            lamp_shadows: false,
            ambient_occlusion: crate::capabilities::AmbientOcclusionRequest::Off,
            global_illumination: crate::capabilities::GlobalIlluminationRequest::Off,
            camera_chain: crate::capabilities::CameraChainRequest::NONE,
            reflections: crate::capabilities::ReflectionsRequest::Off,
            camera_culling: CullMode::Direct,
            star_catalogue: None,
            laid: None,
            surfaces: None,
            picture: None,
            marks: None,
            lens: None,
            rain: None,
            meshes: None,
            aloft_mesh_rows: Vec::new(),
            override_base: None,
            root_view: crate::history::RenderViewId::PRIMARY,
            applied: None,
            pictured: Vec::new(),
            carried: Vec::new(),
            ray_structure: false,
            ray_hit_radiance: false,
        })
    }
}

/// A slot's caster box: its selected mesh bounds, or the legacy unit cube.
impl SyntheticScene {
    /// Make room for `spare` more materials while the scene runs. A spare row
    /// is a plain white one until the game samples its own.
    ///
    /// ```
    /// use thrum_render::synthetic::SyntheticScene;
    ///
    /// let mut scene = SyntheticScene::grid(1)?;
    /// let authored = scene.materials.len();
    /// scene.reserve_materials(32);
    /// assert_eq!(scene.materials.len(), authored + 32);
    /// # Ok::<(), thrum_render::error::RenderError>(())
    /// ```
    pub fn reserve_materials(&mut self, spare: usize) {
        self.materials
            .resize(self.materials.len() + spare, MaterialRecord::default());
    }
}
