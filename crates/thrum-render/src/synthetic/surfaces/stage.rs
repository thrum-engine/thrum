//! The bindings and material rows lent to a surface producer.
use crate::{
    SharedGpu,
    hook::{SurfaceShaders, Worn},
    render_config::{DEPTH_FORMAT, MOTION_FORMAT},
    shaders::wgsl,
};

/// What a pixel of such a surface is made of, packed.
pub const MADE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
/// A group of bindings that the scene replaces while it runs. Clones share it.
#[derive(Clone)]
pub struct SharedGroup(SharedGpu<wgpu::BindGroup>);

impl SharedGroup {
    fn new(group: wgpu::BindGroup) -> Self {
        Self(SharedGpu::new(group))
    }

    /// The group as the next picture binds it.
    #[must_use]
    pub fn get(&self) -> wgpu::BindGroup {
        self.0.write().clone()
    }

    fn set(&self, group: wgpu::BindGroup) {
        *self.0.write() = group;
    }
}

/// What a contribution needs to draw things with a game's surface shaders.
#[derive(Clone)]
pub struct SurfaceStage {
    /// The shaders and what the picture gives them.
    pub shaders: SurfaceShaders,
    /// A contribution can be prepared before the host inherits its live mesh arena.
    mesh: SharedGpu<[wgpu::Buffer; 2]>,
    /// The scene's own materials at group 2.
    pub materials: SharedGroup,
}

impl SurfaceStage {
    pub(super) fn new(
        shaders: SurfaceShaders,
        arena: [&wgpu::Buffer; 2],
        materials: &wgpu::BindGroup,
    ) -> Self {
        Self {
            shaders,
            mesh: SharedGpu::new(arena.map(Clone::clone)),
            materials: SharedGroup::new(materials.clone()),
        }
    }

    pub(super) fn update_materials(&self, group: &wgpu::BindGroup) {
        self.materials.set(group.clone());
    }

    /// Vertices and indices of the same arena, including after an extent change.
    #[must_use]
    pub fn mesh(&self) -> [wgpu::Buffer; 2] {
        self.mesh.write().clone()
    }

    pub(in crate::synthetic) fn inherit_mesh(
        &self,
        vertices: &wgpu::Buffer,
        indices: &wgpu::Buffer,
    ) {
        *self.mesh.write() = [vertices.clone(), indices.clone()];
    }

    /// The formats of the pass that draws them, with [`MADE_FORMAT`] first.
    pub const TARGETS: [wgpu::TextureFormat; 2] = [MADE_FORMAT, MOTION_FORMAT];
    /// Its depth, reversed.
    pub const DEPTH: wgpu::TextureFormat = DEPTH_FORMAT;

    /// The scene's records, bindings and materials for a shader of such a surface, to stand after
    /// [`crate::hook::SurfaceShader::head`]. With `rule` it holds `laid_surface` for the scene's own
    /// shapes. The camera's view is at group 0. Without `camera` it is a private one, for a shadow.
    #[must_use]
    pub fn library(rule: bool, camera: bool) -> String {
        let mut text = String::from(wgsl!(@file "records/view.wgsl"));
        text.push_str(wgsl!(@file "records/view_aux.wgsl"));
        text.push_str(wgsl!(@file "records/mesh_vertex.wgsl"));
        text.push_str(wgsl!(@file "records/material.wgsl"));
        text.push_str(wgsl!(@drawn ""));
        text.push_str(if camera {
            "@group(0) @binding(0) var<uniform> view: ViewRecord;\n\
             @group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;\n"
        } else {
            "var<private> view: ViewRecord;\nvar<private> view_aux: ViewAuxRecord;\n"
        });
        text.push_str(
            "fn read_surface_material(input: VertexOutput) -> MaterialRecord { return materials[input.material]; }\n",
        );
        text.push_str(wgsl!(@file "synthetic/surfaces/kept.wgsl"));
        if rule {
            text.push_str(&crate::synthetic::laid::library(!camera));
        }
        text
    }
}

/// One of the scene's own rows that wears a game's shader, as it stands in the picture.
#[derive(Clone, Debug)]
pub struct ShadedRow {
    /// Its slot, which a pick names it by.
    pub slot: u32,
    /// Another when something else has the slot.
    pub life: u32,
    /// Its row of the material table.
    pub material: u32,
    /// Eyes that see it. Shadow casters can remain even when every eye hides them.
    pub audience: u8,
    /// What it wears.
    pub worn: Worn,
    /// Column by column from its mesh to the world.
    pub transform: [[f32; 4]; 4],
    /// Whether it casts a shadow.
    pub casts_shadow: bool,
    /// Whether its back is drawn too.
    pub two_sided: bool,
    /// The box round its mesh.
    pub mesh_box: [[f32; 3]; 2],
    /// Its triangles among the scene's indices.
    pub indices: std::ops::Range<u32>,
    /// The vertex that its indices count from.
    pub base_vertex: i32,
}
