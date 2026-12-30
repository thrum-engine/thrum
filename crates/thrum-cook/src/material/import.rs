//! Read the material table first, then resolve the level or the clips that use it.
use std::path::Path;

use super::{Loaded, Model, Reader};
use crate::{CookError, document::beside};

/// Read the model in `bytes`, which came from `path` under the source root `root`.
pub(crate) fn read(root: &Path, path: &Path, bytes: &[u8]) -> Result<Model, CookError> {
    let source = Source::parse(bytes)?;
    if crate::document::is_level(path) {
        return source.load(root, path).map(Loaded::into_model);
    }
    source.describe(root, path).map(|(_, model)| model)
}

/// Parse once. Inspection can name missing side files before it needs their contents.
pub(crate) struct Source {
    document: gltf::Gltf,
    notes: Vec<String>,
    blob: u64,
}

impl Source {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, CookError> {
        let (document, notes) = crate::document::parse(bytes)?;
        // A binary glTF is a 12-byte header, the JSON chunk and the binary chunk, each behind an
        // 8-byte header of its own that starts with its length.
        let json = bytes.get(12..16).and_then(|word| word.try_into().ok());

        let blob = json.map_or(0, |json| 28 + u64::from(u32::from_le_bytes(json)));
        Ok(Self {
            document,
            notes,
            blob,
        })
    }

    pub(crate) fn document(&self) -> &gltf::Gltf {
        &self.document
    }

    /// Keep the buffers that define this model, including those used to lay out a level.
    pub(crate) fn load(self, root: &Path, path: &Path) -> Result<Loaded, CookError> {
        let (mut document, mut model) = self.describe(root, path)?;
        let file = root.join(path);
        let blob = document.blob.take();
        let buffers = crate::document::buffers(&document, blob, &file).map_err(|source| {
            CookError::MeshImport {
                path: Some(file),
                source,
            }
        })?;
        if crate::document::is_level(path) {
            let name = crate::document::stem(path);
            let name = name
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let level = crate::level::read(&name, &document, &buffers, &model)?;
            model.notes.extend(level.notes.iter().cloned());
            model.level = Some(std::sync::Arc::new(level));
        }
        Ok(Loaded {
            document,
            buffers,
            model,
        })
    }

    fn describe(self, root: &Path, path: &Path) -> Result<(gltf::Gltf, Model), CookError> {
        let Self {
            document,
            notes,
            blob,
        } = self;
        let directory = path.parent().unwrap_or(Path::new(""));
        let unknown = notes.iter().map(|why| crate::rig::motion::ClipNote {
            clip: None,
            why: why.clone(),
        });
        let mut model = Model {
            clip_notes: unknown.collect(),
            notes,
            ..Model::default()
        };
        for buffer in document.buffers() {
            if let gltf::buffer::Source::Uri(uri) = buffer.source()
                && !uri.starts_with("data:")
            {
                model.buffers.push(beside(directory, uri).ok_or_else(|| {
                    CookError::Source(format!("glTF buffer outside the source tree: {uri}"))
                })?);
            }
        }
        let mut reader = Reader {
            document: &document,
            blob,
            directory,
            base: root.join(directory),
            level: crate::document::is_level(path),
            model: &mut model,
        };
        reader.scene();
        reader.extensions();
        if !crate::document::is_face(path) {
            model.notes.extend(crate::rig::resting_shapes(&document));
        }

        if !crate::document::is_level(path) && !crate::document::is_face(path) {
            let mut left_out = Vec::new();
            model.clips = crate::rig::clips(&document, &mut left_out);
            model
                .notes
                .extend(left_out.iter().map(|note| note.why.clone()));
            model.clip_notes.extend(left_out);
            crate::rig::borrowed::borrow(root, path, &document, &mut model)?;
            model.cloths = crate::rig::cloths(&document, &model.clips);
        }

        Ok((document, model))
    }
}
