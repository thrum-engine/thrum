use crate::fs;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use crate::{
    Result, catalog,
    direct::Sources,
    engine::Cargo,
    metadata::{target, text},
    rules::package,
};
use serde_json::Value;

pub(super) mod reported;

/// The state of the files that the game is built from.
pub(crate) fn saved_files(cargo: &Cargo<'_>) -> Result<u64> {
    Changes::new(cargo).map(|changes| changes.digest())
}

const QUIET: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Stamp {
    modified: Option<SystemTime>,
    bytes: u64,
    // A copy or atomic rename can preserve the modification time and length.
    #[cfg(unix)]
    changed: (u64, i64, i64),
}

impl Stamp {
    fn file(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            modified: meta.modified().ok(),
            bytes: meta.len(),
            #[cfg(unix)]
            changed: (meta.ino(), meta.ctime(), meta.ctime_nsec()),
        }
    }
}

/// One file can be both a compiler input and a live asset. An include in a
/// dependency can also end in .wgsl without being part of the game's assets.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Readers {
    compiler: Option<Stamp>,
    asset: Option<Asset>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Asset {
    Content(Stamp),
    Shader(Stamp),
    Effect(Stamp),
    Layers(u64),
    Model(Model),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Model {
    program: u64,
    world: u64,
}

type Files = BTreeMap<PathBuf, Readers>;

// The bytes admitted with each generated path. Compare only after a save
// changed its stamp, never in the idle loop.
type Expanded = BTreeMap<PathBuf, (Stamp, [u8; 32])>;

/// Stable snapshots of build inputs; cooked outputs and generated catalog are not edit signals.
pub(super) struct Changes {
    base: PathBuf,
    workspace: PathBuf,
    rules: Option<(PathBuf, PathBuf)>,
    tried: Files,
    pending: Option<(Files, Instant)>,
    models: RefCell<Models>,
    external: BTreeSet<PathBuf>,
    // Files that only the compiler could name, as of the last built program.
    expanded: Expanded,
    // A first observation cannot consume an edit that raced the compiler.
    retry: Cell<bool>,
}

impl Changes {
    pub(super) fn new(cargo: &Cargo<'_>) -> Result<Self> {
        let base = cargo.directory;
        let workspace = workspace(cargo.metadata, base);
        let rules = local_rules(cargo)?;
        let models = RefCell::default();
        let external = Sources::new(cargo, true)?.files();
        Ok(Self {
            base: base.to_owned(),
            tried: snapshot(base, &workspace, rules.as_ref(), &models, external.iter())?,
            external,
            expanded: BTreeMap::new(),
            retry: Cell::new(false),
            models,
            workspace,
            rules,
            pending: None,
        })
    }

    pub(super) fn retarget(&mut self, cargo: &Cargo<'_>) -> Result<()> {
        let workspace = workspace(cargo.metadata, &self.base);
        let rules = local_rules(cargo)?;
        // The same Cargo targets can name different modules or includes
        // after a source save. Follow them once here, never in the idle poll.
        let external = Sources::new(cargo, true)?.files();
        if self.workspace != workspace || self.rules != rules || self.external != external {
            let mut tried = snapshot(
                &self.base,
                &workspace,
                rules.as_ref(),
                &self.models,
                external.iter().chain(self.expanded.keys()),
            )?;
            for (file, stamp) in &mut tried {
                if let Some(previous) = self.tried.get(file) {
                    *stamp = *previous;
                }
            }
            self.external = external;
            self.tried = tried;
            self.workspace = workspace;
            self.rules = rules;
        }
        Ok(())
    }

    /// The files as they are, in one number.
    pub(super) fn digest(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.tried.hash(&mut hasher);
        hasher.finish()
    }

    pub(super) fn settling(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn quiet_remaining(&self) -> Option<Duration> {
        self.pending
            .as_ref()
            .map(|(_, since)| QUIET.saturating_sub(since.elapsed()))
    }

    pub(super) fn ready(&mut self) -> Result<bool> {
        let current = snapshot(
            &self.base,
            &self.workspace,
            self.rules.as_ref(),
            &self.models,
            self.external.iter().chain(self.expanded.keys()),
        )?;
        if current == self.tried && !self.retry.get() {
            self.pending = None;
            return Ok(false);
        }
        if let Some((previous, since)) = &self.pending
            && *previous == current
        {
            // Require a second stable observation, including for atomic editor
            // renames. A short quiet period keeps multi-file saves together.
            if since.elapsed() >= QUIET {
                self.pending = None;
                self.retry.set(false);
                self.tried = current;
                return Ok(true);
            }
            return Ok(false);
        }
        self.pending = Some((current, Instant::now()));
        Ok(false)
    }
}

fn workspace(metadata: &Value, base: &Path) -> PathBuf {
    metadata["workspace_root"]
        .as_str()
        .map_or_else(|| base.to_owned(), PathBuf::from)
}

fn local_rules(cargo: &Cargo<'_>) -> Result<Option<(PathBuf, PathBuf)>> {
    let Some((_, package)) = cargo.rules_package()? else {
        return Ok(None);
    };
    if !package["source"].is_null() {
        return Ok(None);
    }
    let manifest = PathBuf::from(text(package, "manifest_path")?);
    let target = Path::new(text(target(package)?, "src_path")?);
    let source = target.parent().ok_or("rules target has no folder")?;
    Ok(Some((manifest, source.to_owned())))
}

fn snapshot<'a>(
    base: &Path,
    workspace: &Path,
    rules: Option<&(PathBuf, PathBuf)>,
    models: &RefCell<Models>,
    external: impl Iterator<Item = &'a PathBuf>,
) -> Result<Files> {
    let mut models = models.borrow_mut();
    let mut source = catalog::files(&base.join("src"))?;
    let mut manifests = vec![base.join("Cargo.toml"), workspace.join("Cargo.lock")];
    if base != workspace {
        manifests.push(workspace.join("Cargo.toml"));
    }
    if let Some((manifest, source_dir)) = rules {
        source.extend(catalog::files(source_dir)?);
        manifests.push(manifest.clone());
    }
    for ancestor in base.ancestors() {
        manifests.push(ancestor.join(".cargo/config.toml"));
        manifests.push(ancestor.join(".cargo/config"));
    }
    manifests.push(base.join("build.rs"));
    let mut files = Files::new();
    for path in source
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .chain(manifests)
        .chain(external.cloned())
    {
        match fs::metadata(&path) {
            Ok(meta) => {
                files.entry(path).or_default().compiler = Some(Stamp::file(&meta));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    let assets = base.join("assets");
    let content = assets.join("content");
    for path in catalog::files(&assets)? {
        // A model's box and clips or a track's layers affect the catalog.
        // An ordinary texture edit only needs cooking, unless Rust embeds it.
        let asset = if catalog::is_shader(&path) {
            Some(Asset::Shader(Stamp::file(&fs::metadata(&path)?)))
        } else if catalog::is_effect(&path) {
            Some(Asset::Effect(Stamp::file(&fs::metadata(&path)?)))
        } else if catalog::is_model(&path) {
            models.stamp(&assets, &path)?.map(Asset::Model)
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".music.ron"))
            && let Ok(text) = fs::read_to_string(&path)
        {
            Some(Asset::Layers(layers_stamp(&text)))
        } else if path.starts_with(&content) {
            Some(Asset::Content(Stamp::file(&fs::metadata(&path)?)))
        } else {
            None
        };
        if let Some(asset) = asset {
            files.entry(path).or_default().asset = Some(asset);
        }
    }
    Ok(files)
}

/// What the catalog lists of each model, read again only when a file of the model changes.
#[derive(Default)]
struct Models(BTreeMap<PathBuf, Listed>);

struct Listed {
    /// The model's file and its external buffers as they were read.
    files: Vec<(PathBuf, Option<Stamp>)>,
    /// What its program names, and what its rules read.
    stamp: Option<Model>,
}

impl Models {
    /// A model that cannot be read keeps what it had, for the cooker to report.
    fn stamp(&mut self, assets: &Path, path: &Path) -> Result<Option<Model>> {
        let now = |path: &Path| fs::metadata(path).ok().map(|meta| Stamp::file(&meta));
        let earlier = self.0.get(path);
        if let Some(listed) = earlier
            && listed.files.iter().all(|(path, then)| now(path) == *then)
        {
            return Ok(listed.stamp);
        }
        let mut stamp = earlier.and_then(|listed| listed.stamp);
        let mut files = vec![(path.to_owned(), now(path))];
        if let Some(listed) = thrum_cook::sdk_model(assets, path)? {
            files.extend(listed.files.into_iter().map(|path| {
                let stamp = now(&path);
                (path, stamp)
            }));
            let mut hasher = DefaultHasher::new();
            listed.program.hash(&mut hasher);
            stamp = Some(Model {
                program: hasher.finish(),
                world: listed.world,
            });
        }
        self.0.insert(path.to_owned(), Listed { files, stamp });
        Ok(stamp)
    }
}

fn layers_stamp(text: &str) -> u64 {
    let list = text
        .find("layers")
        .and_then(|at| text[at..].find(']').map(|end| &text[at..=at + end]))
        .unwrap_or_default();
    let mut hasher = DefaultHasher::new();
    list.split_whitespace()
        .for_each(|word| word.hash(&mut hasher));
    hasher.finish()
}

/// Compare saves with the last *accepted* edition. File times alone would
/// rebuild Rust after backing out a refused change or rewriting the same bytes.
pub(super) struct Edition {
    // The Mac host normally reads records at startup. The independent replay
    // must use the exact bytes admitted with this edition, even after a refusal.
    pub(super) records: Option<BTreeMap<String, String>>,
    code: [u8; 32],
    /// The part of `code` that is not the game's own hand-written Rust: manifests, the lockfile,
    /// Cargo's configuration, a build script, a rules package and the generated catalog.
    pub(super) fixed: [u8; 32],
    pub(super) inputs: package::Inputs,
    content: [u8; 32],
    world: [u8; 32],
    shaders: [u8; 32],
    effects: [u8; 32],
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent reload lanes: code, content, shaders, effects"
)]
pub(super) struct Plan {
    pub(super) code: bool,
    /// Whether `content` is so because the rules read something else of a model or a level.
    pub(super) world: bool,
    pub(super) content: bool,
    pub(super) shaders: bool,
    pub(super) effects: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Check {
    Startup,
    Candidate,
    Published,
}

impl Edition {
    pub(super) fn since(&self, prior: &Self) -> Plan {
        Plan {
            code: self.code != prior.code,
            world: self.world != prior.world,
            content: self.content != prior.content || self.world != prior.world,
            shaders: self.shaders != prior.shaders,
            effects: self.effects != prior.effects,
        }
    }
}

impl Changes {
    pub(super) fn read(&mut self, keep_records: bool) -> Result<Edition> {
        let (files, edition) = self.sample(keep_records)?;
        self.retry.set(false);
        self.tried = files;
        self.pending = None;
        Ok(edition)
    }

    // A client waiting to compare editions needs the bytes, even when
    // a save preserved the timestamp. Never consume a watcher change here.
    pub(super) fn verify(&self, accepted: &Edition, check: Check) -> Result<()> {
        let current = self.sample(false)?.1;
        let rewritten = current.inputs.game != accepted.inputs.game;
        // A data save during startup can still be handled by the watcher.
        // Never start from a library compiled across multiple Rust saves.
        if matches!(check, Check::Startup) {
            if rewritten {
                return Err("the game files changed while compiling the first build. Wait for the save to finish and start the game again".into());
            }
            return Ok(());
        }
        let changes = current.since(accepted);
        if changes.code
            || changes.content
            || changes.shaders
            || changes.effects
            || (matches!(check, Check::Candidate) && rewritten)
        {
            return Err("the game files changed before they could be confirmed. Wait for the save to finish and retry the experiment".into());
        }
        Ok(())
    }

    fn sample(&self, keep_records: bool) -> Result<(Files, Edition)> {
        let files = snapshot(
            &self.base,
            &self.workspace,
            self.rules.as_ref(),
            &self.models,
            self.external.iter().chain(self.expanded.keys()),
        )?;
        let edition = self.edition(&files, keep_records)?;
        Ok((files, edition))
    }

    fn edition(&self, files: &Files, keep_records: bool) -> Result<Edition> {
        use sha2::{Digest, Sha256};
        let root = self.base.join("assets/content");
        let (source, catalog) = (self.base.join("src"), self.base.join("src/art.rs"));
        let mut fixed = Sha256::new();
        let mut records = keep_records.then(BTreeMap::new);
        let mut package = self.rules.as_ref().map(|_| Sha256::new());
        // Decide whether to build from bytes alone. Once compiling, also
        // distinguish separate writes of the same bytes. If B was replaced
        // with C during Cargo, restoring B must not reuse C under B's key.
        let mut writes = DefaultHasher::new();
        let (mut code, mut content, mut shaders, mut effects) =
            (Sha256::new(), Sha256::new(), Sha256::new(), Sha256::new());
        let mut world = Sha256::new();
        for (path, readers) in files {
            let name = path.as_os_str().as_encoded_bytes();
            let live = match readers.asset {
                Some(Asset::Content(_)) => Some(&mut content),
                Some(Asset::Shader(_)) => Some(&mut shaders),
                Some(Asset::Effect(_)) => Some(&mut effects),
                Some(Asset::Layers(program) | Asset::Model(Model { program, .. })) => {
                    program.hash(&mut writes);
                    code.update(name);
                    code.update([0]);
                    code.update(program.to_le_bytes());
                    fixed.update(program.to_le_bytes());
                    None
                }
                None => None,
            };
            if let Some(Asset::Model(model)) = readers.asset {
                world.update(name);
                world.update(model.world.to_le_bytes());
            }
            if readers.compiler.is_none() && live.is_none() {
                continue;
            }

            // Both readers see the same saved bytes, even during another edit.
            let bytes = fs::read(path)?;
            let hash = Sha256::digest(&bytes);
            if let Some(stamp) = readers.compiler {
                stamp.hash(&mut writes);
                code.update(name);
                code.update([0]);
                code.update(hash);
                if *path == catalog || !path.starts_with(&source) {
                    fixed.update(name);
                    fixed.update(hash);
                }
                if let (Some((manifest, source)), Some(package)) = (&self.rules, &mut package)
                    && (path == manifest || path.starts_with(source))
                {
                    package.update(name);
                    package.update([0]);
                    package.update(hash);
                    let mut revision = DefaultHasher::new();
                    stamp.hash(&mut revision);
                    package.update(revision.finish().to_le_bytes());
                }
            }
            if let Some(digest) = live {
                digest.update(name);
                digest.update([0]);
                digest.update(hash);
                if let Some(records) = &mut records
                    && path.starts_with(&root)
                    && path.extension().is_some_and(|ext| ext == "ron")
                    // The game's loader owns validation, including malformed
                    // UTF-8. Only text records can reach an accepted catalog.
                    && let Ok(record) = String::from_utf8(bytes)
                {
                    let name = path
                        .strip_prefix(&self.base)?
                        .to_str()
                        .ok_or("non-UTF-8 content path")?;
                    records.insert(name.to_owned(), record);
                }
            }
        }
        let code = code.finalize();
        Ok(Edition {
            records,
            code: code.into(),
            fixed: fixed.finalize().into(),
            inputs: package::Inputs {
                game: format!("{code:x}-{:016x}", writes.finish()),
                rules: package.map(|hash| hash.finalize().into()),
            },
            content: content.finalize().into(),
            world: world.finalize().into(),
            shaders: shaders.finalize().into(),
            effects: effects.finalize().into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use thrum_cook::demo::{ModelWriter, Part};

    #[test]
    fn compiler_and_live_assets_can_read_the_same_edit() {
        let home = thrum_test_support::Scratch::new("source-and-content");
        let compiler = home.join("rustc");
        fs::write(&compiler, "").unwrap();
        crate::direct::tests::with_game(home.path(), &compiler, home.path(), |cargo| {
            let game = cargo.directory;
            let dependency = home.join("tides/src");
            fs::create_dir_all(game.join("assets/content")).unwrap();
            fs::write(
                game.join("src/lib.rs"),
                r#"
                   const BOX:&[u8]=include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/box.glb"));
                   const SUN:&str=include_str!("sun.wgsl");
                   const SKY:&str=include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/sky.wgsl"));
                   const HUE:&str=include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/content/hue.ron"));
                   const FOG:&str=include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/fog.effect.ron"));
                "#,
            ).unwrap();
            fs::write(
                dependency.join("lib.rs"),
                r#"const WATER:&str=include_str!("water.wgsl");"#,
            )
            .unwrap();
            // Code, content, shaders, effects. Some inputs take two paths.
            let shader = [false, false, true, false];
            let code = [true, false, false, false];
            let cases = [
                (game.join("src/sun.wgsl"), code),
                (game.join("assets/box.glb"), code),
                (game.join("assets/plain.glb"), [false; 4]),
                (dependency.join("water.wgsl"), code),
                (game.join("assets/sky.wgsl"), [true, false, true, false]),
                (
                    game.join("assets/content/hue.ron"),
                    [true, true, false, false],
                ),
                (
                    game.join("assets/fog.effect.ron"),
                    [true, false, false, true],
                ),
                (game.join("assets/free.wgsl"), shader),
                (
                    game.join("assets/content/free.ron"),
                    [false, true, false, false],
                ),
                (
                    game.join("assets/free.effect.ron"),
                    [false, false, false, true],
                ),
            ];
            let save = |path: &Path, version: u8| {
                if catalog::is_model(path) {
                    let mut model = ModelWriter::default();
                    let paint = model.texture(4, 4, |_, _| [version, 0, 0, 255]).unwrap();
                    let material =
                        json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":paint}}});
                    let paint = model.material(&material.to_string()).unwrap();
                    model.part(Part::cuboid([0.0; 3], [1.0; 3]), Some(paint));
                    model.write_glb(path).unwrap();
                } else {
                    fs::write(path, version.to_string()).unwrap();
                }
            };
            for (file, _) in &cases {
                save(file, 1);
            }
            let mut observed = Changes::new(cargo).unwrap();
            let mut wrong = Vec::new();
            for (file, expected) in cases {
                let first = observed.read(false).unwrap();
                assert_eq!(observed.external.contains(&file), expected[0], "{file:?}");
                save(&file, 2);
                let next = observed.read(false).unwrap();
                let plan = next.since(&first);
                let actual = [plan.code, plan.content, plan.shaders, plan.effects];
                if actual != expected {
                    wrong.push((file.file_name().unwrap().to_owned(), actual, expected));
                }
                assert_eq!(next.inputs.game != first.inputs.game, plan.code);
            }
            assert!(wrong.is_empty(), "wrong reloads: {wrong:?}");
        });
    }

    #[test]
    fn restarting_a_game_follows_edited_includes_without_a_manifest_change() {
        // Edits::prepare retargets the native, web, and iOS watchers without
        // asking for a live promotion. Drive its stability window explicitly.
        let saved = |watch: &mut Changes| {
            assert!(!watch.ready().unwrap());
            if let Some((_, since)) = &mut watch.pending {
                *since = Instant::now().checked_sub(QUIET).unwrap();
            }
            watch.ready().unwrap()
        };
        let home = thrum_test_support::Scratch::new("edited-includes");
        let compiler = home.join("rustc");
        fs::write(&compiler, "").unwrap();
        crate::direct::tests::with_game(home.path(), &compiler, home.path(), |cargo| {
            let folder = home.join("tides/src");
            let previous = folder.join("old.txt");
            let current = folder.join("new.txt");
            let lib = folder.join("lib.rs");
            fs::write(&previous, "old").unwrap();
            fs::write(&current, "new").unwrap();
            fs::write(&lib, r#"pub const LABEL:&str=include_str!("old.txt");"#).unwrap();
            let mut watch = Changes::new(cargo).unwrap();
            assert!(!saved(&mut watch));
            fs::write(&lib, r#"pub const LABEL:&str=include_str!("new.txt");"#).unwrap();
            assert!(saved(&mut watch));
            watch.retarget(cargo).unwrap();
            assert!(!saved(&mut watch), "no second restart for one save");
            fs::write(&current, "changed").unwrap();
            let new_trigger = saved(&mut watch);
            fs::write(&previous, "retired").unwrap();
            let old_trigger = saved(&mut watch);
            assert_eq!((new_trigger, old_trigger), (true, false), "restart inputs");

            fs::write(&lib, r#"pub const LABEL:&str=include_str!("old.txt");"#).unwrap();
            assert!(saved(&mut watch));
            fs::write(
                &lib,
                r#"pub const LABEL:&str=include_str!("old.txt"); // next save"#,
            )
            .unwrap();
            watch.retarget(cargo).unwrap();
            assert!(
                saved(&mut watch),
                "the save during preparation belongs to the next build"
            );
        });
    }

    #[test]
    fn only_a_models_box_and_clips_ask_for_a_build() -> Result<()> {
        let root = thrum_test_support::Scratch::new("model-changes");
        let path = root.join("crate.glb");
        let save = |colour: u8, tall: f32| -> Result<()> {
            let mut model = ModelWriter::default();
            let paint = model.texture(4, 4, |_, _| [colour, 0, 0, 255])?;
            let paint = model.material(&format!(
                r#"{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":{paint}}}}}}}"#
            ))?;
            model.part(Part::cuboid([0.0; 3], [1.0, tall, 1.0]), Some(paint));
            Ok(model.write_glb(&path)?)
        };
        let mut models = Models::default();
        save(10, 1.0)?;
        let first = models.stamp(root.path(), &path)?;
        assert!(first.is_some());
        let level = root.join("yard.level.glb");
        let place = |at: f32, name: &str| -> Result<Model> {
            let nodes = json!([
                {"name": "House", "mesh": 0, "translation": [at, 0, 0]},
                {"name": name},
            ]);
            let meshes = [("House", vec![Part::cuboid([0.0; 3], [1.0; 3])])];
            let bytes = thrum_cook::demo::level_glb(&meshes, &nodes, &json!({}));
            fs::write(&level, bytes)?;
            let stamp = Models::default().stamp(root.path(), &level)?;
            Ok(stamp.ok_or("an unreadable level")?)
        };
        let Model { program, world } = place(1.0, "Start")?;
        for (at, name) in [(2.0, "Start"), (1.0, "Goal")] {
            let Model {
                program: next,
                world: read,
            } = place(at, name)?;
            assert!(
                next == program,
                "a moved house and a new mark are no program"
            );
            assert!(read != world, "and the rules read them");
        }
        save(200, 1.0)?;
        assert!(models.stamp(root.path(), &path)? == first, "a new image");
        fs::write(&path, b"glTF")?;
        assert!(models.stamp(root.path(), &path)? == first, "half a save");
        save(200, 2.0)?;
        assert!(models.stamp(root.path(), &path)? != first, "a taller box");
        Ok(())
    }
}

#[cfg(test)]
mod generated;
