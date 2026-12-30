//! The data that an opened or reloaded development page reads from its edition.
//! A pending rules check uses its own bundle until the browser accepts it.

use crate::{Result, catalog, fs};
use serde_json::Value;
use std::{collections::BTreeMap, fmt::Write as _, io, path::Path};

pub(super) struct Input(&'static str);

const PASS: &str = "pass.json";
pub(super) const CONTENT: &str = "content.json";
pub(super) const EFFECTS: &str = "effects.json";
pub(super) const SHADERS: &str = "shaders.json";

impl Input {
    pub(super) fn requested(path: &str) -> Option<Self> {
        let name = path.strip_prefix("/__thrum/")?;
        [PASS, CONTENT, EFFECTS, SHADERS]
            .into_iter()
            .find(|&file| file == name)
            .map(Self)
    }

    pub(super) fn read(self, root: &Path) -> io::Result<Vec<u8>> {
        fs::read(root.join(self.0))
    }
}

pub(super) fn write_content(base: &Path, root: &Path) -> Result<()> {
    let mut entries = BTreeMap::new();
    for file in catalog::files(&base.join("assets/content"))?
        .into_iter()
        .filter(|file| file.extension().is_some_and(|ext| ext == "ron"))
    {
        let key = file
            .strip_prefix(base)?
            .to_str()
            .ok_or("non-UTF-8 content path")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        entries.insert(key, fs::read_to_string(file)?);
    }
    if let Ok(scenery) = fs::read(base.join(catalog::SCENERY)) {
        let mut digits = String::with_capacity(scenery.len() * 2);
        for byte in scenery {
            write!(digits, "{byte:02x}")?;
        }
        entries.insert(catalog::SCENERY.into(), digits);
    }
    fs::write(root.join(CONTENT), serde_json::to_vec(&entries)?)?;
    Ok(())
}

pub(super) fn write(base: &Path, root: &Path, pass: &Value) -> Result<()> {
    write_content(base, root)?;
    fs::write(
        root.join(SHADERS),
        serde_json::to_vec(&catalog::shaders(&base.join("assets"), true)?)?,
    )?;
    // Null keeps the compiled catalog. An empty object replaces it after the last deletion.
    fs::write(root.join(EFFECTS), b"null")?;
    fs::write(root.join(PASS), serde_json::to_vec(pass)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Server;
    use super::*;
    use serde_json::json;
    use thrum_test_support::Scratch;

    #[test]
    fn opening_the_page_reads_the_accepted_edition_after_a_content_refusal() -> Result<()> {
        let game = Scratch::new("web-inputs");
        let base = game.path();
        let root = base.join("page");
        let files = base.join("assets/content");
        fs::create_dir_all(&root)?;
        fs::create_dir_all(&files)?;
        let sign = files.join("sign.ron");
        fs::write(&sign, "North")?;
        let pass = json!({"revision": 8});
        write(base, &root, &pass)?;
        let page = Server::at_rest(root);
        let read = |path| -> Result<Value> {
            let input = Input::requested(path).expect("a development page input");
            Ok(serde_json::from_slice(&input.read(
                &page.edition.lock().expect("game server edition").root,
            )?)?)
        };
        assert!(Input::requested("/__thrum/candidate/pass.json").is_none());
        assert_eq!(read("/__thrum/pass.json")?, pass);
        assert_eq!(read("/__thrum/shaders.json")?, json!({}));
        assert_eq!(read("/__thrum/effects.json")?, Value::Null);
        page.store_effects(&BTreeMap::new())?;
        assert_eq!(read("/__thrum/effects.json")?, json!({}));
        let content = "/__thrum/content.json";
        let key = "assets/content/sign.ron";
        assert_eq!(read(content)?[key], "North");
        fs::write(&sign, "South")?;
        let result = page.refresh_content(base, || {
            assert_eq!(read(content)?[key], "South");
            Err("content refused".into())
        });
        assert_eq!(result.unwrap_err().to_string(), "content refused");
        assert_eq!(read(content)?[key], "North");
        Ok(())
    }
}
