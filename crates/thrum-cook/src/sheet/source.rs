//! Read a sprite sheet from its SDK description or a sheet.json folder.
use std::collections::BTreeSet;
use std::path::Path;

use super::{
    Description, Frame, GUTTER, PreparedSheet, frame_rect, invalid, is_sdk_description, pages, sdk,
};
use crate::CookError;

pub(crate) fn prepare<'a>(
    path: &Path,
    description: &[u8],
    sources: impl Iterator<Item = Result<(&'a Path, Vec<u8>), CookError>>,
) -> Result<PreparedSheet, CookError> {
    if is_sdk_description(path) {
        return sdk::prepare(path, description, sources);
    }
    let description: Description = serde_json::from_slice(description)
        .map_err(|error| invalid(format!("sheet.json: {error}")))?;
    if !description.density.is_finite() || description.density <= 0.0 {
        return Err(invalid("sheet.json: density must be finite and positive"));
    }
    if !(12..=2048).contains(&description.page_size)
        || !description.page_size.is_multiple_of(GUTTER)
    {
        return Err(invalid(
            "sheet.json: page_size must be a multiple of four from 12 to 2048",
        ));
    }
    let mut images = Vec::new();
    let mut frames = Vec::new();
    let mut files = BTreeSet::new();
    let mut names = BTreeSet::new();
    for source in sources {
        let (path, bytes) = source?;
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid(format!("invalid sheet image name: {}", path.display())))?;
        let stem = path
            .file_stem()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid(format!("invalid sheet frame name: {file}")))?;
        files.insert(file);
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map_err(|error| invalid(format!("{file}: {error}")))?
            .into_rgba8();
        let [w, h] = [image.width(), image.height()];
        let grid = description.grids.get(file);
        let size = grid.copied().unwrap_or([w, h]);
        if size.contains(&0) || !w.is_multiple_of(size[0]) || !h.is_multiple_of(size[1]) {
            return Err(invalid(format!("{file}: grid cells must divide the image")));
        }
        let cols = w / size[0];
        for y in 0..h / size[1] {
            for x in 0..cols {
                let name =
                    grid.map_or_else(|| stem.to_owned(), |_| format!("{stem}.{}", y * cols + x));
                if !names.insert(name.clone()) {
                    return Err(invalid(format!("duplicate sheet frame name {name}")));
                }
                let cell = [x * size[0], y * size[1]];
                let rect = frame_rect(&description, &name, &image, cell, size)?;
                frames.push(Frame {
                    name,
                    image: images.len(),
                    cell,
                    rect,
                });
            }
        }
        images.push(image);
    }
    for file in description.grids.keys() {
        if !files.contains(file.as_str()) {
            return Err(invalid(format!("sheet.json: missing image {file}")));
        }
    }
    for name in description.pivots.keys().chain(&description.tiles) {
        if !names.contains(name) {
            return Err(invalid(format!("sheet.json: missing frame {name}")));
        }
    }
    if frames.is_empty() {
        return Err(invalid("sheet folder has no PNG frames"));
    }
    frames.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    pages::pack(&description, frames, &images)
}
