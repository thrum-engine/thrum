//! What brings the engine to a game: `thrum get`, and `thrum new` with an engine that arrives compiled.

use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
};

use serde_json::json;

use crate::{
    ProcessEnvironment, Result,
    args::{GameCommand, Mode, take_format},
    command_table::{CliContext, CliEntry, FORMAT, Flag},
    editor,
    engine::{self, PAGE, Stage, parts, release::Release},
    fs::{self, Run as _},
    launch::ios::SIMULATOR,
    metadata,
    rules::{self, Cargo},
    source, targets, versions,
};

/// The iPhone itself, for which only what players get is ever compiled.
pub(crate) const IPHONE: &str = "aarch64-apple-ios";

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
    crate::dispatch(folder, &shot, None, environment, &mut io::sink())?;
    // Whatever needs the rest fetches it, if this cannot.
    engine::behind(&environment.engine.started_as()?, &["get"], folder)?;
    Ok(Some(picture))
}

/// While somebody plays on a page or a phone, fetch what an export for it needs.
pub(crate) fn the_rest(cargo: &Cargo<'_>, of: Wanted) -> Result<()> {
    let Some(release) = source::released().filter(|_| !cargo.engine.compiles_here()) else {
        return Ok(());
    };
    let missing = |name: &str| {
        release.part(name).is_some() && !release.folder.join("parts").join(name).is_dir()
    };
    let mut sets = of.sets(None).into_iter();
    if sets.any(|(target, stage)| missing(&engine::name(target, stage))) {
        let tool = cargo.engine.started_as()?;
        engine::behind(&tool, &["get", of.word()], cargo.directory)?;
    }
    Ok(())
}

/// What a person can ask for beside the engine for this computer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    Web,
    Ios,
    /// Other people's crates, to compile the engine without a network.
    Source,
}

impl Wanted {
    const ALL: [Self; 3] = [Self::Web, Self::Ios, Self::Source];

    fn word(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Ios => "ios",
            Self::Source => "source",
        }
    }

    /// The compiled engines, the one for making a game first. A page for players leaves out what draws
    /// 3D scenes when its game is known to have none.
    fn sets(self, flat: Option<bool>) -> Vec<(&'static str, Stage)> {
        match self {
            Self::Web => {
                let mut sets = vec![(PAGE, Stage::Making)];
                if flat != Some(true) {
                    sets.push((PAGE, Stage::Shipping));
                }
                if flat != Some(false) {
                    sets.push((PAGE, Stage::ShippingFlat));
                }
                sets
            }
            Self::Ios => vec![
                (SIMULATOR, Stage::Making),
                (SIMULATOR, Stage::Shipping),
                (IPHONE, Stage::Shipping),
            ],
            Self::Source => Vec::new(),
        }
    }

    fn targets(self) -> &'static [&'static str] {
        match self {
            Self::Web => &[PAGE],
            Self::Ios => &[SIMULATOR, IPHONE],
            Self::Source => &[],
        }
    }
}

/// What `thrum get` was asked to do.
#[derive(Default)]
struct Asked {
    wanted: Vec<Wanted>,
    remove: Option<String>,
}

fn read(words: Vec<String>) -> std::result::Result<Asked, String> {
    let mut asked = Asked::default();
    let mut words = take_format(words)?.into_iter();
    while let Some(word) = words.next() {
        if word == "--remove" {
            let version = words.next().filter(|word| !word.starts_with('-'));
            asked.remove = Some(version.ok_or("--remove needs a version, as in --remove 0.2.0")?);
            continue;
        }
        let wanted = Wanted::ALL.into_iter().find(|wanted| wanted.word() == word);
        let wanted = wanted.ok_or_else(|| {
            format!("unexpected argument {word}. `thrum get` takes web, ios and source")
        })?;
        if !asked.wanted.contains(&wanted) {
            asked.wanted.push(wanted);
        }
    }
    if asked.remove.is_some() && !asked.wanted.is_empty() {
        return Err("--remove goes by itself".to_owned());
    }
    Ok(asked)
}

pub(crate) fn command() -> (&'static str, CliEntry) {
    const FLAGS: &[Flag] = &[
        Flag::taking(
            "--remove",
            "<version>",
            "Delete what this computer has of one version",
        ),
        FORMAT,
    ];
    let entry = CliEntry::new(
        "Bring the engine this game names, describe the game for an editor and list the versions here. Other commands bring what they need by themselves.",
        FLAGS,
        &[
            "thrum get [web] [ios] [source] [--message-format text|json]",
            "thrum get --remove <version> [--message-format text|json]",
        ],
        |context, words| {
            let done = read(words.to_vec())
                .map_err(Into::into)
                .and_then(|asked| get(context, asked));
            match done {
                Ok(code) => code,
                Err(error) => context.refuse(error.as_ref()),
            }
        },
    );
    (
        "get",
        entry.with_validator(|words| read(words.to_vec()).map(drop)),
    )
}

