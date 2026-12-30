//! Triangle attributes in the source file, their placement and the groups that form solid objects.
use glam::{Mat3, Mat4, Vec3};

use crate::{
    CookError,
    material::Model,
    solid::{self, Role},
};

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Vertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    /// The first set, for the textures a caller names.
    pub(super) uv: [f32; 2],
    /// The set the primitive's own material asks for.
    pub(crate) material_uv: [f32; 2],
}

/// One triangle primitive as the file has it, with every attribute the cook needs.
pub(crate) struct Part {
    pub(crate) positions: Vec<[f32; 3]>,
    pub(crate) normals: Vec<[f32; 3]>,
    /// The first set, for the textures a caller names.
    pub(crate) uvs: Vec<[f32; 2]>,
    /// The set its own material asks for.
    pub(crate) material_uvs: Vec<[f32; 2]>,
    pub(crate) indices: Vec<u32>,
    /// Table index of the material it wears.
    pub(crate) material: u32,
}

impl Part {
    /// Read a primitive, or `None` when it has no triangle. Corners short of one are left out.
    pub(crate) fn read(
        primitive: &gltf::Primitive<'_>,
        buffers: &[gltf::buffer::Data],
        model: &Model,
    ) -> Result<Option<Self>, CookError> {
        let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
        let Some(positions) = reader.read_positions() else {
            return Ok(None);
        };
        let positions: Vec<[f32; 3]> = positions.collect();
        let mut indices: Vec<u32> = match reader.read_indices() {
            Some(indices) => indices.into_u32().collect(),
            None => (0..u32::try_from(positions.len()).unwrap_or(u32::MAX)).collect(),
        };
        indices.truncate(indices.len() / 3 * 3);
        if indices.is_empty() {
            return Ok(None);
        }
        if indices
            .iter()
            .any(|&index| index as usize >= positions.len())
        {
            return Err(CookError::Source("glTF index out of range".into()));
        }
        let mut normals: Vec<[f32; 3]> = match reader.read_normals() {
            Some(normals) => normals.collect(),
            None => smooth_normals(&positions, &indices),
        };
        normals.resize(positions.len(), [0.0, 1.0, 0.0]);
        let (material, uv_set) = model.slot(&primitive.material());
        let read_uvs = |set| {
            let mut uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(set)
                .map_or_else(Vec::new, |uv| uv.into_f32().collect());
            uvs.resize(positions.len(), [0.0; 2]);
            uvs
        };
        let uvs = read_uvs(0);
        let material_uvs = if uv_set == 0 {
            uvs.clone()
        } else {
            read_uvs(uv_set)
        };
        Ok(Some(Self {
            positions,
            normals,
            uvs,
            material_uvs,
            indices,
            material,
        }))
    }
}

impl Part {
    /// Its triangles where `place` puts each vertex, for an object with this part in what is drawn,
    /// this node and these axes.
    pub(super) fn placed<'m>(
        self,
        place: impl Fn(usize) -> &'m Matrix,
        primitive: &gltf::Primitive<'_>,
        (role, node, axes): (Role, usize, Mat4),
    ) -> Primitive {
        let mut indices = self.indices;
        for triangle in indices.as_chunks_mut::<3>().0 {
            if determinant(place(triangle[0] as usize)) < 0.0 {
                // glTF: a negative determinant makes the primitive's front faces clockwise.
                triangle.swap(1, 2);
            }
        }
        let vertices = (0..self.positions.len())
            .map(|index| Vertex {
                position: transform_point(place(index), self.positions[index]),
                normal: transform_normal(place(index), self.normals[index]),
                uv: self.uvs[index],
                material_uv: self.material_uvs[index],
            })
            .collect();
        Primitive {
            vertices,
            indices,
            material: self.material,
            node,
            index: primitive.index(),
            own_normals: primitive.get(&gltf::Semantic::Normals).is_some(),
            role,
            axes,
        }
    }
}

/// One triangle primitive in the scene's frame, and the table index of the material it wears.
pub(crate) struct Primitive {
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) material: u32,
    /// The node that draws it.
    pub(crate) node: usize,
    /// Its index in the node's mesh.
    pub(crate) index: usize,
    /// Whether the file has its normals, which are worked out from the triangles otherwise.
    pub(crate) own_normals: bool,
    /// Its object's part in what is drawn and what is solid.
    pub(crate) role: Role,
    /// Its object's own axes.
    pub(crate) axes: Mat4,
}

pub(super) type Matrix = [[f32; 4]; 4];
fn transform_point(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row])
}

/// Determinant of the upper 3×3: negative when the transform mirrors.
fn determinant(m: &Matrix) -> f32 {
    let c = |r: usize, k: usize| m[k][r];
    c(0, 0) * (c(1, 1) * c(2, 2) - c(1, 2) * c(2, 1))
        - c(0, 1) * (c(1, 0) * c(2, 2) - c(1, 2) * c(2, 0))
        + c(0, 2) * (c(1, 0) * c(2, 1) - c(1, 1) * c(2, 0))
}

fn transform_normal(m: &Matrix, n: [f32; 3]) -> [f32; 3] {
    let by = normal_matrix(Mat3::from_mat4(Mat4::from_cols_array_2d(m)));
    normalize((by * Vec3::from(n)).to_array())
}

/// What turns normals while `m` moves their surface: the inverse-transpose times the
/// determinant's size. The sign is kept out, since a mirroring transform would otherwise turn
/// every normal inward. The scale is left to a later normalization.
pub(crate) fn normal_matrix(m: Mat3) -> Mat3 {
    let side = if m.determinant() < 0.0 { -1.0 } else { 1.0 };
    let cofactor = Mat3::from_cols(
        m.y_axis.cross(m.z_axis),
        m.z_axis.cross(m.x_axis),
        m.x_axis.cross(m.y_axis),
    );
    cofactor * side
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length > 1e-20 {
        v.map(|x| x / length)
    } else {
        [0.0, 1.0, 0.0]
    }
}

pub(crate) fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0_f32; 3]; positions.len()];
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|corner| positions[triangle[corner] as usize]);
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let face = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        for &corner in triangle {
            for axis in 0..3 {
                normals[corner as usize][axis] += face[axis];
            }
        }
    }
    normals.into_iter().map(normalize).collect()
}

/// The parts that are objects of a file, with the primitives of one object together.
pub(crate) fn solid_parts(primitives: &[Primitive]) -> Vec<solid::Part> {
    let mut parts: Vec<(usize, solid::Part)> = Vec::new();
    for primitive in primitives {
        let at = |index: u32| Vec3::from(primitive.vertices[index as usize].position);
        let triangles = primitive.indices.as_chunks::<3>().0.iter();
        let triangles = triangles.map(|triangle| triangle.map(at));
        match parts.last_mut() {
            Some((node, part)) if *node == primitive.node => part.triangles.extend(triangles),
            _ => parts.push((
                primitive.node,
                solid::Part {
                    role: primitive.role,
                    triangles: triangles.collect(),
                    axes: primitive.axes,
                },
            )),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}
