//! Reconstruct local presentation independently of authoritative tick admission.
mod picture;
mod probe;
mod solids;
use crate::{
    Error, Game, Recording, Result, TestGame,
    game::{
        assets::Assets,
        observation::{Observation, ScreenEvent as Raw},
        recording::{
            Playback,
            trace::{
                OpenTrace, Ready, Session, Stopped, changes, incompatible, invalid_tick,
                verify_recorded,
            },
        },
        screen::{interface::Display, trace::Screen},
    },
    run::input::TickInputs,
    runtime::{PauseAsk, PauseRequest},
};
use serde_json::{Value, json};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// How often a replay to a traced tick reports the tick it has reached.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// A tick this replay reached and the digest it computed there.
fn reached(game: &TestGame) -> Value {
    json!({"tick":game.committed_tick(),"digest":format!("{:016x}",game.digest())})
}

fn prepared_reply(game: &TestGame, digests: Option<Vec<Value>>) -> Value {
    let mut reply = reached(game);
    if let Some(digests) = digests {
        reply["digests"] = digests.into();
    }
    reply
}

impl Game {
    /// Explain a recorded tick as JSON. An unmatched probe replaces the local
    /// device sample in an isolated replay. The original recording is unchanged.
    ///
    /// ```
    /// fn inspect(game: thrum::Game, run: thrum::Recording) -> thrum::Result<String> {
    ///     game.trace_input(run, 1, Some("key:Space"), [960, 540])
    /// }
    /// ```
    /// # Errors
    /// The recording, requested tick, viewport or probe is invalid, or the game refused the step.
    pub fn trace_input(
        self,
        run: Recording,
        tick: u64,
        input: Option<&str>,
        viewport: [u32; 2],
    ) -> Result<String> {
        let report = self.trace_report(run, tick, input, viewport)?;
        Ok(report.to_string())
    }

    pub(in crate::game) fn trace_report(
        self,
        run: Recording,
        tick: u64,
        input: Option<&str>,
        viewport: [u32; 2],
    ) -> Result<Value> {
        report(self, run, tick, input, viewport)
    }
}

fn report(
    source: impl OpenTrace,
    run: Recording,
    tick: u64,
    input: Option<&str>,
    viewport: [u32; 2],
) -> Result<Value> {
    let mut game = source.open_trace(run, tick)?;
    let assets = std::sync::Arc::clone(game.definition.assets());
    let replay = game
        .session
        .take_for_trace()
        .ok_or_else(|| invalid_tick(tick))?;
    let screen = Screen::new(&game.definition.theme(), viewport, assets)?;
    let prepared = Prepared::new(&mut game, replay, screen, tick, input, &mut |_| {}, None)?;
    Ok(prepared.finish(&mut game)?.0)
}

/// Only the trace operation borrows both sides. Between queries the screen
/// stays with presentation and the replay cursor with the session.
pub(in crate::game) struct Prepared {
    screen: Box<Screen>,
    pending: Ready,
}

pub(in crate::game) struct Finished {
    screen: Box<Screen>,
    stopped: Stopped,
}

/// Tidy what one replayed tick leaves for the next.
fn after_tick(game: &mut TestGame, admitted: &TickInputs) {
    game.session.resume_controls();
    if !game.session.world().state().paused() || admitted.time_step {
        game.screens.active_mut().primary_mut().input.finish_tick();
    }
    if TestGame::ready_command(
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut(),
        &game.session.world().state().players.roster,
        admitted,
    )
    .is_some()
    {
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .pop_front();
    }
    game.screens
        .active_mut()
        .primary_mut()
        .submission
        .replies
        .get_mut()
        .clear();
    game.session.controls_mut().inputs.pause.clear();
}

impl Prepared {
    /// Commit the tick and explain it. The replay stops there, and can go on.
    pub(in crate::game) fn finish(mut self, game: &mut TestGame) -> Result<(Value, Finished)> {
        let (report, said) = crate::fault::said::kept(|| {
            self.screen.target(
                game,
                &mut self.pending.input,
                (self.pending.expected, self.pending.tool_hold),
                &self.pending.events[self.pending.split..],
                self.pending.probe.as_deref(),
                &self.pending.before,
            )
        });
        let mut report = report?;
        if !said.is_empty() {
            report["log"] = json!(said);
        }
        let rest = self
            .pending
            .probe
            .is_none()
            .then_some((self.pending.input, self.pending.rest));
        let screen = self.screen;
        Ok((
            report,
            Finished {
                screen,
                stopped: Stopped { rest },
            },
        ))
    }

