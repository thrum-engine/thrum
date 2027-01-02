//! Build the executable and collect the inputs Cargo reports for it. Restarting a
//! game and replacing its live code use the same compilation and verification.

use super::{changes, dev_entry, loops};
use crate::{
    Result,
    args::{GameCommand, Mode},
    catalog,
    direct::reported::Reported,
    engine::{PAGE, Stage},
    fs, metadata,
    one_graph::Graph,
    own::{self, Session, Turn},
    rules::{Cargo, has_kind, package, probe::messages, text},
    source,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Whether the engine compiles with the game, as with the repository's own examples.
pub(super) fn is_whole(cargo: &Cargo<'_>) -> bool {
    cargo.engine_source().is_ok_and(|engine| engine.is_none())
}

pub(super) fn development(cargo: &Cargo<'_>, command: &GameCommand) -> bool {
    // One of the repository's own examples on a device is a plain build, which nothing here talks to.
    let example_on_ios = cargo.legacy.is_some() && command.mode == Mode::Ios;
    !example_on_ios
        && command.mode != Mode::Shot
        && !command
            .game_args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--thrum-fixed" | "--thrum-realtime"))
}

/// The sound mix's module and its page scripts, which a Chrome page loads.
pub(crate) struct SoundModule {
    pub(crate) slots: usize,
    pub(crate) mix: PathBuf,
    pub(crate) scripts: PathBuf,
}

/// The sound mix that belongs to a page's engine, when the game's catalog has sound.
pub(crate) fn sound_module(
    cargo: &Cargo<'_>,
    stage: Stage,
    assets: &catalog::Assets,
) -> Result<Option<SoundModule>> {
    let slots = assets.sound_slots();
    if slots == 0 {
        return Ok(None);
    }
    let folder = cargo.sound_mix(stage)?;
    Ok(Some(SoundModule {
        slots,
        mix: folder.join("mix.wasm"),
        scripts: folder,
    }))
}

/// A game's program as `thrum shot` runs it, built if it has to be.
pub(crate) fn program(cargo: &Cargo<'_>, output: &Path) -> Result<own::Program> {
    let digest = crate::rules::check(cargo, output)?;
    let session = Session::new(output)?;
    let program = build(cargo, &digest, Mode::Shot, false, &session)?;
    Ok(own::Program::new(program.program, session))
}

pub(super) struct Built {
    pub(super) program: PathBuf,
    pub(super) units: Vec<String>,
    pub(super) reported: Reported,
}

pub(super) fn build(
    cargo: &Cargo<'_>,
    digest: &str,
    mode: Mode,
    dev: bool,
    session: &Session,
) -> Result<Built> {
    game_binary(cargo, digest, mode, dev, false, None, session)
}

/// The stack of a game's page. Preparing a 3D scene nests more than a page's usual megabyte holds
/// in a build that is not optimised for size.
pub(crate) const WEB_STACK: &str = "link-arg=-zstack-size=4194304";

/// In how many parts the compiler makes a saved game's machine code, and keeps those that did not
/// change for the next save. It makes 256 by itself. Most of them hold the engine's generic code, and
/// a save copies every one of them twice: that took 0.4 s of the system's time beside 0.2 s of
/// compiling. With 64 it takes 0.15 s, and the compiling no more (M3 Max, 24 December 2026).
pub(super) const PARTS: &str = "-Ccodegen-units=64";

/// Build the game's program into this session, and name what was compiled for it.
pub(super) fn game_binary(
    cargo: &Cargo<'_>,
    digest: &str,
    mode: Mode,
    dev: bool,
    compact_web: bool,
    edition: Option<&changes::Edition>,
    session: &Session,
) -> Result<Built> {
    let graph = if mode == Mode::Web {
        Graph::of(cargo, Stage::Making)?
    } else {
        None
    };
    let copy = graph.as_ref().map(|graph| graph.cargo(cargo)).transpose()?;
    let cargo = copy.as_ref().unwrap_or(cargo);
    let targets: Vec<_> = cargo.game["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|target| has_kind(target, "bin"))
        .collect();
    let target = match targets.as_slice() {
        [one] => *one,
        _ => targets
            .into_iter()
            .find(|target| target["name"] == cargo.game["default_run"])
            .ok_or("the game must declare one binary or set default-run")?,
    };
    let live_web = dev && mode == Mode::Web;
    let library = if live_web {
        dev_entry::library(cargo, target)
    } else {
        None
    };
    let name = text(library.unwrap_or(target), "name")?;
    let mut build = cargo.command(if mode == Mode::Web { "rustc" } else { "build" });
    cargo.assets.apply(&mut build);
    build.args([
        "--locked",
        "-p",
        text(cargo.game, "name")?,
        "--message-format=json",
    ]);
    build.env_remove("THRUM_DEV_WEB_LIBRARY");
    let folder = if mode == Mode::Web { PAGE } else { "debug" };
    let _turn = Turn::wait(&Path::new(text(cargo.metadata, "target_directory")?).join(folder))?;
    let _package = if live_web {
        let output = if library.is_some() {
            package::Output::WebLibrary
        } else {
            package::Output::WebBinary
        };
        output.configure(cargo, edition.map(|edition| &edition.inputs), &mut build)?
    } else {
        None
    };
    let kind = if library.is_some() {
        // The library and binary can have the same wasm file name. Keep
        // their artifacts separate, including when a custom main is added.
        build
            .args(["--lib", "--crate-type=cdylib"])
            .env("THRUM_DEV_WEB_LIBRARY", "1");
        "cdylib"
    } else {
        build.args(["--bin", name]);
        "bin"
    };
    // A program whose saves reach it reads its content from the game's folder.
    let live = live_web || dev && edition.is_some() && is_whole(cargo);
    if live {
        package::dev_inputs(
            cargo,
            &mut build,
            edition.map(|edition| edition.inputs.game.as_str()),
        );
    } else if !dev {
        build.env("THRUM_CHECKED_RULES_DIGEST", digest);
    } else {
        build.env_remove("THRUM_CHECKED_RULES_DIGEST");
    }
    let page = (mode == Mode::Web).then_some(PAGE);
    if cargo.use_engine(&mut build, page, Stage::Making)?.is_none() {
        if dev {
            build.args(["--features", &source::dev_feature(cargo.game)?]);
        }
        if mode == Mode::Serve {
            build.arg("--no-default-features");
        }
    }
    if copy.is_some() {
        // Nothing else tells the engine's crates, which are compiled here with the game's.
        build.env("CARGO_ENCODED_RUSTFLAGS", crate::engine::PAGE_FLAG);
    }
    if mode == Mode::Web {
        build.args(["--target", PAGE]);
        build.args(["--", "-C", WEB_STACK, crate::engine::PAGE_FLAG]);
        if dev {
            // A page puts its stack back after a rule that failed, and counts the rounds of the game's
            // loops (`launch/loops.rs`).
            build.args(["-C", "link-arg=--export=__stack_pointer"]);
            build.args([
                "-C",
                &format!("link-arg=--export-if-defined={}", loops::LOOK),
            ]);
        }
        if library.is_some() && compact_web {
            // This development bundle drops DWARF during binding. Skip
            // generating it in the edited game and discard dependency
            // DWARF at link time. Stripping symbols would also remove the
            // target_features section wasm-bindgen uses to select its ABI.
            build.args(["-C", "debuginfo=none", "-C", "strip=debuginfo", PARTS]);
        }
    }
    if !live {
        let content: BTreeMap<_, _> = catalog::files(&cargo.directory.join("assets/content"))?
            .into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "ron"))
            .map(|path| -> Result<_> {
                let relative = path
                    .strip_prefix(cargo.directory)?
                    .to_str()
                    .ok_or("non-UTF-8 content path")?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                Ok((relative, fs::read_to_string(path)?))
            })
            .collect::<Result<_>>()?;
        build.env("THRUM_SDK_CONTENT_JSON", serde_json::to_string(&content)?);
    }
    let report = Reported::start();
    let artifacts = messages(&mut build)?;
    let sdk = source::resolved_thrum(cargo.metadata, cargo.game)?;
    if !artifacts.iter().any(|artifact| {
        artifact["reason"] == "compiler-artifact" && artifact["package_id"] == sdk["id"]
    }) {
        // A manifest or lockfile save may have raced Cargo's build.
        // Never start an executable that did not build with the admitted SDK.
        metadata::matched_locked(cargo.directory, cargo.legacy)?;
        return Err(
            "Cargo did not build the game with the checked SDK; save again to rebuild".into(),
        );
    }
    let artifact = artifacts
        .iter()
        .find(|artifact| {
            artifact["reason"] == "compiler-artifact"
                && artifact["package_id"] == cargo.game["id"]
                && artifact["target"]["name"] == name
                && has_kind(&artifact["target"], kind)
        })
        .ok_or("Cargo did not emit the game executable")?;
    let path = if mode == Mode::Web {
        artifact["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|path| Path::new(path).extension().is_some_and(|ext| ext == "wasm"))
    } else {
        artifact["executable"].as_str()
    };
    let made = path.ok_or("Cargo did not report the game executable's path")?;
    let own = session.keep(Path::new(made))?;
    Ok(Built {
        program: own,
        units: crate::rules::warm::units(&artifacts),
        reported: if matches!(mode, Mode::Shot | Mode::Serve) {
            report
        } else {
            report.cargo(cargo, &artifacts)?
        },
    })
}
