//! One admission and promotion path for an explicitly reloaded MCP game
//! and the automatic watcher in thrum run.
mod data;
pub(super) mod open;
mod outcome;
mod receipt;
mod replay;
mod save;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use super::{
    changes,
    child::{Running, native_two_part},
    mac_reload,
    program::{Ended, Program},
    web,
};
use crate::{
    Result,
    args::{GameCommand, Mode},
    catalog::{self, Assets},
    metadata,
    own::Session,
    rules::{Cargo, warm},
    tools_page::{self, Bridge},
};
use outcome::{Promotion, elapsed};
use receipt::{Unconfirmed, Write};
use serde_json::{Value, json};

pub(crate) struct AgentGame {
    /// The game's own program on this Mac.
    program: Option<Program>,
    /// The browser that shows its page.
    child: Option<Running>,
    web: Option<web::Server>,
    pub(crate) tools: tools_page::Server,
    watch: std::sync::Arc<catalog::promotion::AssetWatch>,
    native: Option<mac_reload::MacParts>,
    // The host or browser can install a write before we receive the
    // complete receipt. Until then, disk cannot say what is running.
    unconfirmed: Unconfirmed,
    session: Session,
    /// Where this game keeps its saves, where the tool chose it.
    slots: Option<PathBuf>,
    live: Option<Live>,
}

impl AgentGame {
    pub(crate) fn same_device(&self, other: &Self) -> bool {
        self.program
            .as_ref()
            .zip(other.program.as_ref())
            .is_some_and(|(a, b)| a.same_process(b))
    }

    /// How its program ended, if it did for good, and why, if that is known.
    pub(crate) fn exited(&mut self) -> io::Result<Option<Ended>> {
        if let Some(over) = self.program.as_ref().and_then(Program::over) {
            return Ok(Some(over));
        }
        let Some(child) = &mut self.child else {
            return Ok(None);
        };
        Ok(child.exited()?.map(|status| Ended { status, why: None }))
    }

    /// The folder this game keeps its saves in, and whether that is removed when it stops.
    pub(crate) fn slots(&self) -> Option<(&Path, bool)> {
        let slots = self.slots.as_deref()?;
        Some((slots, slots.starts_with(&self.session.0)))
    }

    /// A folder, removed with this game, for another version of it to keep its saves in.
    pub(crate) fn slots_beside(&self) -> PathBuf {
        self.session.0.join("slots-beside")
    }

    /// Where a Web game's page is served.
    pub(crate) fn page(&self) -> Option<&str> {
        self.web.as_ref().map(|server| server.address.as_str())
    }
}

#[cfg(unix)]
impl Drop for AgentGame {
    fn drop(&mut self) {
        if self.web.is_some()
            && let Some(child) = &mut self.child
        {
            child.retire_browser();
        }
    }
}

pub(super) struct Live {
    base: PathBuf,
    /// The checkout whose own example this is.
    legacy: Option<PathBuf>,
    command: GameCommand,
    compiler: OsString,
    web: bool,
    path: Option<OsString>,
    engine: crate::engine::Settings,
    output: PathBuf,
    changes: changes::Changes,
    pub(super) accepted: changes::Edition,
    assets: Assets,
    drawn: u64,
    attempted: u64,
    generation: u64,
    // A Mac library embeds the shader inventory from its build. A later
    // WGSL-only promotion is installed separately on a replay device.
    native_shaders: Option<Value>,
    native_effects: Option<Value>,
    /// How often the program had started again when it was last given those.
    started: usize,
}

impl Live {
    pub(super) fn new(cargo: &Cargo<'_>, command: &GameCommand, output: &Path) -> Result<Self> {
        let mut changes = changes::Changes::new(cargo)?;
        let accepted = changes.read(command.mcp && !cargo.web)?;
        let drawn = cargo.assets.head()?.map_or(0, |head| head.generation);
        Ok(Self {
            base: cargo.directory.into(),
            legacy: cargo.legacy.map(Into::into),
            command: command.clone(),
            compiler: cargo.compiler.clone(),
            web: cargo.web,
            path: cargo.path.clone(),
            engine: cargo.engine.clone(),
            output: output.into(),
            changes,
            accepted,
            assets: cargo.assets.clone(),
            drawn,
            attempted: drawn,
            generation: 1,
            native_shaders: None,
            native_effects: None,
            started: 0,
        })
    }