    /// Bring the replay to the tick before this one. It says again what was said before, to nobody.
    pub(in crate::game) fn new(
        game: &mut TestGame,
        replay: Playback,
        screen: Box<Screen>,
        tick: u64,
        input: Option<&str>,
        progress: &mut dyn FnMut(u64),
        digests: Option<&mut Vec<Value>>,
    ) -> Result<Self> {
        crate::fault::said::quietly(|| {
            Self::reach(game, replay, screen, tick, input, progress, digests)
        })
    }

    fn reach(
        game: &mut TestGame,
        mut replay: Playback,
        mut screen: Box<Screen>,
        tick: u64,
        input: Option<&str>,
        progress: &mut dyn FnMut(u64),
        mut digests: Option<&mut Vec<Value>>,
    ) -> Result<Self> {
        replay.check_tick(game, tick)?;
        let viewport = screen.extent;
        let probe = input.map(|s| probe::parse(s, viewport)).transpose()?;
        game.screen()
            .touch_viewport(viewport.map(|n| n as f32), [0.0; 4]);
        // However long the replay takes, the tool hears the tick it has reached at this interval,
        // and gives up only on a silence.
        let mut reported = Instant::now();
        while let Some(entry) = replay.trace_next(game, |reached| {
            if reported.elapsed() >= PROGRESS_INTERVAL {
                progress(reached);
                reported = Instant::now();
            }
        })? {
            let admitted = entry.input;
            if entry.tick == tick {
                let events = entry.screen_events;
                // Replay the historical viewport changes through the prefix.
                // At the queried tick both CPU projection and the submitted
                // images share the requested physical viewport.
                screen.endpoint = Some(viewport);
                if screen.extent != viewport {
                    screen.extent = viewport;
                    screen.set_touch_metrics(game);
                }
                let split = screen.before(game, &events)?;
                return Ok(Prepared {
                    pending: Ready {
                        before: screen.snapshot(game),
                        input: admitted,
                        expected: entry.digest,
                        tool_hold: entry.tool_hold,
                        events,
                        split,
                        probe,
                        rest: replay,
                    },
                    screen,
                });
            }
            screen.events(game, &entry.screen_events, false, None)?;
            game.step_admitted(&admitted)?;
            game.screens.active_mut().primary_mut().tool_hold = entry.tool_hold;
            verify_recorded(game, entry.tick, entry.digest)?;
            if let Some(digests) = &mut digests {
                digests.push(reached(game));
            }
            after_tick(game, &admitted);
        }
        Err(invalid_tick(tick))
    }
}

impl Screen {
    pub(in crate::game) fn new(
        theme: &crate::Theme,
        extent: [u32; 2],
        assets: impl Into<std::sync::Arc<Assets>>,
    ) -> Result<Box<Self>> {
        if !extent.iter().all(|n| (1..=16384).contains(n)) {
            return Err(probe::bad());
        }
        Ok(Box::new(Self {
            assets: assets.into(),
            display: Display::replay(theme)?,
            extent,
            endpoint: None,
            drew: false,
            recorded_draws: false,
            draft: None,
            submitted: None,
            now: Duration::ZERO,
            routes: Vec::new(),
        }))
    }

    fn set_touch_metrics(&self, game: &mut TestGame) {
        let (size, insets) = self.display.touch_metrics(self.extent);
        game.screen().touch_viewport(size, insets);
    }

    fn draw(&mut self, game: &mut TestGame, dt: f32, alpha: Option<f32>) -> Result {
        if !game.publish_screen_page() {
            return Err(Error::invalid("trace", "missing publication"));
        }
        game.draw_sample(dt, alpha, Some(self.extent.map(|v| v as f32)))?;
        self.drew = true;
        self.draft = Some(self.display.draw_layout(game, self.extent, false));
        Ok(())
    }

    fn picture(&mut self, game: &mut TestGame) -> Result {
        // The trace's own picture has no screen time. In a recording with
        // pictures of its own the rig stays where the last one left it, so the
        // report shows only what the tick moved; with none, it is on target.
        game.screens.active_mut().primary_mut().keep_camera = self.recorded_draws;
        self.draw(game, 0.0, Some(1.0))?;
        self.submit(game, true);
        Ok(())
    }

