//! Build and install the first edition. A second version gets its own slots,
//! tools and publication even where the host process can be shared.

use super::{AgentGame, Live, Unconfirmed};
use crate::{
    Result,
    args::{GameCommand, Mode, Page},
    fs,
    launch::{
        build::game_binary,
        changes,
        child::{chrome, native, native_two_part},
        mac_reload,
        program::Program,
        web,
    },
    own::Session,
    rules::Cargo,
    stages, tools_page,
};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(in crate::launch) fn launch_game(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    output: &Path,
    browser: &tools_page::Browser,
    editor: bool,
    first: Option<&AgentGame>,
) -> Result<AgentGame> {
    let session = Session::new(output)?;
    let slots = slots_of(command, &cargo.game["name"], output, &session);
    let own_slots;
    let command = match &slots {
        Some(slots) if named_slots(command).is_none() => {
            let mut with_slots = command.clone();
            with_slots
                .game_args
                .extend([SLOTS.into(), slots.display().to_string()]);
            own_slots = with_slots;
            &own_slots
        }
        _ => command,
    };
    let is_web = command.mode == Mode::Web;
    // Keep the same edition from compilation through admission. Data
    // saves can remain pending when the first link comes up.
    let mut live = editor
        .then(|| Live::new(cargo, command, output))
        .transpose()?;
    let executable = |edition: Option<&changes::Edition>| {
        if is_web
            && let Some(edition) = edition
            && cargo.launch_jobs.is_some()
        {
            return crate::rules::warm::start_web(cargo, output, &edition.inputs, || {
                game_binary(
                    cargo,
                    "",
                    Mode::Web,
                    true,
                    !command.web_debug_names,
                    Some(edition),
                    &session,
                )
            });
        }
        let crate::rules::Checked {
            digest,
            source,
            notes,
            ..
        } = crate::rules::check_saved_identities(
            cargo,
            output,
            edition.map(|edition| &edition.inputs),
        )?;
        crate::rules::tell(&notes);
        if command.trace_size.is_some()
            && let Some(recording) = &command.replay
        {
            recorded_under(recording, &source)?;
        }
        game_binary(
            cargo,
            &digest,
            command.mode,
            true,
            !command.web_debug_names,
            edition,
            &session,
        )
    };
    let watch = cargo.assets.watch(cargo.directory, cargo.legacy, is_web)?;
    let mut native_parts = None;
    let (tools, web, child, program) = if is_web {
        let executable = executable(live.as_ref().map(|live| &live.accepted))?;
        if let Some(live) = &mut live {
            live.started(live.verify_build(&executable.reported)?);
        }
        let (tools, server) = web::development(
            cargo,
            command,
            &session,
            &executable.program,
            &watch,
            browser,
        )?;
        crate::get::the_rest(cargo, crate::get::Wanted::Web)?;
        let child = (command.mcp && command.page == Page::Launcher)
            .then(|| chrome(&session, &server.address))
            .transpose()?;
        (tools, Some(server), child, None)
    } else {
        let marker = if command.trace_size.is_some() || command.apart.is_some() {
            &session.0
        } else {
            cargo.directory
        };
        let tools = tools_page::Server::start(marker, false, browser)?.of(cargo.directory);
        let link = tools.link.as_ref();
        let entry = session.0.join("entry");
        let paired = command.mode == Mode::Offscreen
            && command.mcp
            && command
                .game_args
                .windows(2)
                .any(|pair| pair[0] == "--thrum-crew-side" && pair[1] == "first");
        let mut command = if let Some(live) = &mut live {
            // Validate the actual library before opening a device, as on
            // an engine restart. This avoids compiling and linking a second
            // copy of the game just to run its startup checks.
            let mut found = None;
            let mut start = || {
                crate::rules::warm::start(
                    cargo,
                    output,
                    || mac_reload::build_parts(cargo, &session, 1, &live.accepted),
                    |parts, pass| {
                        found = live.verify_build(&parts.reported)?;
                        stages::time("check_start_ms", || {
                            mac_reload::preflight(cargo, &session, parts, pass)
                        })
                    },
                )
            };
            let parts = match start() {
                Err(why) if mac_reload::link_again(&*why) => start()?,
                result => result?,
            };
            live.started(found);
            let entry = (entry.as_path(), None);
            let command =
                native_two_part(cargo.directory, cargo.assets, command, &parts, entry, link)?;
            native_parts = Some(parts);
            command
        } else {
            native(
                cargo,
                command,
                &executable(None)?.program,
                Some((&entry, None)),
                link,
            )?
        };
        // A recording begins with its own world, so its game cannot go on in another program.
        let goes_on = live.is_some();
        // The second game has its own rules, files, saves, world and tools bridge.
        // Its GPU work belongs to the first device only for the identical live engine.
        let program = if let Some(first) = first
            && let Some(owner) = &first.program
            && let (Some(a), Some(b)) = (&first.native, &native_parts)
            && a.engine.is_some()
            && a.engine == b.engine
            && let Some(library) = &b.game_dylib
        {
            owner.alongside(&command, library, &tools.bridge)?
        } else {
            if paired && native_parts.as_ref().is_some_and(|p| p.engine.is_some()) {
                command
                    .stdin(std::process::Stdio::piped())
                    .args(["--thrum-beside-pipe", "stdin"]);
            }
            Program::start(command, &session.0.join("kept"), goes_on, &tools.bridge)?
        };
        (tools, None, None, Some(program))
    };
    if !command.mcp && command.mode == Mode::Offscreen {
        writeln!(io::stderr().lock(), "THRUM_TOOLS_URL={}", tools.address)?;
    }
    if !command.mcp {
        tools.bridge.show_said();
    }
    Ok(AgentGame {
        program,
        child,
        web,
        tools,
        watch: std::sync::Arc::new(watch),
        native: native_parts,
        unconfirmed: Unconfirmed::default(),
        session,
        slots,
        live,
    })
}

