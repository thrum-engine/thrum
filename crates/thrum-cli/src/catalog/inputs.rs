//! Shared inputs for catalog entries and ground maps.
use crate::fs;
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
};

/// What a game's rules read of its models and levels, from the game's folder.
pub(crate) const SCENERY: &str = "src/art.world";

pub(crate) fn files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if root.is_dir() {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                files.extend(self::files(&entry.path())?);
            } else {
                files.push(entry.path());
            }
        }
        files.sort_unstable();
    }
    Ok(files)
}

pub(super) fn diagnostic(value: &Value, json_mode: bool) -> String {
    if json_mode {
        return value.to_string();
    }
    let text = |name| value[name].as_str().unwrap_or_default();
    format!(
        "{}:{}:{}: {}: {}. {}",
        text("file"),
        value["line"],
        value["column"],
        text("code"),
        text("message"),
        text("suggested_fix")
    )
}
