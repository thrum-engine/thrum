//! Opening a model for inspection, including pictures and buffers outside a game.
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use super::records::{Bounds3, InspectError, MissingInput};
use crate::{material::Model, mesh::primitives};

/// Material summary from a static glTF/GLB model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MaterialSummary {
    /// Material index in the glTF document.
    pub index: usize,
    /// Material name, or `material_<index>` when unnamed.
    pub name: String,
    /// Image URIs (or `"embedded"`) referenced by this material.
    pub textures: Vec<String>,
}

/// Read-only inspection summary for a static `.gltf` or `.glb` model.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeshInspection {
    /// Scene nodes visited in the default scene.
    pub node_count: usize,
    /// Meshes referenced by visited nodes.
    pub mesh_count: usize,
    /// Triangle primitives (submeshes) gathered.
    pub primitive_count: usize,
    /// Total vertices across gathered triangle primitives.
    pub vertex_count: usize,
    /// Total triangles across gathered triangle primitives.
    pub triangle_count: usize,
    /// World-space bounding box after node transforms.
    pub bounds: Bounds3,
    /// Number of materials declared in the document.
    pub material_count: usize,
    /// Declared materials and their referenced textures.
    pub materials: Vec<MaterialSummary>,
    /// What the file asks for that the cooker leaves out or Thrum draws another way.
    pub notes: Vec<String>,
    /// What the model is and what is wrong with it.
    pub model: crate::Appraisal,
}

/// A model that was opened to be reported on, where it lies.
pub(crate) struct Read {
    pub(crate) path: PathBuf,
    /// The folder it is read from, as a game's `assets` is.
    pub(crate) root: PathBuf,
    pub(crate) document: gltf::Gltf,
    pub(crate) buffers: Vec<gltf::buffer::Data>,
    pub(crate) model: Model,
    /// The pictures that it names and that are not there.
    pub(crate) pictures_missing: Vec<MissingInput>,
}

/// Open the model at `path` without writing any files.
pub(crate) fn read(path: &Path) -> Result<Read, InspectError> {
    let path = from_the_top(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let invalid = |reason: String| InspectError::InvalidSource {
        path: path.clone(),
        reason,
    };
    let document = crate::document::open(&path).map_err(|error| invalid(error.to_string()))?;

    let folder = path.parent().unwrap_or(Path::new(""));
    let missing = |kind: &str, uris: Vec<&str>| {
        let mut missing = Vec::new();
        for uri in uris.into_iter().filter(|uri| !uri.starts_with("data:")) {
            // One that lies outside the source tree is there, and is told when the model is read.
            let beside = crate::document::beside(folder, uri);
            let entry = MissingInput {
                kind: kind.into(),
                path: uri.to_owned(),
            };
            if beside.is_some_and(|file| !file.is_file()) && !missing.contains(&entry) {
                missing.push(entry);
            }
        }
        missing
    };
    let buffers = document
        .buffers()
        .filter_map(|buffer| match buffer.source() {
            gltf::buffer::Source::Uri(uri) => Some(uri),
            gltf::buffer::Source::Bin => None,
        });
    let mut buffers_missing = missing("buffer", buffers.collect());
    let pictures = document.images().filter_map(|image| match image.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri),
        gltf::image::Source::View { .. } => None,
    });
    let pictures_missing = missing("texture", pictures.collect());
    if !buffers_missing.is_empty() {
        buffers_missing.extend(pictures_missing);
        return Err(InspectError::MissingInputs {
            path,
            missing: buffers_missing,
        });
    }

    let buffers = crate::document::buffers(&document, document.blob.clone(), &path)
        .map_err(|error| invalid(error.to_string()))?;
    let bytes = crate::fs::read(&path).map_err(|error| invalid(error.to_string()))?;
    // A game reads what lies in its `assets`. Outside one, whatever the model names is read.
    let game = game_assets(&path);
    let within = game.unwrap_or(Path::new(""));
    let model =
        crate::material::import::read(within, path.strip_prefix(within).unwrap_or(&path), &bytes)
            .map_err(|error| invalid(error.to_string()))?;
    let root = game.map_or_else(|| shared_folder(&path, &model.files()), Path::to_owned);
    Ok(Read {
        path,
        root,
        document,
        buffers,
        model,
        pictures_missing,
    })
}