    pub(super) fn verify_start(&self) -> Result<()> {
        self.changes.verify(&self.accepted, changes::Check::Startup)
    }

    fn verify_build(
        &self,
        report: &crate::direct::reported::Reported,
    ) -> Result<Option<changes::reported::Discovery>> {
        self.changes
            .built(&self.accepted, changes::Check::Startup, report)
    }

    fn started(&mut self, found: Option<changes::reported::Discovery>) {
        self.changes.installed(&mut self.accepted, found);
    }

    /// A program that was started again has the shaders of its build. Give it those saved since.
    fn give_again(&mut self, host: &mut AgentGame) -> Result<()> {
        // Whatever was saved, a rule that hangs would keep it out.
        if let Some(program) = &host.program {
            program.free()?;
        }
        let started = host.program.as_ref().map_or(0, Program::started_again);
        if started == self.started {
            return Ok(());
        }
        self.started = started;
        // It waits for a correction, which may be the code that it has.
        host.unconfirmed.sent(Write::Program);
        if let Some(program) = &host.program {
            program.connected()?;
        }
        if let Some(shaders) = &self.native_shaders {
            host.tools
                .bridge
                .reload_result(json!({"request":"reload_shader","shaders":shaders}))?;
        }
        if let Some(effects) = &self.native_effects {
            host.tools
                .bridge
                .reload_result(json!({"request":"reload_effects","effects":effects}))?;
        }
        Ok(())
    }

    fn promote(&mut self, host: &mut AgentGame) -> Result<Value> {
        let started = Instant::now();
        self.give_again(host)?;
        let watch = &host.watch;
        let legacy = self.legacy.clone();
        let graph = {
            let _gate = watch.admission();
            metadata::matched(&self.base, legacy.as_deref())?
        };
        let project = Cargo {
            directory: &self.base,
            game: metadata::package(&graph, &self.base)?,
            metadata: &graph,
            assets: &self.assets,
            legacy: legacy.as_deref(),
            structured_findings: true,
            agent: self.command.mcp,
            launch_jobs: None,
            web: self.web,
            compiler: self.compiler.clone(),
            path: self.path.clone(),
            engine: self.engine.clone(),
        };
        let save::Prepared {
            mut next,
            plan,
            held,
            assets,
        } = save::prepare(
            &project,
            &mut self.changes,
            &self.accepted,
            &host.unconfirmed,
            || watch.admission(),
        )?;
        let cargo = Cargo {
            assets: assets.as_ref().unwrap_or(&self.assets),
            ..project
        };
        let cook = Instant::now();
        let head = cargo.assets.synchronized(watch)?;
        let generation = head.map_or(0, |h| h.generation);
        self.attempted = generation;
        let art = generation > self.drawn;
        let cook_ms = elapsed(cook);
        let (promotion, discovery) = if plan.code {
            self.generation += 1;
            host.tools.bridge.source_built(false);
            let promotion = match promote_code(host, &cargo, self, &next) {
                Err(why) if mac_reload::link_again(&*why) => {
                    self.generation += 1;
                    promote_code(host, &cargo, self, &next)?
                }
                result => result?,
            };
            host.tools.bridge.source_built(true);
            self.native_shaders = None;
            self.native_effects = None;
            promotion
        } else {
            let target = match &host.web {
                Some(page) => data::Target::Web(page),
                None => data::Target::Native {
                    shaders: &mut self.native_shaders,
                    effects: &mut self.native_effects,
                },
            };
            let promoted = data::promote(
                &self.base,
                &plan,
                &host.tools.bridge,
                &mut host.unconfirmed,
                target,
            );
            if let (Err(_), Some(held)) = (&promoted, &held) {
                // The game goes on with what it had, and so does a replay beside it.
                crate::fs::write(self.base.join(catalog::SCENERY), held)?;
            }
            (promoted?, None)
        };
        let status = if promotion.waiting_for_tab() {
            Value::Null
        } else {
            drawn(
                &host.tools.bridge,
                if cargo.assets.has_sheets() {
                    head
                } else {
                    None
                },
            )?
        };
        let reloaded = [
            ("assets", art),
            ("shaders", plan.shaders),
            ("effects", plan.effects),
            ("content", plan.content),
            ("code", plan.code),
        ]
        .into_iter()
        .filter_map(|(name, changed)| changed.then_some(name))
        .collect::<Vec<_>>();
        let reply = promotion.result(&status, started, cook_ms, &reloaded);
        if let Some(assets) = assets {
            self.assets = assets;
        }
        self.drawn = generation;
        self.changes.installed(&mut next, discovery);
        self.accepted = next;
        host.unconfirmed.confirmed();
        Ok(reply)
    }
}

