//! glTF to meshlet mesh product.
//!
//! The default scene is flattened into one static mesh in glTF's metres, Y-up, right-handed frame
//! (which is Thrum's C01 convention, so no conversion is needed). Each triangle primitive becomes a
//! submesh. A node whose world transform mirrors (negative determinant) reverses its triangles'
//! winding, so the importer swaps two corners of each triangle to keep them counter-clockwise from
//! the front, and keeps normals on the same side. Vertices are welded, then each submesh is vertex-cache and overdraw optimized,
//! vertex fetch is reordered, and meshoptimizer splits it into meshlets with culling bounds. The
//! portable index buffer is emitted in meshlet order. The model's own materials travel in the same
//! product, one for each submesh ([`crate::material`]), with their texture coordinates when they use
//! another set than `TEXCOORD_0`, which textures a caller names always keep.

use std::path::Path;

use glam::{Mat4, Vec3};
use thrum_asset::ModelMaterials;
use thrum_asset::layout::{
    MESH_MAGIC, MeshMeta, Meshlet, MeshletBounds, Submesh, VertexAttributes, mesh_tag,
};

pub(crate) mod primitive;

use crate::CookError;
use crate::material::Model;
use crate::solid::Role;
use crate::weld::{Became, Run};
use crate::write::ContainerWriter;
use primitive::{Matrix, Part, Primitive, Vertex};

/// Meshlet vertex limit; 64 suits mesh-shader hardware and compute-expanded portable culling.
pub(crate) const MESHLET_VERTICES: usize = 64;
/// Meshlet triangle limit; a multiple of four as meshoptimizer requires.
pub(crate) const MESHLET_TRIANGLES: usize = 124;
pub(crate) const CONE_WEIGHT: f32 = 0.25;
const OVERDRAW_THRESHOLD: f32 = 1.05;

/// Every triangle primitive that the default scene draws, as the model stands at rest. What is there
/// only to be solid is left out.
pub(crate) fn primitives(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
) -> Result<Vec<Primitive>, CookError> {
    let mut all = everything(document, buffers, model)?;
    all.retain(|primitive| primitive.role.drawn());
    Ok(all)
}

/// Every triangle primitive of the default scene, as the model stands at rest.
pub(crate) fn everything(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
) -> Result<Vec<Primitive>, CookError> {
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next());
    let mut primitives = Vec::new();
    for node in scene.iter().flat_map(gltf::Scene::nodes) {
        gather(document, &node, IDENTITY, buffers, model, &mut primitives)?;
    }
    Ok(primitives)
}

/// The triangle primitives of one mesh of a file, as `world` places them.
pub(crate) fn of_mesh(
    mesh: &gltf::Mesh<'_>,
    world: Mat4,
    buffers: &[gltf::buffer::Data],
    model: &Model,
    role: Role,
) -> Result<Vec<Primitive>, CookError> {
    let by = world.to_cols_array_2d();
    let mut out = Vec::new();
    for primitive in mesh.primitives() {
        if primitive.mode() != gltf::mesh::Mode::Triangles {
            continue;
        }
        let Some(part) = Part::read(&primitive, buffers, model)? else {
            continue;
        };
        out.push(part.placed(|_| &by, &primitive, (role, usize::MAX, world)));
    }
    Ok(out)
}

/// Cook a glTF or GLB file into a meshlet mesh container.
pub(crate) fn cook(path: &Path, model: &Model) -> Result<Vec<u8>, CookError> {
    let (document, buffers) = crate::document::load(path)?;
    Ok(cook_told(path, &document, &buffers, model)?.0)
}

/// The same, with the vertex of the mesh that each of the file's became.
pub(crate) fn at_rest(
    path: &Path,
    loaded: &crate::material::Loaded,
) -> Result<(Vec<u8>, Became<Vertex>), CookError> {
    cook_told(path, loaded.document(), loaded.buffers(), loaded.model())
}

fn cook_told(
    path: &Path,
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
) -> Result<(Vec<u8>, Became<Vertex>), CookError> {
    let primitives = primitives(document, buffers, model)?;
    if primitives.is_empty() {
        return Err(CookError::Source(format!(
            "{}: no triangle primitives",
            path.display()
        )));
    }
    build(primitives, model)
}

/// One part of a model, as its file names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartName {
    /// The node that places it.
    pub node: Option<String>,
    /// The mesh that it is a piece of.
    pub mesh: Option<String>,
    /// The material it wears.
    pub material: Option<String>,
}

