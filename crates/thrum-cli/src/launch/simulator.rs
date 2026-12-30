//! Install and relaunch a built game in the iOS simulator.

use super::{
    edits::Edits,
    ios::{IosEnvironment, build_app},
};
use crate::fs::{self, Run as _};
use crate::{Result, args::GameCommand, own::Session, rules::Cargo, tools_page};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

fn simulator_device(preferred: Option<&str>) -> Result<String> {
    if let Some(udid) = preferred
        && !udid.trim().is_empty()
    {
        return Ok(udid.trim().to_owned());
    }
    let out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "booted", "-j"])
        .run_and_read()?;
    if !out.status.success() {
        return Err("failed to query booted iOS simulators via simctl".into());
    }
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    if let Some(devices) = parsed["devices"].as_object() {
        for list in devices.values() {
            if let Some(arr) = list.as_array() {
                for device in arr {
                    if device["state"] == "Booted"
                        && device["name"]
                            .as_str()
                            .is_some_and(|n| n.contains("iPhone"))
                        && let Some(udid) = device["udid"].as_str()
                    {
                        return Ok(udid.to_owned());
                    }
                }
            }
        }
    }
    Err("no booted iPhone simulator found. Boot one in Simulator.app or via `xcrun simctl boot <udid>`".into())
}

fn install_and_launch(
    udid: &str,
    app: &Path,
    bundle_id: &str,
    cargo: &Cargo<'_>,
    command: &GameCommand,
    entry_out: &Path,
    entry_in: Option<&Path>,
    reload_handoff: Option<&Path>,
    link: Option<&crate::dev_link::Listener>,
    ios_env: &IosEnvironment,
) -> Result<()> {
    drop(
        Command::new("xcrun")
            .args(["simctl", "terminate", udid, bundle_id])
            .run_and_read(),
    );
    let install = Command::new("xcrun")
        .args(["simctl", "install", udid])
        .arg(app)
        .run_and_read()?;
    if !install.status.success() {
        return Err(format!(
            "simctl install failed: {}",
            String::from_utf8_lossy(&install.stderr)
        )
        .into());
    }

    let mut launch = Command::new("xcrun");
    launch.args(["simctl", "launch", udid, bundle_id]);
    launch.arg("--thrum-entry-out").arg(entry_out);
    let warning = warning_path(entry_out);
    drop(fs::remove_file(&warning));
    launch.arg("--thrum-warning-out").arg(&warning);
    if let Some(resume) = entry_in {
        launch.arg("--thrum-entry-in").arg(resume);
    }
    if let Some(handoff) = reload_handoff {
        launch.arg("--thrum-reload-handoff").arg(handoff);
    }
    if let Some(scene) = &command.scene {
        launch.arg("--thrum-scene").arg(scene);
    }
    if let Some(join) = &command.join {
        launch.arg("--thrum-join").arg(join);
    }
    if let Some(log) = &command.log {
        launch.arg("--thrum-log").arg(log);
    }
    if let Some(link) = link {
        launch
            .arg("--thrum-dev-link")
            .arg(link.address()?.to_string());
    }
    if let Some(witness) = &ios_env.witness {
        launch.arg("--thrum-ios-witness").arg(witness);
    }
    if let Some(script) = &ios_env.touch_script {
        launch.arg("--thrum-ios-touch-script").arg(script);
    }
    launch.args(&ios_env.sound_tap);
    let _ = cargo;
    let status = launch.run_and_read()?;
    if !status.status.success() {
        // Retry once on freshly booted simulator.
        let retry = launch.run_and_read()?;
        if !retry.status.success() {
            return Err(format!(
                "simctl launch failed: {}",
                String::from_utf8_lossy(&retry.stderr)
            )
            .into());
        }
    }
    Ok(())
}

pub(super) fn run(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    output: &Path,
    digest: &str,
    dev: bool,
    browser: &tools_page::Browser,
    ios_env: &IosEnvironment,
) -> Result<()> {
    let session = Session::new(output)?;
    let build_dir = session.0.join("ios-0");
    let (app, bundle_id, reported) = build_app(cargo, digest, &build_dir, dev)?;
    let watch = cargo.assets.watch(cargo.directory, cargo.legacy, false)?;
    let tools = dev
        .then(|| tools_page::Server::start(cargo.directory, false, browser))
        .transpose()?;
    let link = tools.as_ref().and_then(|server| server.link.as_ref());
    let udid = simulator_device(ios_env.device.as_deref())?;
    let entry = session.0.join("entry");
    install_and_launch(
        &udid, &app, &bundle_id, cargo, command, &entry, None, None, link, ios_env,
    )?;

    crate::get::the_rest(cargo, crate::get::Wanted::Ios)?;
    {
        let mut out = io::stdout().lock();
        writeln!(out, "THRUM_IOS_DEVICE={udid}")?;
        writeln!(out, "THRUM_IOS_BUNDLE={bundle_id}")?;
        if let Some(tools) = &tools {
            writeln!(out, "THRUM_TOOLS_URL={}/", tools.address)?;
        }
        out.flush()?;
    }

    let mut edits = Edits::new(cargo, &reported)?;
    let mut generation: u64 = 0;
    loop {
        if let Some(edition) = edits.ready(cargo, output, command, &watch, &session)? {
            match edition {
                Ok((rebuilt_app, assets)) => {
                    let handoff_path = tools
                        .as_ref()
                        .filter(|tools| tools.bridge.ready())
                        .and_then(|tools| {
                            tools
                                .bridge
                                .reload_request(
                                    serde_json::json!({"request": "take_reload_handoff"}),
                                    Duration::from_secs(5),
                                )
                                .ok()
                        })
                        .and_then(|reply| {
                            reply
                                .get("result")
                                .and_then(|r| r.get("handoff"))
                                .and_then(|h| h.as_str().map(str::to_owned))
                        })
                        .and_then(|json| {
                            let path = session.0.join(format!("handoff-{generation}.json"));
                            fs::write(&path, json).ok().map(|()| path)
                        });
                    let resume = session.0.join("resume");
                    let resume = if fs::copy(&entry, &resume).is_ok() {
                        Some(resume.as_path())
                    } else {
                        None
                    };
                    let rebuilt_cargo = Cargo {
                        assets: &assets,
                        ..cargo.clone()
                    };
                    install_and_launch(
                        &udid,
                        &rebuilt_app,
                        &bundle_id,
                        &rebuilt_cargo,
                        command,
                        &entry,
                        resume,
                        handoff_path.as_deref(),
                        link,
                        ios_env,
                    )?;
                    generation += 1;
                    let mut out = io::stdout().lock();
                    let _reported = writeln!(out, "THRUM_IOS_RELAUNCH={generation}");
                    drop(out.flush());
                }
                Err(error) => {
                    let _reported = writeln!(io::stderr().lock(), "{error}");
                }
            }
        }
        report_warning(&entry)?;
        thread::sleep(Duration::from_millis(100));
    }
}

/// Where the simulator app writes a scene-restart warning (`T0311`), beside
/// its scene entry record. The app's own stderr never reaches this tool.
fn warning_path(entry_out: &Path) -> PathBuf {
    entry_out.with_file_name("restart-warning")
}

/// Print a warning the relaunched app reported, once, as `thrum run` does on
/// Mac and web.
fn report_warning(entry: &Path) -> Result<()> {
    let path = warning_path(entry);
    if let Ok(text) = fs::read_to_string(&path) {
        fs::remove_file(&path)?;
        for line in text.lines().filter(|line| !line.is_empty()) {
            writeln!(io::stderr().lock(), "{line}")?;
        }
    }
    Ok(())
}