fn get(context: &mut CliContext<'_>, asked: Asked) -> Result<ExitCode> {
    let home = context.environment.engine.home()?;
    if let Some(version) = asked.remove {
        let folder = versions::remove(&home, &version)?;
        let text = format!(
            "Deleted {}. A game that names {version} brings it again.",
            folder.display()
        );
        return Ok(context.answer(&json!({"removed": version, "folder": folder}), &text));
    }
    let mut folders = Vec::new();
    if metadata::game_folder(context.directory).is_ok() {
        for_a_game(context, &asked.wanted, &mut folders)?;
    } else if let Some(release) = source::released()
        && let Some(sets) = parts::of_this_computer(release)
    {
        for name in sets {
            folders.push(part(release, &name)?);
        }
        for wanted in &asked.wanted {
            for (target, stage) in wanted.sets(None) {
                folders.push(part(release, &engine::name(target, stage))?);
            }
        }
        if asked.wanted.contains(&Wanted::Source) {
            crates_of_the_source(release, None)?;
        }
    } else {
        metadata::game_folder(context.directory)?;
    }
    let version = source::VERSION;
    let mut text = format!("The engine {version} is here, for this Mac");
    for wanted in &asked.wanted {
        text += match wanted {
            Wanted::Web => ", for pages",
            Wanted::Ios => ", for the iPhone",
            Wanted::Source => ", and as source that compiles without a network",
        };
    }
    text.push('.');
    let here = versions::here(&home);
    if !here.is_empty() {
        text = format!("{text}\n\n{}", versions::listed(&here));
    }
    let listed: Vec<_> = here
        .iter()
        .map(|version| {
            let parts: serde_json::Map<_, _> = version
                .parts
                .iter()
                .map(|(word, here)| (word.to_lowercase(), json!(here)))
                .collect();
            json!({"version": version.name, "bytes": version.bytes, "whole": parts})
        })
        .collect();
    let answer = json!({"version": version, "engines": folders, "versions": listed});
    Ok(context.answer(&answer, &text))
}

fn part(release: &Release, name: &str) -> Result<PathBuf> {
    if release.part(name).is_none() {
        let version = release.version();
        return Err(format!("{version} does not come compiled as {name}").into());
    }
    parts::fetch(release, name)?;
    Ok(release.folder.join("parts").join(name))
}

/// Bring what a game names: its engine for this computer, and what was asked for beside.
fn for_a_game(
    context: &CliContext<'_>,
    wanted: &[Wanted],
    folders: &mut Vec<PathBuf>,
) -> Result<()> {
    editor::with_game(context.directory, context.environment, |cargo| {
        let mut have = |target, stage| -> Result<()> {
            let set = cargo.engine_set(target, stage)?;
            folders.extend(set.map(|set| set.folder));
            Ok(())
        };
        have(None, Stage::Making)?;
        // What the game's other crates need an editor to know comes from compiling them. Whether
        // the game itself compiles is not asked here.
        editor::check(cargo, &mut io::sink())?;
        // A release brings none that ends on a panic, and this then says so and stops.
        have(None, Stage::Shipping)?;
        for wanted in wanted {
            for target in wanted.targets() {
                targets::have(&cargo.compiler, target)?;
            }
            for (target, stage) in wanted.sets(None) {
                have(Some(target), stage)?;
            }
        }
        if wanted.contains(&Wanted::Source)
            && let Some(release) = source::released()
        {
            crates_of_the_source(release, Some(cargo))?;
        }
        Ok(())
    })
}

/// Have Cargo fetch the crates that the engine's own source uses.
fn crates_of_the_source(release: &Release, cargo: Option<&Cargo<'_>>) -> Result<()> {
    let source = release.source(Path::new(&source::from_cargo(release, "package")))?;
    let mut fetch = cargo.map_or_else(
        || {
            let mut fetch = Command::new("cargo");
            fetch.arg("fetch");
            fetch
        },
        |cargo| cargo.command("fetch"),
    );
    let ended = fetch.arg("--locked").current_dir(source).run()?;
    if ended.success() {
        Ok(())
    } else {
        Err("Cargo could not fetch the crates of the engine's source".into())
    }
}