/// Only Rust saves enter this branch. Start the isolated lint and the game
/// compilation together; the successful library or wasm is the startup check.
fn promote_code(
    host: &mut AgentGame,
    cargo: &Cargo<'_>,
    live: &Live,
    edition: &changes::Edition,
) -> Result<(Promotion, Option<changes::reported::Discovery>)> {
    let command = &live.command;
    let number = live.generation;
    if let Some(server) = &host.web {
        let built = warm::build(cargo, &live.output, || {
            web::candidate::compile(
                cargo,
                &host.session,
                number,
                !command.web_debug_names,
                edition,
            )
        })?;
        let discovery =
            live.changes
                .built(edition, changes::Check::Candidate, &built.built.reported)?;
        let handoff = Instant::now();
        let outcome = server.promote(&host.tools.bridge, cargo, &built.built, &built.pass);
        // Hidden validation can refuse the bundle before a switch. Once it
        // is served, a lost reply can leave the tab running this generation.
        if server.serving(number) {
            host.unconfirmed.sent(Write::Program);
        }
        let reply = outcome?;
        web::tell_prints(cargo, &host.tools.bridge)?;
        built.accepted(cargo)?;
        return Ok((
            Promotion::compiled(&built, handoff, reply, built.built.units.clone(), None),
            discovery,
        ));
    }
    let built = warm::build(cargo, &live.output, || {
        mac_reload::build_parts(cargo, &host.session, number, edition)
    })?;
    let discovery =
        live.changes
            .built(edition, changes::Check::Candidate, &built.built.reported)?;
    let handoff = Instant::now();
    let library = host
        .native
        .as_ref()
        .filter(|active| active.host == built.built.host)
        .and(built.built.game_dylib.as_ref());
    let reply = if let Some(library) = library {
        // dyld can take seconds on a busy Mac. Keep the same request
        // pending, leaving time in the watcher wait for the build.
        let ask = || {
            host.tools.bridge.reload_request(
                json!({"request":"code_reload","library":library,"pass":built.pass}),
                Duration::from_secs(90),
            )
        };
        let program = host.program.as_ref().expect("a Mac game has a program");
        // A program whose rule hangs hears nothing, and one may have begun to hang just now.
        program.free()?;
        let mut answer = ask();
        // Nothing but the saved code calls `game`, so asking again would hang again.
        let makes = |hang: Value| hang["fault"]["function"].is_string();
        let makes = host.tools.bridge.hanging().is_some_and(makes);
        if program.free()? && !makes {
            answer = ask();
            // The saved code itself hangs as it starts, so the game stays with what it had.
            program.free()?;
        }
        let reply = host.unconfirmed.reply(Write::Program, answer)?;
        program.runs(library);
        reply
    } else {
        // A changed engine cannot be installed into this process. Validate
        // its entry before closing the current window or offscreen host.
        mac_reload::preflight(cargo, &host.session, &built.built, &built.pass)?;
        built.accepted(cargo)?;
        host.unconfirmed.sent(Write::Program);
        host.native = None;
        drop(host.program.take());
        let entry = host.session.0.join("entry");
        let resume = host.session.0.join("resume");
        let whole = super::build::is_whole(cargo);
        let resumes = whole && crate::fs::copy(&entry, &resume).is_ok();
        let launch = native_two_part(
            cargo.directory,
            cargo.assets,
            command,
            &built.built,
            (&entry, resumes.then_some(resume.as_path())),
            host.tools.link.as_ref(),
        )?;
        let keep = host.session.0.join("kept");
        // The run of the program before is not this one's.
        let _gone = crate::fs::remove_dir_all(&keep);
        let program = Program::start(launch, &keep, true, &host.tools.bridge)?;
        host.program.insert(program).connected()?;
        let why = if whole {
            "an example of the repository compiles the engine with itself"
        } else {
            "the engine, Cargo features or toolchain changed"
        };
        {
            use std::io::Write as _;
            let _reported = writeln!(
                io::stderr().lock(),
                "code reload: {why}; the game opens again"
            );
        }
        json!({"restart":true,"diagnostic":why})
    };
    if reply["restart"] != true {
        built.accepted(cargo)?;
    }
    let result = Promotion::compiled(
        &built,
        handoff,
        reply,
        built.built.units.clone(),
        built.built.direct,
    );
    host.native = Some(built.built);
    Ok((result, discovery))
}