/// The names of a model's parts, in the order a cook writes them.
pub(crate) fn names(path: &Path) -> Result<Vec<PartName>, CookError> {
    fn walk(node: &gltf::Node<'_>, out: &mut Vec<PartName>) {
        let owned = |name: Option<&str>| name.map(str::to_owned);
        let (role, _) = crate::solid::role(node);
        if role == Role::Out {
            return;
        }
        if let Some(mesh) = node.mesh()
            && role.drawn()
        {
            out.extend(mesh.primitives().filter(is_part).map(|part| PartName {
                node: owned(node.name()),
                mesh: owned(mesh.name()),
                material: owned(part.material().name()),
            }));
        }
        for child in node.children() {
            walk(&child, out);
        }
    }
    let document = crate::document::open(path)?;
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next());
    let mut out = Vec::new();
    for node in scene.iter().flat_map(gltf::Scene::nodes) {
        walk(&node, &mut out);
    }
    Ok(out)
}

/// Whether a cook makes a part of a primitive, as [`Part::read`] finds it.
fn is_part(primitive: &gltf::Primitive<'_>) -> bool {
    let positions = primitive.get(&gltf::Semantic::Positions);
    primitive.mode() == gltf::mesh::Mode::Triangles
        && positions.is_some_and(|positions| {
            let corners = primitive
                .indices()
                .map_or(positions.count(), |list| list.count());
            corners >= 3
        })
}

/// The corners of the box a model fills at rest, and the length of each of its clips.
pub(crate) struct Measure {
    pub(crate) low: [f32; 3],
    pub(crate) high: [f32; 3],
    pub(crate) seconds: Vec<f32>,
}

pub(crate) fn measure(loaded: &crate::material::Loaded) -> Result<Measure, CookError> {
    let (document, buffers, model) = (loaded.document(), loaded.buffers(), loaded.model());
    let primitives = primitives(document, buffers, model)?;
    let corners = primitives.iter().flat_map(|part| {
        part.indices
            .iter()
            .map(|&index| Vec3::from(part.vertices[index as usize].position))
    });
    let (low, high) = corners.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), at| {
        (low.min(at), high.max(at))
    });
    if !low.is_finite() || !high.is_finite() {
        if document.animations().len() > 0 {
            return Err(CookError::Unreadable {
                reason: "it holds motion and nothing to draw".into(),
                remedy: "Name it under `motion` in the `.figure.ron` of each character that moves by \
                         it, or take it out of `assets/`",
            });
        }
        let reason = if primitives.iter().any(|part| !part.indices.is_empty()) {
            "a corner of it lies endlessly far away; move or delete that vertex"
        } else {
            "no triangle primitives"
        };
        return Err(CookError::Source(reason.into()));
    }
    Ok(Measure {
        low: low.to_array(),
        high: high.to_array(),
        seconds: crate::rig::seconds(document, buffers, model)?,
    })
}

const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|column| {
        std::array::from_fn(|row| (0..4).map(|k| a[k][row] * b[column][k]).sum())
    })
}

fn gather(
    document: &gltf::Gltf,
    node: &gltf::Node<'_>,
    parent: Matrix,
    buffers: &[gltf::buffer::Data],
    model: &Model,
    out: &mut Vec<Primitive>,
) -> Result<(), CookError> {
    let world = multiply(&parent, &node.transform().matrix());
    let (role, _) = crate::solid::role(node);
    if role == Role::Out {
        return Ok(());
    }
    if let Some(mesh) = node.mesh() {
        for primitive in mesh
            .primitives()
            .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
        {
            let Some(part) = Part::read(&primitive, buffers, model)? else {
                continue;
            };
            let count = part.positions.len();
            // A skinned mesh stands where its joints rest, wherever its own node is.
            let bent = crate::rig::at_rest(document, node, &primitive, buffers, count)?;
            let bent: Option<Vec<Matrix>> =
                bent.map(|by| by.iter().map(Mat4::to_cols_array_2d).collect());
            let place = |vertex: usize| bent.as_ref().map_or(&world, |by| &by[vertex]);
            let axes = Mat4::from_cols_array_2d(&world);
            out.push(part.placed(place, &primitive, (role, node.index(), axes)));
        }
    }
    for child in node.children() {
        gather(document, &child, world, buffers, model, out)?;
    }
    Ok(())
}

