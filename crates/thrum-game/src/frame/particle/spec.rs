//! Source fallback for native games without a prepared effect catalog.
//! Finish collecting sheet names before resolving any references.
use crate::{Error, Result, data::schema_id};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use thrum_schema::{
    Diagnostic,
    effect::{self, EffectSpec, Names},
    sheet,
};

fn refused(issue: Diagnostic) -> Error {
    Error::refused(
        issue.code,
        format!("{}:{}:{}", issue.file, issue.line, issue.column),
        issue.message,
        issue
            .suggested_fix
            .unwrap_or_else(|| "Correct the named field in this file.".into()),
    )
}

fn unreadable(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    |why| Error::invalid(path.display().to_string(), why.to_string())
}

fn sources(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(unreadable(&dir))? {
            let entry = entry.map_err(unreadable(&dir))?;
            let kind = entry.file_type().map_err(unreadable(&dir))?;
            let path = entry.path();
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "ron") {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}

pub(crate) fn load_effects_from_dir(root: &Path) -> Result<BTreeMap<u128, EffectSpec>> {
    let mut map = BTreeMap::new();
    if !root.try_exists().map_err(unreadable(root))? {
        return Ok(map);
    }
    let mut names = Names::default();
    let mut effects = Vec::new();
    for path in sources(root)? {
        if effect::is_effect(&path) {
            effects.push(path);
        } else if sheet::is_sheet(&path) {
            let name = sheet::logical_name(root, &path)
                .ok_or_else(|| Error::invalid("sheet", "file outside asset root"))?;
            let text = fs::read_to_string(&path).map_err(unreadable(&path))?;
            let sheet = sheet::load(&path, &text).map_err(refused)?;
            names.add_sheet(&name, &sheet.frames, sheet.clips.keys());
        } else {
            // Invalid UTF-8 in unrelated content belongs to its own reader.
            match fs::read_to_string(&path) {
                Ok(text) => {
                    if let Some(issue) = effect::misnamed(root, &path, &text) {
                        return Err(refused(issue));
                    }
                }
                Err(why) if why.kind() == std::io::ErrorKind::InvalidData => {}
                Err(why) => return Err(unreadable(&path)(why)),
            }
        }
    }
    for path in effects {
        let logical = effect::logical_name(root, &path)
            .ok_or_else(|| Error::invalid("effect", "expected a UTF-8 asset path"))?;
        let text = fs::read_to_string(&path).map_err(unreadable(&path))?;
        let spec = names.load(&path, &text).map_err(refused)?;
        map.insert(schema_id(&logical, &[]), spec);
    }
    Ok(map)
}
