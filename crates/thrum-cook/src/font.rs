//! Cook font source folders into a validated table and ordinary pixel-kind sheets.

use std::path::{Path, PathBuf};

use crate::CookError;
use atlas::{Font, invalid};
use serde::Deserialize;

mod atlas;
mod outline;
mod pixel;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Description {
    Outline {
        file: String,
        sizes: Vec<outline::Size>,
        #[serde(default = "all_scales")]
        scales: Vec<u32>,
        characters: Option<String>,
    },
    Pixel {
        file: String,
        cell: [u32; 2],
        baseline: u32,
        characters: Vec<pixel::GridEntry>,
        #[serde(default)]
        outline: bool,
    },
}

fn all_scales() -> Vec<u32> {
    vec![1, 2, 3]
}

pub(crate) fn is_description(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "font.json")
}

fn is_input(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["ttf", "otf", "png"]
            .iter()
            .any(|ext| extension.eq_ignore_ascii_case(ext))
    })
}

/// Read only the input name so an invalid strike or repertoire still owns its source file.
pub(crate) fn input_path(path: &Path, description: &[u8]) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Input {
        file: String,
    }
    let input: Input = serde_json::from_slice(description).ok()?;
    let name = Path::new(&input.file);
    (name.file_name()? == name.as_os_str() && is_input(name)).then(|| path.with_file_name(name))
}

pub(crate) fn cook<'a>(
    description: &[u8],
    inputs: impl Iterator<Item = Result<(&'a Path, Vec<u8>), CookError>>,
) -> Result<Vec<u8>, CookError> {
    let description: Description = serde_json::from_slice(description).map_err(invalid)?;
    let (Description::Outline { file, .. } | Description::Pixel { file, .. }) = &description;
    let bytes = inputs
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .find(|(path, _)| path.file_name().is_some_and(|name| name == file.as_str()))
        .ok_or_else(|| invalid(format!("missing font input {file}")))?
        .1;
    let mut font = Font::default();
    match description {
        Description::Outline {
            sizes,
            scales,
            characters,
            ..
        } => {
            outline::cook(&mut font, bytes, &sizes, &scales, characters.as_deref())?;
        }
        Description::Pixel {
            cell,
            baseline,
            characters,
            outline,
            ..
        } => {
            pixel::cook(&mut font, &bytes, cell, baseline, characters, outline)?;
        }
    }
    font.encode()
}
