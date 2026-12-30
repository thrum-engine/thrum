//! Resolve a game and prepare its SDK inputs once for the command that will use them.

use crate::{
    ProcessEnvironment, Result,
    args::{Cook, GameCommand, Mode},
    catalog, engine, fs, launch, metadata,
    process::prepared_path,
    rules, stages, targets,
};
use crate::{engine::parts, source};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
};

pub(super) fn dispatch(
    directory: &Path,
    command: &GameCommand,
    legacy: Option<&Path>,
    environment: &ProcessEnvironment,
    stdout: &mut dyn Write,
) -> Result<()> {
    prepared_game(directory, command, legacy, environment, |cargo, output| {
        if command.mode == Mode::Check {
            let rules::Checked {
                digest,
                mut notes,
                rules,
                ..
            } = rules::check_saved_identities(cargo, output, None)?;
            notes.extend(cargo.assets.stand_ins());
            if command.json {
                let response = json!({
                    "digest": digest,
                    "notes": notes,
                    "success": true,
                    "sheet_slots": cargo.assets.sheet_slots_json(),
                    "rules":rules,
                });
                writeln!(stdout, "{response}")?;
            } else {
                rules::tell(&notes);
                writeln!(
                    stdout,
                    "Checked rules {digest}\n{}",
                    cargo.assets.sheet_slots_summary()
                )?;
            }
            Ok(())
        } else if environment.prebuild() && cargo.launch_jobs.is_some() {
            launch::prebuild(cargo, command, output)
        } else if environment.only_compile {
            launch::compile(cargo, command, output)
        } else {
            launch::run(
                cargo,
                command,
                output,
                &environment.browser,
                &environment.ios,
            )?;
            if let Some(file) = &command.shot
                && command.json
            {
                let shot = if file.is_dir() {
                    let record = fs::read(file.join("frames.json"))?;
                    let record: Value = serde_json::from_slice(&record)?;
                    json!({
                        "success": true, "folder": file, "rate": record["rate"],
                        "pictures": record["pictures"].as_array().map(Vec::len),
                        "width": record["extent"][0], "height": record["extent"][1],
                    })
                } else {
                    let (width, height) = image::image_dimensions(file)?;
                    json!({
                        "success": true, "file": file, "width": width, "height": height,
                    })
                };
                writeln!(stdout, "{shot}")?;
            }
            Ok(())
        }
    })
}

pub(super) fn prepared_game<T>(
    directory: &Path,
    command: &GameCommand,
    legacy: Option<&Path>,
    environment: &ProcessEnvironment,
    ready: impl FnOnce(&rules::Cargo<'_>, &Path) -> Result<T>,
) -> Result<T> {
    let metadata = stages::time("resolve_ms", || metadata::matched(directory, legacy))?;
    let game = metadata::package(&metadata, directory)?;
    let compiler = rules::compiler(environment.rustc.clone(), directory)?;
    let path = prepared_path(&compiler, environment.path.as_ref());
    let web = command.mode == Mode::Web;
    if web {
        targets::have(&compiler, engine::PAGE)?;
    }
    if command.mode == Mode::Ios {
        launch::ios::prerequisites(&compiler, &[targets::SIMULATOR])?;
    }
    let output = Path::new(rules::text(&metadata, "target_directory")?)
        .join("sdk")
        .join(rules::text(game, "name")?);
    // Two versions of one game have files of their own, so each has a cooked store and saves too.
    // Everything else that runs in this folder shares one store, and a save is cooked once.
    let output = command
        .apart
        .map_or(output.clone(), |folder| output.join(folder));
    let assets = stages::time("cook_ms", || {
        if command.cook == Cook::Names {
            return catalog::Assets::name_again(directory, output.clone(), command.json);
        }
        catalog::Assets::prepare(
            directory,
            output.clone(),
            command.mode == Mode::Check && command.cook == Cook::Refuse,
            command.json,
            legacy.and(environment.fixture.clone()),
        )
    })?;
    environment.tell_of_the_move(&assets);
    // A session starts replays and checks beside its game, in the same process.
    let output = if command.trace_size.is_some() {
        output.join("mcp-trace")
    } else if command.mcp && command.mode == Mode::Check && command.cook != Cook::All {
        output.join("mcp-check")
    } else {
        output
    };
    let mut cargo = rules::Cargo {
        directory,
        game,
        metadata: &metadata,
        assets: &assets,
        legacy,
        structured_findings: command.json,
        agent: command.mcp,
        launch_jobs: None,
        web,
        compiler,
        path,
        engine: environment.engine.clone(),
    };
    if environment.parallel(command) {
        cargo.launch_jobs = launch::startup_jobs(&cargo, command);
    }
    ready(&cargo, &output)
}

/// Fetch the engine of a game that was just made, draw the game with it and return the picture. The
/// engine for the game's players follows by itself, while somebody plays. None is an engine that does
/// not arrive compiled, which takes minutes to compile and so waits for a command that needs it.
pub(crate) fn first_picture(
    folder: &Path,
    environment: &ProcessEnvironment,
) -> Result<Option<PathBuf>> {
    let release = source::released().filter(|_| !environment.engine.compiles_here());
    let sets = release.and_then(parts::of_this_computer);
    let Some((release, [making, _])) = release.zip(sets) else {
        return Ok(None);
    };
    let folder = &fs::canonicalize(folder)?;
    // Without rustup there may be no use for the engine, which the build then says.
    if parts::rustup() {
        thread::scope(|scope| {
            // It installs the compiler meanwhile, if that is missing.
            scope.spawn(|| {
                rules::compiler(environment.rustc.clone(), folder)
                    .map(drop)
                    .ok()
            });
            parts::fetch(release, &making)
        })?;
    }
    let picture = folder.join("target/first.png");
    fs::create_dir_all(folder.join("target"))?;
    let shot = GameCommand {
        mode: Mode::Shot,
        game_args: vec!["--thrum-shot".to_owned(), picture.display().to_string()],
        shot: Some(picture.clone()),
        ..GameCommand::default()
    };
    dispatch(folder, &shot, None, environment, &mut io::sink())?;
    // Whatever needs the rest fetches it, if this cannot.
    engine::behind(&environment.engine.started_as()?, &["get"], folder)?;
    Ok(Some(picture))
}