    fn submit(&mut self, game: &mut TestGame, full: bool) {
        if full {
            game.screen().__picture_submitted();
        } else {
            // TestScreen::advance publishes controls without starting burst lifetimes.
            game.submit_screen_interface();
        }
        self.display.submit_layout(game, self.now);
        if let Some(paint) = self.draft.take() {
            self.submitted = Some(paint);
        }
    }

    fn events(
        &mut self,
        game: &mut TestGame,
        events: &[Observation],
        observe: bool,
        selected: Option<&Raw>,
    ) -> Result {
        for event in events {
            self.now = Duration::try_from_secs_f64(event.time).map_err(|_| probe::bad())?;
            game.replay_hands_of(event.place.min(crate::player::PLACES - 1));
            match &event.event {
                Raw::Draw {
                    dt,
                    alpha,
                    viewport,
                    layout,
                } => {
                    if let Some(size) = viewport {
                        self.resize(*size)?;
                    }
                    if let Some(m) = layout
                        && (!(1..=3).contains(&m.scale)
                            || m.insets.iter().any(|v| !(0.0..=16384.0).contains(v)))
                    {
                        return Err(probe::bad());
                    }
                    if viewport.is_some() || layout.is_some() {
                        self.display.replay_layout(self.extent, *layout);
                        self.set_touch_metrics(game);
                    }
                    self.recorded_draws = true;
                    self.draw(game, *dt, *alpha)?;
                }
                Raw::Queued { .. } => {}
                Raw::Submit => self.submit(game, true),
                Raw::SubmitInterface => self.submit(game, false),
                Raw::Viewport(size, insets) => {
                    self.resize(*size)?;
                    game.screen()
                        .touch_viewport(self.extent.map(|v| v as f32), *insets);
                }
                raw => {
                    let observe =
                        observe && selected.is_none_or(|first| probe::same_contact(first, raw));
                    let mask = selected.and_then(probe::pad_mask);
                    let routes = game.pressed_by_player(|game| {
                        self.display
                            .route_recorded(game, raw, self.now, observe, mask)
                    });
                    self.routes.extend(routes?);
                }
            }
        }
        if !observe && !events.is_empty() {
            Self::clear_requests(game);
        }
        Ok(())
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite viewport bounded before conversion"
    )]
    fn resize(&mut self, size: [f32; 2]) -> Result {
        if !size.iter().all(|n| (1.0..=16384.0).contains(n)) {
            return Err(probe::bad());
        }
        self.extent = self.endpoint.unwrap_or_else(|| size.map(|v| v as u32));
        Ok(())
    }

    // The test speaker and pad collect one-shot requests until read.
    // Only voices still playing are part of the before picture.
    fn clear_requests(game: &mut TestGame) {
        drop(
            game.screens
                .active_mut()
                .primary_mut()
                .speaker
                .get_mut()
                .take_played(),
        );
        crate::frame::pad::clear_pulses(&game.screens.active().primary().input.remap);
    }

    fn before(&mut self, game: &mut TestGame, events: &[Observation]) -> Result<usize> {
        let split = events
            .iter()
            .position(|o| {
                !matches!(
                    o.event,
                    Raw::Draw { .. }
                        | Raw::Submit
                        | Raw::SubmitInterface
                        | Raw::Viewport(..)
                        | Raw::Queued { .. }
                )
            })
            .unwrap_or(events.len());
        self.events(game, &events[..split], false, None)?;
        // The last submission may be several ticks old. Running an extra
        // handler here would make a discarded modal interactive. A headless
        // recording has no such submission, so build its initial interface.
        if !self.drew {
            self.picture(game)?;
            Self::clear_requests(game);
        } else if self
            .submitted
            .as_ref()
            .is_some_and(|paint| paint.list.extent != self.extent)
        {
            self.draft = None;
            self.submitted = Some(self.display.draw_layout(game, self.extent, true));
            self.display.submit_layout(game, self.now);
        }
        Ok(split)
    }

    fn target(
        &mut self,
        game: &mut TestGame,
        input: &mut TickInputs,
        (expected, tool_hold): (u64, Option<bool>),
        recorded: &[Observation],
        probe: Option<&[Raw]>,
        before: &Value,
    ) -> Result<Value> {
        game.screens.active_mut().primary_mut().trace = Some(Box::default());
        let own = game.screens.active().primary().tool_hold;
        let selected = probe.and_then(|p| {
            probe::select(
                p,
                recorded,
                game.screens.active().primary().input.pad.reading.buttons,
            )
        });
        let injected = probe.is_some() && selected.is_none();
        if !injected {
            self.events(game, recorded, true, selected)?;
        }
        let source = if injected {
            let prior_replies = probe::replace_outputs(game, input, recorded)?;
            let captured = [Raw::Captured(true)];
            let events = if matches!(
                probe,
                Some([
                    Raw::Down(crate::game::observation::Contact::Pointer(0), _),
                    ..
                ])
            ) && game.capture_request() == Some(crate::PointerCapture::Acquire)
            {
                captured.as_slice()
            } else {
                probe.unwrap_or_default()
            };
            game.replay_hands_of(0);
            for event in events {
                let combined =
                    probe::with_held(event, game.screens.active().primary().input.pad.raw);
                let press = combined.as_ref().unwrap_or(event);
                let mask = probe::pad_mask(event);
                let routes = game.pressed_by_player(|game| {
                    self.display
                        .route_recorded(game, press, self.now, true, mask)
                });
                self.routes.extend(routes?);
            }
            self.picture(game)?;
            Self::inject(game, input, prior_replies);
            "probe"
        } else if recorded.is_empty() {
            "admitted_recording"
        } else {
            "screen_events"
        };
        let handlers = game
            .screens
            .active_mut()
            .primary_mut()
            .trace
            .take()
            .expect("frame trace")
            .into_inner()
            .expect("frame trace");
        let commands = input
            .commands
            .iter()
            .map(|m| json!({"seat":m.player.seat(),"type":crate::names::presented(m.name()),"fields":m.value.read_fields(&game.session.world().authority().layers)}))
            .collect::<Vec<_>>();
        let mut replies=input.replies.iter().map(|r|{
            use crate::Data;
            json!({"seat":r.player.seat(),"offer":r.key().1.dev_read(),"choice":r.choice().read_fields(&game.session.world().authority().layers),
                "choice_key":self.routes.iter().rev().find(|row| row["disposition"]=="activated").map(|row|&row["choice_key"])})
        }).collect::<Vec<_>>();
        // While a tool holds the clock, the switch that the tick admits is the tool's, and what the
        // screen asked for moved only the game's own.
        let now = game.screens.active().primary().tool_hold;
        let tools = own.or(tool_hold).is_some();
        let asked =
            |request: &&PauseRequest| !(tools && matches!(request.ask, PauseAsk::Switch(_)));
        let moved = own.zip(now).filter(|(own, now)| own != now);
        let pause: Vec<_> = moved
            .map(|(_, on)| PauseRequest {
                player: crate::Player::FIRST,
                ask: PauseAsk::Switch(on),
            })
            .into_iter()
            .chain(input.pause.iter().filter(asked).copied())
            .map(PauseRequest::describe)
            .collect();
        game.session.world_mut().trace_next_tick();
        let tick = game.committed_tick() + 1;
        game.step_admitted(input)?;
        // A probe's own press stands instead of the one recorded.
        game.screens.active_mut().primary_mut().tool_hold =
            tool_hold.map(|on| now.filter(|_| injected).unwrap_or(on));
        if !injected {
            verify_recorded(game, tick, expected)?;
        }
        let mut trace = game.session.world_mut().take_trace();
        if probe.is_some() || !self.routes.is_empty() {
            self.match_readers(&mut trace.rows);
        }
        let waiting = game.session.world().state().offers.pending_answers();
        for (row, offered) in replies.iter_mut().zip(&input.replies) {
            row["state"] = json!(if waiting.contains(offered) {
                "waiting"
            } else {
                "immediate"
            });
        }
        let actions = changes(&trace.previous, &trace.actions);
        self.picture(game)?;
        let after = self.snapshot(game);
        Ok(json!({
            "profile_work":game.session.world().authority().profile.as_ref().map_or(0,crate::dev::Profile::work),
            "tick":tick,"digest":format!("{:016x}",game.digest()),"recorded_digest":format!("{expected:016x}"),
            "routing":{"source":source,"events":self.routes,"handlers":handlers,"commands":commands,"replies":replies,
                "pause":(!pause.is_empty()).then_some(pause),"scene":input.scene.as_ref().map(|s|crate::names::presented(s.label())),"actions":actions},
            "rules":trace.rows,"screen":{"fraction":1.0,"extent":self.extent,"changes":changes(before,&after)}
        }))
    }

    // A parameter reads an entire typed action map. Expose which of its fields
    // the selected physical contact can drive, without claiming Rust field access.
    fn match_readers(&self, rows: &mut [Value]) {
        for row in rows {
            for read in row["reads"].as_array_mut().expect("read list") {
                if read["map"].is_null() {
                    continue;
                }
                let fields = self
                    .routes
                    .iter()
                    .filter(|event| event["sampling"] == "sampled")
                    .flat_map(|event| event["bindings"].as_array().into_iter().flatten())
                    .filter(|binding| {
                        read["seat"] == 0
                            && read["map"] == binding["map"]
                            && binding["enabled"] == true
                    })
                    .filter_map(|binding| binding["field"].as_str())
                    .collect::<std::collections::BTreeSet<_>>();
                read["bound_fields"] = json!(fields);
            }
        }
    }

    fn inject(game: &mut TestGame, input: &mut TickInputs, prior_replies: usize) {
        if game.screens.active().primary().input.physical
            && (input.time_step
                || !game.session.world().state().paused_after(
                    if game.session.controls().inputs.pause.is_empty() {
                        &input.pause
                    } else {
                        &game.session.controls().inputs.pause
                    },
                ))
        {
            let first = game.first_here();
            game.session
                .controls_mut()
                .sampler
                .poll_devices(first, &game.screens.active().primary().input);
            input.frames[first.seat()] =
                game.session.controls().sampler.frames(&game.input_roster())[first.seat()];
        }
        let mut roster = game.session.world().state().players.roster.clone();
        for change in &input.roster {
            change.preview(&mut roster);
        }
        if let Some(command) = TestGame::ready_command(
            game.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut(),
            &roster,
            input,
        ) {
            input.commands.push(command);
        }
        input.replies.extend(
            game.screens
                .active_mut()
                .primary_mut()
                .submission
                .replies
                .get_mut()
                .iter()
                .skip(prior_replies)
                .cloned(),
        );
        if !game.session.controls().inputs.pause.is_empty() {
            input
                .pause
                .clone_from(&game.session.controls().inputs.pause);
        }
        if let Some(scene) = game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take()
        {
            input.scene = Some(scene.target);
        }
    }
}

