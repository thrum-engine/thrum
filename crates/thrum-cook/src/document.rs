//! Opening a glTF file so that nothing in it can stop the tool.
//!
//! The `gltf` crate checks most of a document when it parses one, and later unwraps some things it
//! never checked: which node a clip's channel moves, what the channel changes, and whether a node
//! hangs below itself. They are settled here, so every reader of a model opens it through
//! [`parse`] or [`open`].

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};

use gltf::json::{Root, validation::Checked};
use serde_json::Value;

use crate::CookError;

fn has_model_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("glb") || extension.eq_ignore_ascii_case("gltf")
        })
}

pub(crate) fn is_model(path: &Path) -> bool {
    has_model_extension(path) && !is_face(path)
}

/// Whether `path` names a head: `*.face.gltf` or `*.face.glb`.
pub(crate) fn is_face(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            name.ends_with(".face.gltf") || name.ends_with(".face.glb")
        })
}

/// Whether a file is a level, and not one model.
pub(crate) fn is_level(path: &Path) -> bool {
    let stem = path.file_stem().map(Path::new);
    has_model_extension(path)
        && stem
            .and_then(Path::extension)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("level"))
}

/// A path without its extension, and without what says that it is a level.
pub(crate) fn stem(path: &Path) -> PathBuf {
    let stem = path.with_extension("");
    if is_level(path) {
        stem.with_extension("")
    } else {
        stem
    }
}

/// The file a glTF URI names from `directory`, relative to the source root, or `None` when it
/// leaves the root.
pub(crate) fn beside(directory: &Path, uri: &str) -> Option<PathBuf> {
    let mut path = directory.to_path_buf();
    for component in Path::new(&decoded(uri)).components() {
        match component {
            Component::Normal(name) => path.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if !path.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(path)
}

/// `uri` with its `%xx` escapes decoded; a malformed escape stays as written.
fn decoded(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| uri.get(at + 1..at + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| uri.to_owned())
}

/// How deep nodes may hang below each other. The walks over them recurse.
const DEEPEST: usize = 512;

/// Extensions that a file may require and this cook reads, for which the `gltf` crate has no reader
/// here and refuses the file. Blender requires its lamps.
const READ_HERE: [&str; 4] = [
    "KHR_lights_punctual",
    "EXT_mesh_gpu_instancing",
    "KHR_texture_transform",
    "KHR_materials_emissive_strength",
];

/// The document in `bytes`, with a note for what was taken out of it.
pub(crate) fn parse(bytes: &[u8]) -> Result<(gltf::Gltf, Vec<String>), CookError> {
    let import = |source| CookError::MeshImport { path: None, source };
    let mut notes = Vec::new();
    let read = match gltf::Gltf::from_slice_without_validation(bytes) {
        Ok(read) if known_channels(read.as_json()) => read,
        Ok(_) | Err(gltf::Error::Deserialize(_)) => {
            without_unknown_channels(bytes, &mut notes).map_err(import)?
        }
        Err(source) => return Err(import(source)),
    };
    let mut root = read.document.into_json();
    readable_images(&root)?;
    let required = &mut root.extensions_required;
    required.retain(|name| !READ_HERE.contains(&&**name));
    let document = gltf::Document::from_json(root).map_err(import)?;
    sound(document.as_json())?;
    let blob = read.blob;
    Ok((gltf::Gltf { document, blob }, notes))
}

/// The document in the file at `path`.
pub(crate) fn open(path: &Path) -> Result<gltf::Gltf, CookError> {
    let import = |source| CookError::MeshImport {
        path: Some(path.into()),
        source,
    };
    let bytes = crate::fs::read(path).map_err(|error| import(gltf::Error::Io(error)))?;
    match parse(&bytes) {
        Ok((document, _)) => Ok(document),
        Err(CookError::MeshImport { source, .. }) => Err(import(source)),
        Err(error) => Err(error),
    }
}

/// A glTF file and its buffers.
pub(crate) fn load(path: &Path) -> Result<(gltf::Gltf, Vec<gltf::buffer::Data>), CookError> {
    let import = |source: gltf::Error| CookError::MeshImport {
        path: Some(path.into()),
        source,
    };
    let document = open(path)?;
    let buffers = buffers(&document, document.blob.clone(), path).map_err(import)?;
    Ok((document, buffers))
}

/// The buffers of the document at `path`. One in a file of its own that cannot be read is named.
pub(crate) fn buffers(
    document: &gltf::Document,
    blob: Option<Vec<u8>>,
    path: &Path,
) -> Result<Vec<gltf::buffer::Data>, gltf::Error> {
    let folder = path.parent().unwrap_or(Path::new(""));
    gltf::import_buffers(document, Some(folder), blob).map_err(|error| {
        if !matches!(error, gltf::Error::Io(_)) {
            return error;
        }
        let mut files = document
            .buffers()
            .filter_map(|buffer| match buffer.source() {
                gltf::buffer::Source::Uri(uri) if !uri.starts_with("data:") => beside(folder, uri),
                _ => None,
            });
        let named = files.find_map(|file| crate::fs::read(file).err());
        named.map_or(error, gltf::Error::Io)
    })
}

/// Run an importer. A file that breaks a rule it relied on is that file's failure: the tool, and
/// the game it is running, go on.
pub(crate) fn guarded<T>(import: impl FnOnce() -> Result<T, CookError>) -> Result<T, CookError> {
    catch_unwind(AssertUnwindSafe(import)).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("no reason given");
        Err(CookError::Source(format!(
            "the file breaks a rule of its format, and its importer stopped: {why}"
        )))
    })
}

