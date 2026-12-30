//! One release configuration for the build, licence list and packaged resources.

use super::store;
use crate::{
    ProcessEnvironment, Result,
    args::ExportTarget,
    catalog, editor,
    engine::{Cargo, Stage},
    fs::{self, Run as _},
    metadata::{has_kind, text},
    one_graph::Graph,
    own::Turn,
    rules::probe::messages,
    source,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What every target's build shares.
pub(super) struct Plan<'a> {
    pub(super) cargo: &'a Cargo<'a>,
    /// The copy of the game that its page is compiled from, where the game needs one.
    copy: Option<Cargo<'a>>,
    pub(super) digest: &'a str,
    /// One choice governs the build, licence list and sound module.
    stage: Stage,
    /// Compiler options that rewrite this machine's paths in what the build embeds.
    pub(super) remaps: Vec<String>,
    /// The catalog the engine finds beside its cooked store.
    pub(super) catalog: PathBuf,
}

impl<'a> Plan<'a> {
    pub(super) fn new(
        cargo: &'a Cargo<'a>,
        graph: Option<&'a Graph>,
        digest: &'a str,
        stage: Stage,
        environment: &ProcessEnvironment,
        output: &Path,
    ) -> Result<Self> {
        Ok(Self {
            cargo,
            copy: graph.map(|graph| graph.cargo(cargo)).transpose()?,
            digest,
            stage,
            remaps: remaps(cargo, environment)?,
            catalog: output.join("catalog.json"),
        })
    }

    /// Which compiled engine the export's builds use.
    pub(super) fn stage(&self) -> Stage {
        self.stage
    }

    /// What Cargo compiles: the game, or its copy with the engine's source.
    pub(super) fn builds(&self) -> &Cargo<'a> {
        self.copy.as_ref().unwrap_or(self.cargo)
    }

    /// The game's binary target: its only one, or its `default-run`.
    pub(super) fn binary(&self) -> Result<&str> {
        let targets: Vec<_> = self.cargo.game["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|target| has_kind(target, "bin"))
            .collect();
        let target = match targets.as_slice() {
            [one] => *one,
            _ => targets
                .into_iter()
                .find(|target| target["name"] == self.cargo.game["default_run"])
                .ok_or("the game must declare one binary or set default-run")?,
        };
        text(target, "name")
    }

    /// A release build of the game for `target`, with its catalog, its content and its rules'
    /// recorded pass compiled in. `--no-default-features` for the windowless host.
    pub(super) fn cargo_build(
        &self,
        target: ExportTarget,
        triple: Option<&str>,
    ) -> Result<std::process::Command> {
        let cargo = self.builds();
        let mut build = cargo.command("build");
        cargo.assets.apply_export(&mut build);
        let mut flags = self.remaps.clone();
        if target == ExportTarget::Web {
            flags.extend(["-C".into(), crate::launch::build::WEB_STACK.into()]);
            flags.push(crate::engine::PAGE_FLAG.into());
            let workspace = text(cargo.metadata, "workspace_root")?;
            cargo.engine.as_one(&mut build, Path::new(workspace));
        }
        build
            .args(["--locked", "--release", "--message-format=json"])
            .env("THRUM_CHECKED_RULES_DIGEST", self.digest)
            .env("CARGO_PROFILE_RELEASE_STRIP", strip(target))
            .env("CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP", "none")
            .env_remove("THRUM_DEV_WEB_LIBRARY");
        // This repository's examples compile the engine with themselves.
        // A container's own Cargo asks for the engine there.
        let here = target != ExportTarget::Server || cfg!(target_os = "linux");
        if cargo.engine_source()?.is_none() {
            build.args(build_features(target));
            if self.stage == Stage::ShippingFlat {
                flags.extend(["--cfg".into(), "thrum_flat".into()]);
            }
        } else if here {
            cargo.use_engine(&mut build, triple, self.stage())?;
        }
        build.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        if let Some(triple) = triple {
            build.args(["--target", triple]);
        }
        Ok(build)
    }

    /// The game's content files, compiled into its build as `thrum run` compiles them.
    pub(super) fn content(&self) -> Result<String> {
        content(self.cargo.directory)
    }

    /// The cooked store and its catalog, copied into `folder/sdk/<package>` where the engine
    /// looks beside its executable. Nothing when the game has nothing cooked.
    pub(super) fn native_store(&self, folder: &Path) -> Result<u64> {
        let Some(store) = self.cargo.assets.cooked_store() else {
            return Ok(0);
        };
        let destination = folder.join("sdk").join(text(self.cargo.game, "name")?);
        let copied = store::copy(store, &destination.join("store"), store::Layout::Native)?;
        fs::create_dir_all(&destination)?;
        Ok(copied + fs::copy(&self.catalog, destination.join("catalog.json"))?)
    }

    /// Wait for the folder this export's build writes into, until what it made has been copied.
    pub(super) fn turn(&self, target: ExportTarget) -> Result<Turn> {
        let folder = Path::new(text(self.builds().metadata, "target_directory")?);
        Turn::wait(&folder.join(if target == ExportTarget::Web {
            triple(target)
        } else {
            "release"
        }))
    }

    /// The path of the one binary or library Cargo reported for the game's package.
    pub(super) fn built(
        &self,
        build: &mut std::process::Command,
        kind: &str,
        extension: Option<&str>,
    ) -> Result<PathBuf> {
        let artifacts = messages(build)?;
        let cargo = self.builds();
        let sdk = source::resolved_thrum(cargo.metadata, cargo.game)?;
        if !artifacts.iter().any(|artifact| {
            artifact["reason"] == "compiler-artifact" && artifact["package_id"] == sdk["id"]
        }) {
            return Err("Cargo did not build the game with the checked SDK; export again".into());
        }
        artifacts
            .iter()
            .filter(|artifact| {
                artifact["reason"] == "compiler-artifact"
                    && artifact["package_id"] == cargo.game["id"]
                    && has_kind(&artifact["target"], kind)
            })
            .find_map(|artifact| match extension {
                None => artifact["executable"].as_str().map(PathBuf::from),
                Some(extension) => artifact["filenames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(PathBuf::from)
                    .find(|path| path.extension().is_some_and(|ext| ext == extension)),
            })
            .ok_or_else(|| "Cargo did not report the game's export build".into())
    }
}

fn build_features(target: ExportTarget) -> &'static [&'static str] {
    if target == ExportTarget::Server {
        &["--no-default-features"]
    } else {
        &[]
    }
}