impl crate::TestSetup {
    /// Trace a recorded input with this test setup's in-memory content fixtures.
    ///
    /// ```
    /// fn inspect(setup: thrum::TestSetup, run: thrum::Recording) -> thrum::Result<String> {
    ///     setup.trace_input(run, 1, None, [640, 480])
    /// }
    /// ```
    /// # Errors
    /// The game cannot replay the recording or the tick or probe is invalid.
    pub fn trace_input(
        self,
        run: Recording,
        tick: u64,
        input: Option<&str>,
        viewport: [u32; 2],
    ) -> Result<String> {
        self.game.trace_input(run, tick, input, viewport)
    }
}

fn unavailable() -> Error {
    Error::refused(
        "T0902",
        "trace",
        "no compatible recording in this session",
        "Start a solo dev session or choose a saved recording.",
    )
}

impl TestGame {
    /// Recreate the isolated playback with the *loaded* revision. No live
    /// scene, callback, device or tool subscription is handed to the replay.
    #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
    pub(in crate::game) fn inspect_input(
        &self,
        tick: u64,
        input: Option<&str>,
        viewport: [u32; 2],
    ) -> Result<Value> {
        let run = self.retained_recording(tick)?;
        let mut report = report(&self.definition, run, tick, input, viewport)?;
        if let Some(adapter) = self.tools.link().and_then(|link| link.adapter.as_ref()) {
            report["adapter"] = adapter.clone();
        }
        Ok(report)
    }