fn known_channels(root: &Root) -> bool {
    root.animations
        .iter()
        .flat_map(|animation| &animation.channels)
        .all(|channel| matches!(channel.target.path, Checked::Valid(_)))
}

/// Read a document again without the channels that change something other than a node or a mesh's
/// weights. `KHR_animation_pointer` writes those, and names no node in them.
fn without_unknown_channels(
    bytes: &[u8],
    notes: &mut Vec<String>,
) -> Result<gltf::Gltf, gltf::Error> {
    let (text, blob) = if bytes.starts_with(b"glTF") {
        let file = gltf::binary::Glb::from_slice(bytes)?;
        (file.json, file.bin.map(Cow::into_owned))
    } else {
        (Cow::Borrowed(bytes), None)
    };
    let mut json: Value = serde_json::from_slice(&text)?;
    let animations = json.get_mut("animations").and_then(Value::as_array_mut);
    let mut clips = Vec::new();
    for (index, animation) in animations.into_iter().flatten().enumerate() {
        let Some(channels) = animation.get_mut("channels").and_then(Value::as_array_mut) else {
            continue;
        };
        let count = channels.len();
        channels.retain(|channel| {
            let target = &channel["target"];
            let path = target["path"].as_str();
            !target["node"].is_null()
                && matches!(path, Some("translation" | "rotation" | "scale" | "weights"))
        });
        if channels.len() < count {
            clips.push(clip_label(animation["name"].as_str(), index));
        }
    }
    if !clips.is_empty() {
        let clips = clips.join(", ");
        notes.push(format!(
            "Thrum plays only what moves, turns or scales a node, so what else {clips} changes is \
             left out; animate a node instead"
        ));
    }
    let root = serde_json::from_slice(&serde_json::to_vec(&json)?)?;
    let document = gltf::Document::from_json_without_validation(root);
    Ok(gltf::Gltf { document, blob })
}

fn clip_label(name: Option<&str>, index: usize) -> String {
    name.map_or_else(|| format!("clip {index}"), |name| format!("clip '{name}'"))
}

/// Refuse textures whose only image is of a kind the core format does not have, which the `gltf`
/// crate reports as missing data.
fn readable_images(root: &Root) -> Result<(), CookError> {
    for (extension, format) in [
        ("EXT_texture_webp", "WebP"),
        ("EXT_texture_avif", "AVIF"),
        ("KHR_texture_basisu", "Basis"),
        ("MSFT_texture_dds", "DDS"),
    ] {
        let names = |list: &[String]| list.iter().any(|name| name == extension);
        // Such a texture may name a core image as well, for a reader that knows no other.
        let images = root.images.len();
        let lacks = |texture: &gltf::json::Texture| texture.source.value() >= images;
        if names(&root.extensions_required)
            || names(&root.extensions_used) && root.textures.iter().any(lacks)
        {
            return Err(CookError::Unreadable {
                reason: format!("its textures are {format} images, which Thrum does not read"),
                remedy: "Export it again with its images as PNG or JPEG",
            });
        }
    }
    Ok(())
}

/// Refuse channels that move no node, and nodes that are not trees.
fn sound(root: &Root) -> Result<(), CookError> {
    let count = root.nodes.len();
    for (index, animation) in root.animations.iter().enumerate() {
        for channel in &animation.channels {
            let node = channel.target.node.value();
            if node >= count {
                let clip = clip_label(animation.name.as_deref(), index);
                return Err(CookError::Unreadable {
                    reason: format!("{clip} moves node {node}, and the file has {count} nodes"),
                    remedy: "Export it again; its clips and its nodes are not of one export",
                });
            }
        }
    }
    let tangled = |node: usize, how: &str| {
        let label = match &root.nodes[node].name {
            Some(name) => format!("'{name}'"),
            None => node.to_string(),
        };
        CookError::Unreadable {
            reason: format!("the node {label} hangs {how}"),
            remedy: "Give each node one parent, fewer than 512 deep, and export it again",
        }
    };
    let below = |node: usize| root.nodes[node].children.iter().flatten();
    let mut held = vec![false; count];
    for child in (0..count).flat_map(below) {
        if std::mem::replace(&mut held[child.value()], true) {
            return Err(tangled(child.value(), "from two others"));
        }
    }
    // With one parent each, only a ring of nodes is out of reach of every node without one.
    let mut open: Vec<_> = (0..count)
        .filter(|node| !held[*node])
        .map(|node| (node, 1))
        .collect();
    while let Some((node, depth)) = open.pop() {
        if depth > DEEPEST {
            return Err(tangled(node, "too deep below others"));
        }
        held[node] = false;
        open.extend(below(node).map(|child| (child.value(), depth + 1)));
    }
    match held.iter().position(|ring| *ring) {
        Some(node) => Err(tangled(node, "below itself")),
        None => Ok(()),
    }
}
