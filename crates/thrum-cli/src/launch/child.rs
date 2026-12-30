//! The native command lines used for the first program and its replacements.
//! Keep a handle while the child runs so a failed launch also retires it.

use super::mac_reload;
use crate::{
    Result,
    args::{GameCommand, Mode},
    catalog,
    fs::Run as _,
    own::Session,
    rules::Cargo,
};
use std::{
    io,
    path::Path,
    process::{Child, Command, ExitStatus},
};

pub(super) fn chrome(session: &Session, address: &str) -> io::Result<Running> {
    let profile = session.0.join("chrome");
    Running::start(
        crate::review::chrome::headless(&profile)
            .arg("--window-size=960,640")
            .arg(format!("{address}/")),
    )
}

pub(super) struct Running(Child);

impl Running {
    pub(super) fn start(command: &mut Command) -> io::Result<Self> {
        command.start().map(Self)
    }

    pub(super) fn exited(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    pub(super) fn stop_before_restart(&mut self) -> io::Result<()> {
        self.0.kill()?;
        self.0.wait()?;
        Ok(())
    }

    /// Let Chrome retire its child renderers before deleting their profile.
    /// Drop still kills and waits for a browser that hangs.
    #[cfg(unix)]
    pub(super) fn retire_browser(&mut self) {
        use std::{thread, time::Duration};
        let child = &mut self.0;
        if matches!(child.try_wait(), Ok(None)) {
            let sent = Command::new("/bin/kill")
                .arg("-TERM")
                .arg(child.id().to_string())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .run();
            if sent.is_ok_and(|status| status.success()) {
                let started = std::time::Instant::now();
                while started.elapsed() < Duration::from_secs(3)
                    && matches!(child.try_wait(), Ok(None))
                {
                    thread::sleep(Duration::from_millis(12));
                }
            }
        }
    }
}

pub(super) fn native_two_part(
    directory: &Path,
    assets: &catalog::Assets,
    command: &GameCommand,
    parts: &mac_reload::MacParts,
    (entry_out, resume): (&Path, Option<&Path>),
    link: Option<&crate::dev_link::Listener>,
) -> Result<Command> {
    let mut launch = Command::new(&parts.host);
    launch.args(&command.game_args).current_dir(directory);
    if let Some(library) = &parts.game_dylib {
        launch.env("THRUM_DEV_GAME_DYLIB", library);
    }
    assets.apply(&mut launch);
    if let Some(link) = link {
        launch
            .arg("--thrum-dev-link")
            .arg(link.address()?.to_string());
    }
    launch.arg("--thrum-entry-out").arg(entry_out);
    if let Some(resume) = resume {
        launch.arg("--thrum-entry-in").arg(resume);
    }
    if command.mcp {
        launch
            .env("THRUM_BACKGROUND", "1")
            .stdin(std::process::Stdio::null());
    }
    Ok(launch)
}

impl Drop for Running {
    fn drop(&mut self) {
        let _stopped = self.0.kill();
        let _waited = self.0.wait();
    }
}

pub(super) fn native(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    path: &Path,
    entry: Option<(&Path, Option<&Path>)>,
    link: Option<&crate::dev_link::Listener>,
) -> Result<Command> {
    let mut launch = Command::new(path);
    launch.args(&command.game_args).current_dir(cargo.directory);
    cargo.assets.apply(&mut launch);
    if let Some(address) = &command.bind {
        launch.args(["--thrum-host", address]);
    }
    if let Some(ticket) = &command.join {
        launch.args(["--thrum-join", ticket]);
    }
    if let Some(link) = link {
        launch
            .arg("--thrum-dev-link")
            .arg(link.address()?.to_string());
    }
    if let Some((output, resume)) = entry {
        launch.arg("--thrum-entry-out").arg(output);
        if let Some(resume) = resume {
            launch.arg("--thrum-entry-in").arg(resume);
        }
    }
    if command.mcp {
        launch.env("THRUM_BACKGROUND", "1");
    }
    if command.mode == Mode::Offscreen || command.mcp {
        launch.stdin(std::process::Stdio::null());
    }
    Ok(launch)
}