/// Octahedral unit-vector encoding (Cigolle et al. 2014) into signed normalized 16-bit.
pub(crate) fn octahedral(n: [f32; 3]) -> [i16; 2] {
    let sum = n[0].abs() + n[1].abs() + n[2].abs();
    let (mut x, mut y) = (n[0] / sum, n[1] / sum);
    if n[2] < 0.0 {
        let (ox, oy) = (x, y);
        x = (1.0 - oy.abs()) * ox.signum();
        y = (1.0 - ox.abs()) * oy.signum();
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "value is clamped to the i16 range before conversion"
    )]
    let quantize = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    [quantize(x), quantize(y)]
}

/// The unit vector that [`octahedral`] packed.
pub(crate) fn unpacked(oct: [i16; 2]) -> Vec3 {
    let [x, y] = oct.map(|v| (f32::from(v) / 32767.0).max(-1.0));
    let z = 1.0 - x.abs() - y.abs();
    let fold = (-z).max(0.0);
    Vec3::new(x - fold.copysign(x), y - fold.copysign(y), z).normalize()
}

struct Built {
    positions: Vec<[f32; 3]>,
    attributes: Vec<VertexAttributes>,
    /// Empty when every material uses the coordinates in `attributes`.
    material_uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    meshlets: Vec<Meshlet>,
    meshlet_vertices: Vec<u32>,
    meshlet_triangles: Vec<u8>,
    bounds: Vec<MeshletBounds>,
    submeshes: Vec<Submesh>,
}

pub(crate) fn build(
    primitives: Vec<Primitive>,
    model: &Model,
) -> Result<(Vec<u8>, Became<Vertex>), CookError> {
    // Concatenate, then weld identical vertices across the whole mesh.
    let mut vertices = Vec::new();
    let mut ranges = Vec::new();
    let mut indices = Vec::new();
    let mut worn = Vec::with_capacity(primitives.len());
    let mut runs = Vec::with_capacity(primitives.len());
    for primitive in primitives {
        runs.push(Run {
            node: primitive.node,
            primitive: primitive.index,
            count: primitive.vertices.len(),
        });
        let base = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
        vertices.extend(primitive.vertices);
        let start = indices.len();
        indices.extend(primitive.indices.into_iter().map(|index| index + base));
        worn.push(primitive.material);
        ranges.push(start..indices.len());
    }
    let (unique, remap) = meshopt::generate_vertex_remap(&vertices, Some(&indices));
    let whole = std::mem::take(&mut vertices);
    let mut vertices = meshopt::remap_vertex_buffer(&whole, unique, &remap);
    let mut indices = meshopt::remap_index_buffer(Some(&indices), unique, &remap);
    for range in &ranges {
        let submesh = &mut indices[range.clone()];
        meshopt::optimize_vertex_cache_in_place(submesh, vertices.len());
        let adapter = adapter(&vertices);
        meshopt::optimize_overdraw_in_place(submesh, &adapter, OVERDRAW_THRESHOLD);
    }
    let became = Became::follow(runs, whole.into_iter(), (unique, &remap), &indices);
    meshopt::optimize_vertex_fetch_in_place(&mut indices, &mut vertices);

    let mut built = Built {
        positions: vertices.iter().map(|v| v.position).collect(),
        attributes: vertices
            .iter()
            .map(|v| VertexAttributes {
                normal_oct: octahedral(v.normal),
                uv: v.uv,
            })
            .collect(),
        material_uvs: crate::material::stored_uvs(
            vertices.iter().map(|v| v.uv),
            vertices.iter().map(|v| v.material_uv).collect(),
        ),
        indices: Vec::with_capacity(indices.len()),
        meshlets: Vec::new(),
        meshlet_vertices: Vec::new(),
        meshlet_triangles: Vec::new(),
        bounds: Vec::new(),
        submeshes: Vec::new(),
    };
    let adapter = adapter(&vertices);
    for (range, &material) in ranges.into_iter().zip(&worn) {
        let double_sided = model.double_sided(material);
        let meshlets = meshopt::build_meshlets(
            &indices[range],
            &adapter,
            MESHLET_VERTICES,
            MESHLET_TRIANGLES,
            CONE_WEIGHT,
        );
        let index_offset = built.indices.len();
        let meshlet_offset = built.meshlets.len();
        for (record, meshlet) in meshlets.meshlets.iter().zip(meshlets.iter()) {
            let b = meshopt::compute_meshlet_bounds(meshlet, &adapter);
            built.bounds.push(MeshletBounds {
                center: b.center,
                radius: b.radius,
                cone_apex: b.cone_apex,
                // The back of a double-sided triangle is visible, so no cone may cull it.
                cone_cutoff: if double_sided { 1.0 } else { b.cone_cutoff },
                cone_axis: b.cone_axis,
                reserved: 0.0,
            });
            built.meshlets.push(Meshlet {
                vertex_offset: u32::try_from(built.meshlet_vertices.len()).unwrap_or(u32::MAX),
                triangle_offset: u32::try_from(built.meshlet_triangles.len()).unwrap_or(u32::MAX),
                vertex_count: record.vertex_count,
                triangle_count: record.triangle_count,
            });
            built.indices.extend(
                meshlet
                    .triangles
                    .iter()
                    .map(|&local| meshlet.vertices[usize::from(local)]),
            );
            built.meshlet_vertices.extend_from_slice(meshlet.vertices);
            built.meshlet_triangles.extend_from_slice(meshlet.triangles);
        }
        built.submeshes.push(Submesh {
            index_offset: u32::try_from(index_offset).unwrap_or(u32::MAX),
            index_count: u32::try_from(built.indices.len() - index_offset).unwrap_or(u32::MAX),
            meshlet_offset: u32::try_from(meshlet_offset).unwrap_or(u32::MAX),
            meshlet_count: u32::try_from(built.meshlets.len() - meshlet_offset).unwrap_or(u32::MAX),
        });
    }
    Ok((encode(&built, model.table(worn)?.as_ref()), became))
}

