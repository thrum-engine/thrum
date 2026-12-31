pub(crate) mod build;
pub(crate) mod changes;
mod child;
pub(super) mod dev_entry;
mod edits;
pub(crate) mod ios;
mod live;
pub(super) mod loops;
mod mac_reload;
mod program;
mod simulator;
pub(crate) mod web;

use crate::fs::{self, Run as _};
use std::{
    io::{self, Write},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

use build::{Built, build, development};
use child::{Running, native};
use edits::Edits;
pub(crate) use live::AgentGame;
use live::open::launch_game;

use crate::{
    Result,
    args::{GameCommand, Mode},
    own::Session,
    rules::Cargo,
    tools_page,
};

/// The lease helper will wait for this command to exit. Build only the
/// two independent Cargo targets. A real launch still verifies the game
/// library and publishes its own receipt before opening the window.
pub(crate) fn prebuild(cargo: &Cargo<'_>, command: &GameCommand, output: &Path) -> Result<()> {
    let live = live::Live::new(cargo, command, output)?;
    crate::rules::warm::build(cargo, output, || {
        mac_reload::prebuild(cargo, &live.accepted)
    })?;
    live.verify_start()
}

/// Compile what `run` would start, so that nothing is left to compile when it does.
pub(crate) fn compile(cargo: &Cargo<'_>, command: &GameCommand, output: &Path) -> Result<()> {
    let dev = development(cargo, command);
    let window = matches!(command.mode, Mode::Mac | Mode::Offscreen);
    if dev && window && editor(cargo, command) {
        return prebuild(cargo, command, output);
    }
    let digest = &crate::rules::check(cargo, output)?;
    if command.mode == Mode::Ios {
        let session = Session::new(output)?;
        return ios::build_app(cargo, digest, &session.0.join("ios-0"), dev).map(drop);
    }
    build(cargo, digest, command.mode, dev, &Session::new(output)?).map(drop)
}

pub(crate) fn run(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    output: &Path,
    browser: &tools_page::Browser,
    ios_env: &ios::IosEnvironment,
) -> Result<()> {
    let dev = development(cargo, command);
    if dev && editor(cargo, command) {
        return launch_game(cargo, command, output, browser, true, None)?.run_edits();
    }
    let digest = &crate::rules::check(cargo, output)?;
    let session = Session::new(output)?;
    if command.mode == Mode::Serve {
        let executable = build(cargo, digest, Mode::Serve, false, &session)?;
        let mut launch = Command::new(executable.program);
        launch
            .current_dir(cargo.directory)
            .args([
                "--thrum-serve",
                command.bind.as_deref().unwrap_or("127.0.0.1:0"),
            ])
            .args(&command.game_args);
        cargo.assets.apply(&mut launch);
        let status = launch.run()?;
        return if status.success() {
            Ok(())
        } else {
            Err(format!("match host exited with {status}").into())
        };
    }
    if command.mode == Mode::Web {
        let wasm = build(cargo, digest, Mode::Web, dev, &session)?;
        let watch = cargo.assets.watch(cargo.directory, cargo.legacy, true)?;
        crate::get::the_rest(cargo, crate::get::Wanted::Web)?;
        return web::serve(
            cargo,
            command,
            output,
            &wasm,
            &watch,
            dev.then_some(browser),
        );
    }
    if command.mode == Mode::Ios {
        return simulator::run(cargo, command, output, digest, dev, browser, ios_env);
    }
    // A game that is only heard ends by itself, and nobody works it.
    let listens = command.game_args.iter().any(|arg| arg == "--thrum-listen");
    let single_run = command.bind.is_some()
        || command.join.is_some()
        || command.mode == Mode::Shot
        || command.record.is_some()
        || command.replay.is_some()
        || command
            .game_args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--thrum-fixed" | "--thrum-realtime"))
        || listens;
    let Built {
        program: mut executable,
        reported,
        ..
    } = build(cargo, digest, command.mode, dev, &session)?;
    if single_run {
        let _watch = if command.mode == Mode::Shot
            || listens
            || command.bind.is_some()
            || command.join.is_some()
        {
            None
        } else {
            Some(cargo.assets.watch(cargo.directory, cargo.legacy, false)?)
        };
        let tools = (dev && command.replay.is_none() && !listens)
            .then(|| tools_page::Server::start(cargo.directory, false, browser))
            .transpose()?;
        let link = tools.as_ref().and_then(|server| server.link.as_ref());
        let result = native(cargo, command, &executable, None, link)?.run()?;
        return if result.success() {
            Ok(())
        } else {
            Err(format!("game exited with {result}").into())
        };
    }
    let watch = cargo.assets.watch(cargo.directory, cargo.legacy, false)?;
    let tools = dev
        .then(|| tools_page::Server::start(cargo.directory, false, browser))
        .transpose()?;
    let link = tools.as_ref().and_then(|server| server.link.as_ref());
    let mut edits = Edits::new(cargo, &reported)?;
    let mut child = Running::start(&mut native(
        cargo,
        command,
        &executable,
        Some((&session.0.join("entry"), None)),
        link,
    )?)?;
    loop {
        if let Some(status) = child.exited()? {
            drop(watch);
            return if status.success() {
                Ok(())
            } else {
                Err(format!("game exited with {status}").into())
            };
        }
        if let Some(edition) = edits.ready(cargo, output, command, &watch, &session)? {
            match edition {
                Ok((rebuilt_executable, assets)) => {
                    let entry = session.0.join("entry");
                    let resume = session.0.join("resume");
                    let resume = if fs::copy(&entry, &resume).is_ok() {
                        Some(resume.as_path())
                    } else {
                        None
                    };
                    child.stop_before_restart()?;
                    let rebuilt = Cargo {
                        assets: &assets,
                        ..cargo.clone()
                    };
                    child = Running::start(&mut native(
                        &rebuilt,
                        command,
                        &rebuilt_executable,
                        Some((&entry, resume)),
                        link,
                    )?)?;
                    let _removed = fs::remove_file(&executable);
                    executable = rebuilt_executable;
                }
                Err(error) => {
                    let _reported = writeln!(io::stderr().lock(), "{error}");
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Split one machine's default capacity between independent startup
/// builds. Keep small machines and other commands on Cargo's usual path.
pub(super) fn startup_jobs(cargo: &Cargo<'_>, command: &GameCommand) -> Option<usize> {
    let native = command.mode != Mode::Web;
    if !editor(cargo, command) || !development(cargo, command) || native && build::is_whole(cargo) {
        return None;
    }
    let lanes = if command.mode == Mode::Web { 3 } else { 2 };
    let jobs = thread::available_parallelism().ok()?.get() / lanes;
    (jobs >= 2).then_some(jobs)
}

fn editor(cargo: &Cargo<'_>, command: &GameCommand) -> bool {
    command.bind.is_none()
        && command.join.is_none()
        && command.record.is_none()
        && command.replay.is_none()
        && (command.mode == Mode::Web
            || matches!(command.mode, Mode::Mac | Mode::Offscreen) && mac_reload::supported(cargo))
}

pub(super) fn agent_game(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    output: &Path,
    browser: &tools_page::Browser,
) -> Result<AgentGame> {
    launch_game(
        cargo,
        command,
        output,
        &browser.for_agent(),
        editor(cargo, command),
        None,
    )
}

pub(super) fn beside_game(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    output: &Path,
    browser: &tools_page::Browser,
    first: &AgentGame,
) -> Result<AgentGame> {
    launch_game(
        cargo,
        command,
        output,
        &browser.for_agent(),
        editor(cargo, command),
        Some(first),
    )
}

#[cfg(test)]
mod tests;