/// The Rust target each export is built for.
pub(super) fn triple(target: ExportTarget) -> &'static str {
    let arm = std::env::consts::ARCH == "aarch64";
    match target {
        ExportTarget::Mac if arm => "aarch64-apple-darwin",
        ExportTarget::Mac => "x86_64-apple-darwin",
        ExportTarget::Web => "wasm32-unknown-unknown",
        ExportTarget::Ios => "aarch64-apple-ios",
        ExportTarget::Server if arm => "aarch64-unknown-linux-gnu",
        ExportTarget::Server => "x86_64-unknown-linux-gnu",
    }
}

/// The SDK's features as the export resolves them for its target, refused when they would carry
/// the dev link: the `dev` feature, or the transport's network conditioner that only it uses. None
/// for a compiled engine, whose features are the tool's to choose: one to be shipped never has the link.
pub(super) fn closure(cargo: &Cargo<'_>, target: ExportTarget) -> Result<Option<Vec<String>>> {
    if cargo.engine_source()?.is_some() {
        return Ok(None);
    }
    let resolved = resolved_features(cargo, target, &[])?;
    let sdk = resolved
        .iter()
        .find(|(package, _)| source::is_sdk(&Value::from(package.as_str())))
        .map(|(_, features)| features.clone())
        .ok_or("Cargo did not resolve the SDK for the export")?;
    let conditioner = resolved.iter().any(|(package, features)| {
        package == "thrum-transport" && features.iter().any(|f| f == "conditioner")
    });
    if sdk.iter().any(|feature| feature == "dev") || conditioner {
        return Err(format!(
            "thrum export refused: the game turns on the SDK's `dev` feature itself, so an export for {} would carry the dev link. Remove `dev` from the SDK's features in the game's Cargo.toml: `thrum run` turns it on for development and an export leaves it off.",
            target.name()
        )
        .into());
    }
    Ok(Some(sdk))
}