/// Inspect a glTF or GLB static model without writing any files.
pub(super) fn inspect(path: &Path) -> Result<MeshInspection, InspectError> {
    let Read {
        path,
        root,
        document,
        buffers,
        model,
        pictures_missing,
    } = read(path)?;
    if !pictures_missing.is_empty() {
        return Err(InspectError::MissingInputs {
            path,
            missing: pictures_missing,
        });
    }
    let invalid = |reason: String| InspectError::InvalidSource {
        path: path.clone(),
        reason,
    };

    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next());
    let mut node_count = 0usize;
    let mut mesh_count = 0usize;
    for node in scene.iter().flat_map(gltf::Scene::nodes) {
        count_nodes(&node, &mut node_count, &mut mesh_count);
    }
    let primitives =
        primitives(&document, &buffers, &model).map_err(|error| invalid(error.to_string()))?;

    if primitives.is_empty() {
        return Err(invalid(crate::level::no_mesh(&model)));
    }

    let primitive_count = primitives.len();
    let vertex_count: usize = primitives.iter().map(|part| part.vertices.len()).sum();
    let triangle_count: usize = primitives.iter().map(|part| part.indices.len() / 3).sum();
    let bounds = Bounds3::from_points(
        primitives
            .iter()
            .flat_map(|part| part.vertices.iter().map(|v| v.position)),
    )
    .ok_or_else(|| invalid("mesh has no vertices".into()))?;

    let materials: Vec<MaterialSummary> = document
        .materials()
        .enumerate()
        .map(|(index, material)| {
            let name = material
                .name()
                .map_or_else(|| format!("material_{index}"), ToOwned::to_owned);
            let mut textures = Vec::new();
            let mut record_texture = |texture: gltf::Texture<'_>| {
                let label = match texture.source().source() {
                    gltf::image::Source::Uri { uri, .. } => uri.to_owned(),
                    gltf::image::Source::View { .. } => "embedded".to_owned(),
                };
                if !textures.contains(&label) {
                    textures.push(label);
                }
            };
            let pbr = material.pbr_metallic_roughness();
            if let Some(info) = pbr.base_color_texture() {
                record_texture(info.texture());
            }
            if let Some(info) = pbr.metallic_roughness_texture() {
                record_texture(info.texture());
            }
            if let Some(info) = material.normal_texture() {
                record_texture(info.texture());
            }
            if let Some(info) = material.occlusion_texture() {
                record_texture(info.texture());
            }
            if let Some(info) = material.emissive_texture() {
                record_texture(info.texture());
            }
            MaterialSummary {
                index,
                name,
                textures,
            }
        })
        .collect();

    Ok(MeshInspection {
        node_count,
        mesh_count,
        primitive_count,
        vertex_count,
        triangle_count,
        bounds,
        material_count: materials.len(),
        materials,
        notes: model.notes,
        model: crate::appraise(&root, &path).map_err(|error| invalid(error.to_string()))?,
    })
}

fn count_nodes(node: &gltf::Node<'_>, nodes: &mut usize, meshes: &mut usize) {
    *nodes += 1;
    if node.mesh().is_some() {
        *meshes += 1;
    }
    for child in node.children() {
        count_nodes(&child, nodes, meshes);
    }
}

/// `path` from the root of the disk, without a step up in it: what a model names beside itself is
/// found by its words.
fn from_the_top(path: &Path) -> std::io::Result<PathBuf> {
    let whole = std::path::absolute(path)?;
    let steps_up = whole.components().any(|part| part == Component::ParentDir);
    if steps_up {
        crate::fs::canonicalize(whole)
    } else {
        Ok(whole)
    }
}

/// The `assets` folder of the game that `path` lies in.
fn game_assets(path: &Path) -> Option<&Path> {
    let mut above = path.ancestors().skip(1);
    above.find(|folder| {
        let game = folder.parent().filter(|_| folder.ends_with("assets"));
        game.is_some_and(|game| game.join("Cargo.toml").is_file())
    })
}

/// The folder that `path` and `files` are read from outside a game: the nearest `assets` over them,
/// or else the lowest folder that holds them all.
fn shared_folder(path: &Path, files: &[&PathBuf]) -> PathBuf {
    let mut folders = path
        .ancestors()
        .skip(1)
        .filter(|folder| files.iter().all(|file| file.starts_with(folder)));
    let lowest = folders.next().unwrap_or(Path::new(""));
    let assets = lowest.ancestors().find(|folder| folder.ends_with("assets"));
    assets.unwrap_or(lowest).to_owned()
}