fn adapter(vertices: &[Vertex]) -> meshopt::VertexDataAdapter<'_> {
    meshopt::VertexDataAdapter::new(bytemuck::cast_slice(vertices), size_of::<Vertex>(), 0)
        .expect("Vertex stride and position offset are valid by construction")
}

fn encode(built: &Built, materials: Option<&ModelMaterials>) -> Vec<u8> {
    let mut bounds_min = [f32::INFINITY; 3];
    let mut bounds_max = [f32::NEG_INFINITY; 3];
    for position in &built.positions {
        for axis in 0..3 {
            bounds_min[axis] = bounds_min[axis].min(position[axis]);
            bounds_max[axis] = bounds_max[axis].max(position[axis]);
        }
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let meta = MeshMeta {
        bounds_min,
        vertex_count: count(built.positions.len()),
        bounds_max,
        index_count: count(built.indices.len()),
        meshlet_count: count(built.meshlets.len()),
        max_meshlet_vertices: count(MESHLET_VERTICES),
        max_meshlet_triangles: count(MESHLET_TRIANGLES),
        submesh_count: count(built.submeshes.len()),
    };
    ContainerWriter::new(MESH_MAGIC)
        .section(mesh_tag::META, &[meta])
        .section(mesh_tag::POSITION, &built.positions)
        .section(mesh_tag::ATTRIBUTES, &built.attributes)
        .section(mesh_tag::INDICES, &built.indices)
        .section(mesh_tag::MESHLETS, &built.meshlets)
        .section(mesh_tag::MESHLET_VERTICES, &built.meshlet_vertices)
        .section(mesh_tag::MESHLET_TRIANGLES, &built.meshlet_triangles)
        .section(mesh_tag::MESHLET_BOUNDS, &built.bounds)
        .section(mesh_tag::SUBMESHES, &built.submeshes)
        .materials(materials, &built.material_uvs)
        .finish()
}

#[cfg(test)]
mod tests {
    #[test]
    fn mesh_imports_keep_the_original_parser_and_file_errors() {
        use std::error::Error;
        let parse = crate::material::import::read(Path::new(""), Path::new("a.gltf"), b"{")
            .expect_err("invalid glTF");
        assert!(matches!(
            parse,
            crate::CookError::MeshImport { path: None, .. }
        ));
        assert!(parse.source().expect("glTF parser").is::<gltf::Error>());

        let root = thrum_test_support::Scratch::new("mesh-error");
        let path = root.join("absent.gltf");
        let model = Model::default();
        let file = cook(&path, &model).expect_err("missing glTF");
        assert!(
            matches!(&file, crate::CookError::MeshImport { path: Some(actual), .. } if actual == &path)
        );
        let source = file
            .source()
            .expect("glTF importer")
            .downcast_ref::<gltf::Error>()
            .expect("original glTF error");
        assert!(
            matches!(source, gltf::Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound)
        );
        std::fs::write(
            &path,
            r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"missing.bin","byteLength":4}]}"#,
        )
        .expect("glTF with missing external buffer");
        let buffers = cook(&path, &model).expect_err("external glTF buffer missing");
        let source = buffers
            .source()
            .expect("buffer importer source")
            .downcast_ref::<gltf::Error>()
            .expect("original glTF buffer error");
        assert!(
            matches!(source, gltf::Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound)
        );
    }
    #[test]
    fn a_models_part_names_stand_in_the_order_of_its_cooked_parts() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../thrum-game/tests/fixtures/sprite_looks/looks/post.gltf");
        let model = crate::material::import::read(
            Path::new(""),
            &path,
            &std::fs::read(&path).expect("the post"),
        );
        let cooked = cook(&path, &model.expect("its materials")).expect("a cooked post");
        let product = MeshProduct::open(ProductBytes::copy_from(&cooked)).expect("a mesh");
        let names = super::names(&path).expect("its parts");
        assert_eq!(names.len(), product.submeshes().len());
        let materials: Vec<_> = names.iter().map(|part| part.material.as_deref()).collect();
        assert_eq!(materials, [Some("blue"), Some("red")]);
        assert_eq!(names[1].node.as_deref(), Some("post"));
    }

    use std::path::Path;

    use thrum_asset::{MeshProduct, ProductBytes};

    use super::{Model, cook, octahedral};

    /// One triangle, counter-clockwise from +Z in its own space, optionally with +Z normals,
    /// under `nodes` (a JSON node array whose first entry is the scene root and whose last
    /// holds the mesh).
    fn write_triangle(
        directory: &Path,
        nodes: &str,
        positions: [[f32; 3]; 3],
        normals: bool,
    ) -> std::path::PathBuf {
        let mut bin: Vec<u8> = bytemuck::cast_slice(&positions).to_vec();
        bin.extend_from_slice(bytemuck::cast_slice(&[[0.0_f32, 0.0, 1.0]; 3]));
        let normal_attribute = if normals { r#","NORMAL":1"# } else { "" };
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":{nodes},
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0{normal_attribute}}}}}]}}],
"buffers":[{{"uri":"triangle.bin","byteLength":72}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":36}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,-1,-1],"max":[1,1,1]}},
{{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}}]}}"#
        );
        std::fs::write(directory.join("triangle.bin"), bin).expect("buffer");
        let path = directory.join("triangle.gltf");
        std::fs::write(&path, json).expect("glTF");
        path
    }

    /// Every cooked triangle faces +Z by its winding and by its stored normals.
    fn assert_faces_plus_z(product: &MeshProduct, case: &str) {
        let positions = product.positions();
        let front = octahedral([0.0, 0.0, 1.0]);
        for triangle in product.indices().as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| positions[index as usize]);
            let e1 = [b[0] - a[0], b[1] - a[1]];
            let e2 = [c[0] - a[0], c[1] - a[1]];
            assert!(
                e1[0] * e2[1] - e1[1] * e2[0] > 0.0,
                "{case}: triangle winds clockwise from +Z"
            );
        }
        for attribute in product.attributes() {
            assert_eq!(attribute.normal_oct, front, "{case}: normal leaves +Z");
        }
    }

    #[test]
    fn mirrored_nodes_keep_front_faces_counter_clockwise_and_normals_outward() {
        let root = thrum_test_support::Scratch::new("cook-mirror");
        let local = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        // The triangle authored mirrored in X, still counter-clockwise around its +Z normal, so
        // each mirroring node puts it back where the plain triangle is.
        let [a, b, c] = local.map(|[x, y, z]| [-x, y, z]);
        let mirrored = [a, c, b];
        let cases = [
            ("plain", r#"[{"mesh":0}]"#, local),
            ("mirrored", r#"[{"mesh":0,"scale":[-1,1,1]}]"#, mirrored),
            (
                "mirrored parent",
                r#"[{"children":[1],"scale":[1,-1,1]},{"mesh":0,"rotation":[0,0,1,0]}]"#,
                mirrored,
            ),
            (
                "two mirrors",
                r#"[{"children":[1],"scale":[-1,1,1]},{"mesh":0,"scale":[-1,1,1]}]"#,
                local,
            ),
        ];
        for (case, nodes, positions) in cases {
            for normals in [true, false] {
                let path = write_triangle(root.path(), nodes, positions, normals);
                let product = MeshProduct::open(ProductBytes::copy_from(
                    &cook(&path, &Model::default()).expect("cook"),
                ))
                .expect("mesh product");
                assert_faces_plus_z(&product, &format!("{case}, normals {normals}"));
            }
        }
    }
}
