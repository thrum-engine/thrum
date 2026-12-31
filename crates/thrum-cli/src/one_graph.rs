//! The page of a game that ties itself to the browser too, as a game with `js-sys` or `wgpu` does.
//!
//! A page has room for one copy of `wasm-bindgen`, and the compiled engine holds one. So this page is
//! built in one graph with the engine's source, from a copy of the game's manifests that names it. The
//! copy stands in the game's `target` folder and stays there, so that only what changed is compiled
//! again. All else in it is a link to the game's own files. The game's files are not touched, and on a
//! Mac or an iPhone it uses the compiled engine like any other.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde_json::Value;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

use crate::{
    Result,
    edition::{dependency_tables, lead, package_of, read_manifest},
    engine::{PAGE, Stage},
    engine_kit::release::say,
    fs::{self, Run as _},
    metadata,
    rules::Cargo,
    source::{GAME_CRATE, SDK, VERSION},
};

/// The crate that ties a page's program to the browser.
const BROWSER: &str = "wasm-bindgen";
/// What goes with one version of it and no other. The tool writes the scripts of a page for that version.
const TIED: [&str; 4] = [BROWSER, "wasm-bindgen-futures", "js-sys", "web-sys"];

/// What of a game's folder has no place in the copy.
const APART: [&str; 6] = [
    "target",
    "export",
    ".git",
    "Cargo.toml",
    "Cargo.lock",
    "rust-project.json",
];

pub(crate) struct Graph {
    game: PathBuf,
    metadata: Value,
}

impl Graph {
    /// The copy of a game that needs one. Most games do not.
    pub(crate) fn of(cargo: &Cargo<'_>, stage: Stage) -> Result<Option<Self>> {
        let Some(engine) = cargo.engine_source()? else {
            return Ok(None);
        };
        let Some(brings) = brings(cargo)? else {
            return Ok(None);
        };
        let source = engine.source()?;
        let path = |key: &str| cargo.metadata[key].as_str().map(Path::new);
        let workspace = path("workspace_root").ok_or("Cargo named no workspace")?;
        let target = path("target_directory").ok_or("Cargo named no target folder")?;
        let name = cargo.game["name"].as_str().unwrap_or_default();
        let root = target.join("sdk").join(name).join("one-graph");
        if !root.is_dir() {
            say(format_args!(
                "thrum: {brings} in this game ties its page to the browser, as the engine does, and a page has room for one of the two. So this page is compiled together with the engine's source, which takes minutes the first time"
            ));
        }
        let lock = fs::read_to_string(source.join("Cargo.lock"))?;
        let engine = Engine {
            folder: source.join("crates/thrum-game"),
            manifest: read_manifest(&source)?,
            lock,
            features: cargo.fit(Some(PAGE), stage)?.features(),
            source,
        };
        let packages = cargo.metadata["packages"].as_array().into_iter().flatten();
        let own = packages
            .filter(|package| package["source"].is_null() && package["name"] != GAME_CRATE)
            .filter_map(|package| Path::new(package["manifest_path"].as_str()?).parent())
            .filter(|folder| folder.starts_with(workspace))
            .chain([workspace])
            .collect();
        mirror(workspace, &root, &own, &|manifest, folder| {
            engine.name_in(manifest, folder, workspace);
        })?;
        let games = fs::read_to_string(workspace.join("Cargo.lock")).unwrap_or_default();
        let both = both(&engine.lock, &games);
        // Cargo changes the copy's own, so what that began as is kept beside it.
        let began = root.with_extension("lock");
        if fs::read_to_string(&began).ok().as_ref() != Some(&both) {
            fs::write(root.join("Cargo.lock"), &both)?;
            fs::write(began, both)?;
        }
        let game = root.join(cargo.directory.strip_prefix(workspace)?);
        let mut asked = cargo.command("metadata");
        let said = asked
            .args(["--format-version", "1"])
            .current_dir(&game)
            .run_and_read()?;
        if !said.status.success() {
            let why = String::from_utf8_lossy(&said.stderr);
            return Err(
                format!("Cargo refused the game with the engine's source in it: {why}").into(),
            );
        }
        let metadata: Value = serde_json::from_slice(&said.stdout)?;
        let mut packages = metadata["packages"].as_array().into_iter().flatten();
        let browser = packages.find(|package| package["name"] == BROWSER);
        let (has, needs) = (
            engine.version(BROWSER).unwrap_or_default(),
            browser.and_then(|package| package["version"].as_str()),
        );
        if let Some(needs) = needs.filter(|needs| *needs != has) {
            return Err(format!(
                "a crate in this game needs {BROWSER} {needs}, and a page has the one of Thrum {VERSION}, which is {has}. `cargo tree --target {PAGE} --invert {BROWSER}` names what uses it: ask for an older version of that"
            )
            .into());
        }
        Ok(Some(Self { game, metadata }))
    }