pub(in crate::launch) const SLOTS: &str = "--thrum-slot-directory";

/// The folder for saves that a game's own arguments name.
fn named_slots(command: &GameCommand) -> Option<&String> {
    let mut arguments = command.game_args.iter();
    arguments.find(|argument| *argument == SLOTS)?;
    arguments.next()
}

/// Where a game keeps its saves, settings and controls. `None` leaves it to the game: a window's own
/// folder, a page's storage, or nothing for a replay.
pub(in crate::launch) fn slots_of(
    command: &GameCommand,
    package: &Value,
    output: &Path,
    session: &Session,
) -> Option<PathBuf> {
    if let Some(named) = named_slots(command) {
        return Some(named.into());
    }
    if command.replay.is_some() {
        return None;
    }
    match command.mode {
        // Where a window's game keeps them (`saves_of` in crates/thrum-game/src/game/play/mac.rs).
        Mode::Offscreen | Mode::Mac if command.saves == crate::args::Saves::Player => {
            let home = std::env::home_dir()?;
            let games = home.join("Library/Application Support/Thrum");
            Some(games.join(package.as_str()?))
        }
        // Agents play at the same time as each other and as the player, so each game of theirs
        // begins with empty slots of its own, removed with it.
        Mode::Offscreen | Mode::Mac if command.mcp => Some(session.0.join("slots")),
        // A run without a window keeps what it saves from one start to the next.
        Mode::Offscreen => Some(output.join("slots")),
        _ => None,
    }
}

/// A replay reproduces a recording's digests only under the rules that made it, so a trace of one
/// made under other rules is refused before the game is built, naming both rule-set identities.
fn recorded_under(recording: &Path, current: &str) -> Result<()> {
    let bytes = fs::read(recording)?;
    let header = bytes
        .strip_prefix(b"THRUM RUN 1\n".as_slice())
        .or_else(|| bytes.strip_prefix(b"THRUM RUN 2\n".as_slice()))
        .map_or(bytes.as_slice(), |stream| {
            stream
                .split(|&byte| byte == b'\n')
                .next()
                .unwrap_or_default()
        });
    let recorded = serde_json::from_slice::<Value>(header)
        .ok()
        .and_then(|run| run["rules"].as_str().map(str::to_owned));
    match recorded {
        Some(recorded) if recorded != current => Err(format!(
            "{} was recorded under the rule set {recorded}, and this game's rule set is {current}. \
             Record the run again under these rules, or replay its inputs under the new rules \
             with play_recording in a test.",
            recording.display()
        )
        .into()),
        _ => Ok(()),
    }
}