/// Each package's resolved features in the game's normal dependency tree, built for `target` with
/// the export's own feature arguments and `extra` ones.
pub(crate) fn resolved_features(
    cargo: &Cargo<'_>,
    target: ExportTarget,
    extra: &[String],
) -> Result<Vec<(String, Vec<String>)>> {
    let mut tree = cargo.command("tree");
    tree.args([
        "--locked",
        "-p",
        text(cargo.game, "id")?,
        "--edges",
        "normal",
        "--target",
        triple(target),
        "--prefix",
        "none",
        "--format",
        "{p}|{f}",
        "--color",
        "never",
    ])
    .args(build_features(target))
    .args(extra);
    let output = tree.run_and_read()?;
    if !output.status.success() {
        return Err(format!(
            "Cargo could not resolve the game's dependencies for {}: {}",
            target.name(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let mut packages: Vec<(String, Vec<String>)> = String::from_utf8(output.stdout)?
        .lines()
        .filter_map(|line| {
            let (package, features) = line.split_once('|')?;
            let name = package.split_whitespace().next()?.to_owned();
            let features = features
                .split(',')
                .filter(|feature| !feature.is_empty())
                .map(str::to_owned)
                .collect();
            Some((name, features))
        })
        .collect();
    packages.sort();
    packages.dedup();
    Ok(packages)
}

/// Rewrite this machine's folders in paths the compiler embeds, such as panic locations: the
/// game's folder, its build folder, the engine's checkout, Cargo's sources and Rust's own, and the home
/// folder beneath them all. Rustc applies the last that matches, so the most specific comes last.
fn remaps(cargo: &Cargo<'_>, environment: &ProcessEnvironment) -> Result<Vec<String>> {
    let mut folders: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(home) = std::env::home_dir() {
        folders.push((home, "home"));
    }
    if let Some(cargo_home) = &environment.cargo_home {
        folders.push((cargo_home.clone(), "cargo"));
    }
    // With its source there, the compiler names that source by where it is.
    folders.push((editor::sysroot(&cargo.compiler)?, "rust"));
    let sdk = source::resolved_thrum(cargo.metadata, cargo.game)?;
    if let Some(checkout) = Path::new(text(sdk, "manifest_path")?).ancestors().nth(3) {
        folders.push((checkout.to_owned(), "thrum"));
    }
    folders.push((cargo.directory.to_owned(), "game"));
    folders.push((text(cargo.metadata, "target_directory")?.into(), "target"));
    folders.sort_by_key(|(folder, _)| folder.as_os_str().len());
    let mut remaps: Vec<String> = Vec::new();
    for (folder, name) in &folders {
        let mut spellings = vec![folder.clone()];
        if let Ok(real) = fs::canonicalize(folder)
            && real != *folder
        {
            spellings.insert(0, real);
        }
        for spelling in spellings {
            remaps.push(format!(
                "--remap-path-prefix={}={name}",
                spelling.to_str().ok_or("a non-UTF-8 folder")?
            ));
        }
    }
    Ok(remaps)
}

fn content(directory: &Path) -> Result<String> {
    let content: std::collections::BTreeMap<_, _> =
        catalog::files(&directory.join("assets/content"))?
            .into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "ron"))
            .map(|path| -> Result<_> {
                let relative = path
                    .strip_prefix(directory)?
                    .to_str()
                    .ok_or("non-UTF-8 content path")?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                Ok((relative, fs::read_to_string(path)?))
            })
            .collect::<Result<_>>()?;
    Ok(serde_json::to_string(&content)?)
}

/// What a release build takes out of its programs. Rust 1.99 and 1.100 for the Mac ship a strip tool that
/// cannot start and says so at length, so there `xcrun strip` does all of it, in `mac`.
fn strip(target: ExportTarget) -> &'static str {
    if target == ExportTarget::Mac {
        "none"
    } else {
        "debuginfo"
    }
}

pub(super) fn bundle_identifier(package: &str) -> String {
    let sanitized: String = package
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("org.thrum.sdk.{sanitized}")
}