    /// Cargo for the copy.
    pub(crate) fn cargo<'a>(&'a self, cargo: &Cargo<'a>) -> Result<Cargo<'a>> {
        Ok(Cargo {
            directory: &self.game,
            game: metadata::package(&self.metadata, &self.game)?,
            metadata: &self.metadata,
            ..cargo.clone()
        })
    }
}

/// The game's own dependency that brings its page a way to the browser.
fn brings(cargo: &Cargo<'_>) -> Result<Option<String>> {
    let packages = cargo.metadata["packages"].as_array();
    let mut names = packages.into_iter().flatten().map(|it| &it["name"]);
    if !names.any(|name| name == BROWSER) {
        return Ok(None);
    }
    // Cargo knows whether that is for a page or only for other targets.
    let mut tree = cargo.command("tree");
    tree.args(["--target", PAGE, "--edges", "normal", "--invert", BROWSER]);
    let tree = tree
        .args(["--prefix", "depth", "--format", " {p}"])
        .run_and_read()?;
    let tree = String::from_utf8_lossy(&tree.stdout);
    Ok(led_by(
        &tree,
        cargo.game["name"].as_str().unwrap_or_default(),
    ))
}

/// The game's own dependency that leads to a crate, in what `cargo tree --invert` says of that crate:
/// a line of depth and package for each step from it up to the game.
fn led_by(tree: &str, game: &str) -> Option<String> {
    let mut steps = tree.lines().filter_map(|line| line.split(' ').nth(1));
    let mut last = None;
    steps.find_map(|package| {
        let before = last.replace(package);
        (package == game).then_some(before?.to_owned())
    })
}

struct Engine {
    source: PathBuf,
    /// The folder of the engine's own crate.
    folder: PathBuf,
    /// The manifest of the engine's workspace.
    manifest: DocumentMut,
    /// Its lock file.
    lock: String,
    features: String,
}

impl Engine {
    /// Have a manifest of the game name the engine's source, and in its workspace what else that needs.
    fn name_in(&self, manifest: &mut DocumentMut, folder: &Path, workspace: &Path) {
        for table in dependency_tables(manifest) {
            let names = table.iter().map(|(name, item)| {
                let package = package_of(name, item);
                let tied = TIED.contains(&package).then(|| self.version(package));
                (name.to_owned(), package == GAME_CRATE, tied.flatten())
            });
            for (name, is_engine, tied) in names.collect::<Vec<_>>() {
                if let (Some(version), Some(item)) = (tied, table.get_mut(&name)) {
                    // `cargo add` writes the newest there is, and newer ones come out every few weeks.
                    let version = value(format!("={version}"));
                    if item.is_str() {
                        *item = version;
                    } else if item.get("version").is_some() {
                        item["version"] = version;
                    }
                } else if is_engine {
                    table.remove(&name);
                    // The code says `thrum`, whatever a registry calls the crate.
                    let name = if name == GAME_CRATE { "thrum" } else { &name };
                    table.insert(name, self.line());
                } else if let Some(item) = table.get_mut(&name)
                    && let Some(path) = item.get("path").and_then(Item::as_str)
                {
                    let whole = lead(folder, path);
                    if !whole.starts_with(workspace) {
                        item["path"] = value(whole.to_string_lossy().into_owned());
                    }
                }
            }
        }
        if folder != workspace {
            return;
        }
        // The engine's own changes to other people's crates.
        let patches = child(child(manifest.as_table_mut(), "patch"), "crates-io");
        for (name, item) in self.entries(&["patch", "crates-io"]) {
            let path = item.get("path").and_then(Item::as_str);
            if let Some(path) = path.filter(|_| !patches.contains_key(name)) {
                let mut patch = toml_edit::InlineTable::new();
                let path = self.source.join(path).to_string_lossy().into_owned();
                patch.insert("path", path.into());
                patches.insert(name, value(patch));
            }
        }
        // Every save links the engine again, so it is small, and players' pages are what the game says.
        for (ours, theirs) in [("dev", "game-dev-web"), ("release", "release")] {
            let profile = child(child(manifest.as_table_mut(), "profile"), ours);
            let packages = child(profile, "package");
            for (name, item) in self.entries(&["profile", theirs, "package"]) {
                if !packages.contains_key(name) {
                    packages.insert(name, item.clone());
                }
            }
        }
    }

    /// The entries of a table of the engine's workspace.
    fn entries(&self, path: &[&str]) -> impl Iterator<Item = (&str, &Item)> {
        let mut item = Some(self.manifest.as_item());
        for key in path {
            item = item.and_then(|item| item.get(key));
        }
        let table = item.and_then(Item::as_table_like);
        table.into_iter().flat_map(|table| table.iter())
    }