    fn trace_screen(&self) -> Option<&Screen> {
        match self.session.record().trace_session.as_ref()? {
            Session::Before(_) | Session::Frozen(Some(_)) => self.screens.get()?.trace(),
            Session::Frozen(None) => None,
            #[cfg(any(test, not(target_os = "ios")))]
            Session::Waiting(_) => None,
        }
    }

    pub(in crate::game) fn trace_paint(&self) -> Option<&thrum_ui::PaintList> {
        Some(&self.trace_screen()?.submitted.as_ref()?.list)
    }

    /// The display that laid out [Self::trace_paint].
    pub(in crate::game) fn trace_display(&self) -> Option<&Display> {
        Some(&self.trace_screen()?.display)
    }

    /// Keep a private replay stopped before the first tick. Neither the host
    /// clock nor the launcher's ordinary pause command may commit it.
    #[cfg(any(test, not(target_os = "ios")))]
    pub(in crate::game) fn park_trace(&mut self, assets: Assets) {
        if let Some(view) = self.screens.get_mut() {
            drop(view.take_trace());
        }
        self.session.record_mut().trace_session = Some(Session::Waiting(Box::new((
            self.session.take_for_trace(),
            assets,
        ))));
    }

    /// Replay to the tick before `tick`, telling the tool on request `id` the tick reached as it
    /// goes. A replay that has committed a tick goes on from there, in the viewport it began with.
    pub(in crate::game) fn prepare_trace(
        &mut self,
        id: u64,
        tick: u64,
        input: Option<&str>,
        viewport: [u32; 2],
        digests: bool,
    ) -> Result<Value> {
        let session = self
            .session
            .record_mut()
            .trace_session
            .replace(Session::Frozen(None));
        let mut computed = digests.then(|| vec![reached(self)]);
        let (replay, mut screen) = match session {
            #[cfg(any(test, not(target_os = "ios")))]
            Some(Session::Waiting(waiting)) => {
                let (replay, assets) = *waiting;
                let replay = replay.ok_or_else(|| invalid_tick(tick))?;
                (
                    replay,
                    Screen::new(&self.definition.theme(), viewport, assets)?,
                )
            }
            Some(Session::Frozen(Some(stopped))) if stopped.rest.is_some() => {
                let Stopped { rest } = *stopped;
                let mut screen = self
                    .screens
                    .active_mut()
                    .take_trace()
                    .ok_or_else(unavailable)?;
                let (admitted, replay) = rest.ok_or_else(unavailable)?;
                after_tick(self, &admitted);
                Screen::clear_requests(self);
                screen.routes.clear();
                (replay, screen)
            }
            session => {
                self.session.record_mut().trace_session = session;
                return Err(unavailable());
            }
        };
        // A recording with no commit holds one picture, the world at its root.
        if replay.only_root(tick) && input.is_none() {
            replay.check_revision(self)?;
            screen.endpoint = Some(viewport);
            screen.set_touch_metrics(self);
            screen.before(self, &[])?;
            self.screens.active_mut().put_trace(screen);
            let stopped = Stopped { rest: None };
            self.session.record_mut().trace_session =
                Some(Session::Frozen(Some(Box::new(stopped))));
            return Ok(prepared_reply(self, computed));
        }
        let mut link = self.tools.link_mut().take();
        let prepared = Prepared::new(
            self,
            replay,
            screen,
            tick,
            input,
            &mut |reached| {
                if let Some(link) = &mut link {
                    link.send(&json!({"id": id, "tick": reached, "progress": {"tick": reached, "asked": tick}}));
                    link.flush();
                }
            },
            computed.as_mut(),
        );
        *self.tools.link_mut() = link;
        let Prepared { screen, pending } = prepared?;
        self.screens.active_mut().put_trace(screen);
        self.session.record_mut().trace_session = Some(Session::Before(Box::new(pending)));
        Ok(prepared_reply(self, computed))
    }

    pub(in crate::game) fn commit_trace(&mut self) -> Result<Value> {
        let session = self
            .session
            .record_mut()
            .trace_session
            .replace(Session::Frozen(None));
        let Some(Session::Before(pending)) = session else {
            self.session.record_mut().trace_session = session;
            return Err(unavailable());
        };
        let screen = self
            .screens
            .active_mut()
            .take_trace()
            .ok_or_else(unavailable)?;
        let prepared = Prepared {
            screen,
            pending: *pending,
        };
        let (report, Finished { screen, stopped }) = prepared.finish(self)?;
        self.screens.active_mut().put_trace(screen);
        self.session.record_mut().trace_session = Some(Session::Frozen(Some(Box::new(stopped))));
        Ok(report)
    }
}