fn drawn(bridge: &Bridge, head: Option<thrum_asset::Head>) -> Result<Value> {
    let start = Instant::now();
    loop {
        let reply = bridge.reload_request(json!({"request":"status"}), Duration::from_secs(10))?;
        if reply.get("error").is_some() {
            return Err(reply.to_string().into());
        }
        let stats = &reply["result"]["assets"];
        if head.is_none_or(|head| {
            stats["generation"].as_u64().is_some_and(|value| {
                value > head.generation
                    || value == head.generation && stats["manifest"] == head.manifest.to_string()
            })
        }) {
            return Ok(reply);
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err(
                format!("the game has not drawn the published assets yet ({stats})").into(),
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn refusal(message: &str) -> Value {
    crate::refusal::from_text(message, "reload-refused")
}

impl AgentGame {
    /// MCP owns promotion of code and data in this game. The independent
    /// cook must also stay on this drawn generation while we sample.
    pub(crate) fn experiment_art(
        &self,
    ) -> Option<(std::sync::Arc<catalog::promotion::AssetWatch>, u64)> {
        self.live
            .as_ref()
            .map(|live| (std::sync::Arc::clone(&self.watch), live.drawn))
    }

    /// Whether a save waits that a reload would bring in. Pictures and models show by themselves.
    pub(crate) fn save_waits(&self) -> bool {
        self.live.as_ref().is_some_and(|live| {
            let published = changes::Check::Published;
            self.unconfirmed.any() || live.changes.verify(&live.accepted, published).is_err()
        })
    }

    pub(crate) fn reload(&mut self) -> Value {
        let Some(mut live) = self.live.take() else {
            return refusal("this session cannot reload a solo game");
        };
        let was_unconfirmed = self.unconfirmed.any();
        let result = live
            .promote(self)
            .and_then(|reply| self.reload_engine_shaders(reply));
        self.live = Some(live);
        result.unwrap_or_else(|error| {
            let mut item = refusal(&error.to_string());
            if self.unconfirmed.any() {
                if !was_unconfirmed {
                    item["error_code"] = "reload-unconfirmed".into();
                }
                item["unconfirmed"] = true.into();
            }
            item
        })
    }

    /// Bring a Mac game up to the engine's own saved shaders, after everything else. Code that
    /// opened the game again was built from them.
    fn reload_engine_shaders(&self, mut reply: Value) -> Result<Value> {
        if self.native.is_none() || reply["world"] == "restarted_host" {
            return Ok(reply);
        }
        let engine = self
            .tools
            .bridge
            .reload_result(json!({"request":"reload_engine_shaders"}))?;
        if let Some(files) = engine["files"].as_array().filter(|files| !files.is_empty()) {
            reply["engine_shaders"] = json!({"files":files,"outcome":engine["outcome"]});
            if let Some(reloaded) = reply["reloaded"].as_array_mut() {
                reloaded.push("engine_shaders".into());
            }
        }
        Ok(reply)
    }

    pub(super) fn run_edits(mut self) -> Result<()> {
        use std::io::Write;
        self.tools.bridge.watching();
        let mut revision = 0_u64;
        let mut latest = Value::Null;
        loop {
            if let Some(ended) = self.exited()? {
                self.tools.bridge.tell_what_is_left();
                return if ended.status.success() {
                    Ok(())
                } else {
                    Err(format!("the game stopped: {ended}").into())
                };
            }
            if self.web.as_ref().is_some_and(web::Server::stopped) {
                return Err("the game server stopped unexpectedly".into());
            }
            // Only acknowledge clients present before this scan. The
            // automatic watcher's promotion decision remains independent.
            let waiting = self.tools.bridge.waiters();
            let live = self.live.as_mut().expect("watching a development game");
            let changed = live.changes.ready()?;
            if changed || (!live.changes.settling() && self.watch.published() > live.attempted) {
                live.attempted = self.watch.published();
                latest = self.reload();
                revision += 1;
                // In one piece, because what the game prints is written beside it.
                let line = format!("THRUM_RELOAD={latest}\n");
                let _reported = io::stderr().lock().write_all(line.as_bytes());
                // A second save might have arrived during the build.
                continue;
            }
            if !waiting.is_empty() && !live.changes.settling() {
                // The cooker's filesystem notification may trail the save.
                // Its ordinary publication will be seen on the next pass.
                let settled = live.assets.synchronized(&self.watch).and_then(|_| {
                    if latest.get("error").is_some() {
                        Ok(())
                    } else {
                        live.changes
                            .verify(&live.accepted, changes::Check::Published)
                    }
                });
                // Keep both the watcher and the independent cook on one
                // version through the attached client's last picture and rewind.
                let _art = self.watch.admission();
                if self.watch.published() > live.attempted {
                    continue;
                }
                let receipt = match settled {
                    Ok(()) => &latest,
                    Err(why) => &refusal(&why.to_string()),
                };
                self.tools
                    .bridge
                    .publish(waiting, &json!({"revision":revision,"receipt":receipt}));
                continue;
            }
            let scan = Duration::from_millis(45);
            if let Some(quiet) = live.changes.quiet_remaining() {
                thread::sleep(scan.min(quiet));
            } else {
                self.tools.bridge.wait_for_scan(scan);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Promotion, refusal};
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn a_kept_world_says_what_of_the_save_was_refused() {
        let warning = "the level stands as it was: T0607";
        let promotion = Promotion::data(
            json!({"kept_world": true, "diagnostic": null, "restart_warning": warning}),
            0.0,
            Instant::now(),
        );
        let said = promotion.result(&json!({}), Instant::now(), 0.0, &["code"]);
        assert_eq!(
            (&said["world"], &said["reason"]),
            (&json!("kept"), &json!(warning))
        );
    }

    #[test]
    fn reload_keeps_compiler_findings_addressable() {
        let checked = json!({"success": false, "findings": [
            {"code":"E0425","message":"unknown brake","span":{"file":"rules.rs","line":68}},
            {"code":"E0282","message":"type needed"}
        ]});
        let result = refusal(&checked.to_string());
        assert_eq!(result["error"], "unknown brake (and 1 more in `findings`)");
        assert_eq!(result["error_code"], "E0425");
        assert_eq!(result["findings"], checked["findings"]);
        let other = refusal("other failure");
        assert_eq!(other["error"], "other failure");
        assert_eq!(other["error_code"], "reload-refused");
    }
}