    /// The version of somebody else's crate that the engine was made with.
    fn version(&self, name: &str) -> Option<&str> {
        let mut entries = self.lock.split(PACKAGE);
        let entry = entries.find(|entry| field(entry, "name") == Some(name));
        field(entry?, "version")
    }

    fn line(&self) -> Item {
        let mut line = toml_edit::InlineTable::new();
        line.insert("package", SDK.into());
        line.insert("path", self.folder.to_string_lossy().into_owned().into());
        line.insert("default-features", false.into());
        let features = self.features.split(',').filter(|name| *name != "dev");
        line.insert("features", features.collect::<toml_edit::Array>().into());
        value(line)
    }
}

fn child<'a>(table: &'a mut dyn TableLike, name: &str) -> &'a mut dyn TableLike {
    let child = table.entry(name).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let child = child.as_table_like_mut();
    child.expect("Cargo read this manifest, where it is a table")
}

/// Make a folder with everything that is in another as links, and with the manifests changed. A folder
/// that holds one of the packages in `own` is a real one, down to the package.
fn mirror(
    from: &Path,
    to: &Path,
    own: &BTreeSet<&Path>,
    change: &dyn Fn(&mut DocumentMut, &Path),
) -> Result<()> {
    if to.symlink_metadata().is_ok_and(|now| now.is_symlink()) {
        fs::remove_file(to)?;
    }
    fs::create_dir_all(to)?;
    let mut wanted: BTreeSet<_> = APART.map(Into::into).into();
    for entry in fs::read_dir(from)?.flatten() {
        let (name, here) = (entry.file_name(), entry.path());
        if APART.iter().any(|apart| name == *apart) {
            continue;
        }
        let there = to.join(&name);
        if own.iter().any(|package| package.starts_with(&here)) {
            mirror(&here, &there, own, change)?;
        } else if there.read_link().ok().as_deref() != Some(&here) {
            remove(&there)?;
            metadata::link(&here, &there)?;
        }
        wanted.insert(name);
    }
    for entry in fs::read_dir(to)?.flatten() {
        if !wanted.contains(&entry.file_name()) {
            remove(&entry.path())?;
        }
    }
    if from.join("Cargo.toml").is_file() {
        let mut manifest = read_manifest(from)?;
        change(&mut manifest, from);
        let (file, text) = (to.join("Cargo.toml"), manifest.to_string());
        // Cargo reads it again when it is newer.
        if fs::read_to_string(&file).ok().as_ref() != Some(&text) {
            fs::write(file, text)?;
        }
    }
    Ok(())
}

fn remove(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(now) if now.is_dir() => fs::remove_dir_all(path)?,
        Ok(_) => fs::remove_file(path)?,
        Err(_) => {}
    }
    Ok(())
}

/// What begins a package in a lock file.
const PACKAGE: &str = "[[package]]\n";

/// What a package in a lock file says of itself.
fn field<'a>(entry: &'a str, key: &str) -> Option<&'a str> {
    let mut lines = entry.lines();
    let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "));
    value.map(|value| value.trim_matches('"'))
}

