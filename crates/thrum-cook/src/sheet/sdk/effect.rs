//! I/O for the cooker's authored effects. Source and catalog contracts live
//! in the same leaf used by headless games.
use crate::fs;
use serde_json::Value;
use std::path::{Path, PathBuf};
use thrum_schema::{
    Diagnostic,
    effect::{self, EffectRecord, Names},
};

pub(super) use thrum_schema::effect::is_effect;

/// An effect whose file's name does not say so, which would be drawn as nothing with nobody told.
/// A game's own content may call a type `Effect` as well, so that one counts among the effects alone.
pub(super) fn misnamed(root: &Path, path: &Path) -> std::io::Result<Option<Diagnostic>> {
    if path.extension().is_none_or(|ending| ending != "ron") {
        return Ok(None);
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        // It is no effect, and whoever loads it says what is wrong with it.
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(effect::misnamed(root, path, &text))
}

pub(super) fn records(
    root: &Path,
    mut paths: Vec<PathBuf>,
    names: &Names,
) -> Result<Result<Vec<Value>, Diagnostic>, Box<dyn std::error::Error>> {
    paths.sort_unstable();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(effect) = effect::logical_name(root, &path) else {
            continue;
        };
        let text = fs::read_to_string(&path)?;
        let spec = match names.load(&path, &text) {
            Ok(spec) => spec,
            Err(error) => return Ok(Err(error)),
        };
        out.push(serde_json::to_value(EffectRecord { effect, spec })?);
    }
    Ok(Ok(out))
}