/// A lock file with the engine's versions, and the game's of what the engine does not use. Cargo leaves
/// out what no package needs.
fn both(engine: &str, game: &str) -> String {
    /// The package, and which of its versions stand for one another.
    fn kind(entry: &str) -> Option<(String, String)> {
        let version = field(entry, "version")?;
        let mut numbers = version.split('.');
        let mut same = String::new();
        for number in numbers.by_ref() {
            same = format!("{same}{number}.");
            if number != "0" {
                break;
            }
        }
        Some((field(entry, "name")?.to_owned(), same))
    }
    let here: BTreeSet<_> = engine.split(PACKAGE).filter_map(kind).collect();
    let mut lock = engine.trim_end().to_owned();
    for entry in game.split(PACKAGE).skip(1) {
        if kind(entry).is_some_and(|kind| kind.0 != GAME_CRATE && !here.contains(&kind)) {
            lock = format!("{lock}\n\n{PACKAGE}{}", entry.trim_end());
        }
    }
    lock + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_own_crate_that_reaches_for_the_browser_is_named() {
        let tree = "0 wasm-bindgen v0.2.130\n1 js-sys v0.3.107\n2 web-sys v0.3.107\n3 wgpu v30.0.1\n4 six v0.1.0 (/six)\n3 wgpu-types v30.0.2\n4 wgpu v30.0.1 (*)\n";
        assert_eq!(led_by(tree, "six").as_deref(), Some("wgpu"));
        assert_eq!(
            led_by("0 wasm-bindgen v0.2.130\n1 six v0.1.0\n", "six").as_deref(),
            Some("wasm-bindgen")
        );
        assert_eq!(led_by("", "six"), None);
    }

    #[test]
    fn a_games_copy_names_the_engines_source_and_leaves_the_game_alone() {
        let temp = std::env::temp_dir().join(format!("thrum-one-graph-{}", std::process::id()));
        let _old = fs::remove_dir_all(&temp);
        let write = |name: &str, text: &str| {
            let file = temp.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        let manifest = "[package]\nname = \"game\"\n\n[workspace]\n\n[dependencies]\nthrum-engine = \"=0.2.0\"\njs-sys = \"0.3.107\"\nrules = { path = \"rules\" }\nshared = { path = \"../shared\" }\n";
        write("game/Cargo.toml", manifest);
        write("game/src/lib.rs", "");
        write("game/target/old", "");
        write(
            "game/rules/Cargo.toml",
            "[package]\nname = \"rules\"\n\n[dependencies]\nthrum-engine = { version = \"=0.2.0\" }\njs-sys = { version = \"0.3.107\", features = [\"std\"] }\n",
        );
        write("game/rules/src/lib.rs", "");
        let workspace = "[patch.crates-io]\nwgpu = { path = \"vendor/wgpu\" }\n\n[profile.game-dev-web.package.\"*\"]\nopt-level = \"s\"\n";
        let engine = Engine {
            source: "/engine".into(),
            folder: "/engine/crates/thrum-game".into(),
            manifest: workspace.parse().unwrap(),
            lock: "[[package]]\nname = \"js-sys\"\nversion = \"0.3.106\"\n".to_owned(),
            features: "play,ui,dev".to_owned(),
        };
        let (game, copy) = (temp.join("game"), temp.join("game/target/one-graph"));
        let own = [game.as_path(), &game.join("rules")].map(Path::to_owned);
        let own = own.iter().map(PathBuf::as_path).collect();
        let make = || {
            mirror(&game, &copy, &own, &|manifest, folder| {
                engine.name_in(manifest, folder, &game);
            })
            .unwrap();
        };
        make();
        let read = |name: &str| read_manifest(&copy.join(name)).unwrap();
        let root = read("");
        let line = &root["dependencies"]["thrum"];
        assert_eq!(line["package"].as_str(), Some(SDK));
        assert_eq!(line["path"].as_str(), Some("/engine/crates/thrum-game"));
        assert_eq!(line["features"].to_string().trim(), "[\"play\", \"ui\"]");
        assert_eq!(root["dependencies"]["js-sys"].as_str(), Some("=0.3.106"));
        assert_eq!(
            root["dependencies"]["rules"]["path"].as_str(),
            Some("rules")
        );
        let shared = root["dependencies"]["shared"]["path"].as_str().unwrap();
        assert_eq!(Path::new(shared), temp.join("shared"));
        let patch = &root["patch"]["crates-io"]["wgpu"]["path"];
        assert_eq!(patch.as_str(), Some("/engine/vendor/wgpu"));
        let level = &root["profile"]["dev"]["package"]["*"]["opt-level"];
        assert_eq!(level.as_str(), Some("s"));
        let rules = read("rules");
        assert_eq!(
            rules["dependencies"]["thrum"]["package"].as_str(),
            Some(SDK)
        );
        let tied = &rules["dependencies"]["js-sys"];
        assert_eq!(tied["version"].as_str(), Some("=0.3.106"));
        assert!(tied.get("features").is_some());
        assert!(rules.get("patch").is_none());
        assert_eq!(copy.join("src").read_link().unwrap(), game.join("src"));
        assert!(!copy.join("target").exists());

        // The game's own files stay as they are, and what it loses goes from the copy too.
        assert_eq!(
            fs::read_to_string(game.join("Cargo.toml")).unwrap(),
            manifest
        );
        write("game/build.rs", "");
        make();
        assert!(copy.join("build.rs").is_file());
        fs::remove_file(game.join("build.rs")).unwrap();
        make();
        assert!(copy.join("build.rs").symlink_metadata().is_err());
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn the_engines_versions_win_and_the_games_others_stay() {
        let entry = |name: &str, version: &str| {
            format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n")
        };
        let lock = |entries: &[String]| format!("version = 4\n\n{}", entries.join("\n"));
        let engine = lock(&[entry("glam", "0.33.1"), entry("serde", "1.0.1")]);
        let game = lock(&[
            entry("glam", "0.33.9"),
            entry("rand", "0.9.0"),
            entry("serde", "2.0.0"),
            entry(GAME_CRATE, "0.2.0"),
        ]);
        let both = both(&engine, &game);
        let names: Vec<_> = both.lines().filter(|line| line.contains(" = ")).collect();
        assert_eq!(
            names.join(" ").replace(" = ", "="),
            "version=4 name=\"glam\" version=\"0.33.1\" name=\"serde\" version=\"1.0.1\" name=\"rand\" version=\"0.9.0\" name=\"serde\" version=\"2.0.0\""
        );
    }
}
