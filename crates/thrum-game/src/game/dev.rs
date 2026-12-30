mod catalog;
pub(crate) mod hands;
#[cfg(test)]
#[cfg(thrum_play)]
mod held_tests;
pub(super) mod holds;
mod live_settings;
mod minds;
mod moments;
mod people;
mod pictures;
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
mod point;
#[cfg(not(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
)))]
mod point_nowhere;
pub(super) mod solid;
pub(crate) mod stopped;
#[cfg(all(
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(super) mod trace;
pub(crate) mod tuned;
mod world;

use super::recording::DevEdit;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};
use thrum_core::{Handle, sim::WorldRead};

use crate::__derive::BoundField as _;
use crate::TestGame;
use crate::{
    Entity, Error, Result,
    dev::{
        self, ActionEdit, Address, Connection, EntityWatch, Envelope, Group, LinkedAction, Request,
    },
    prefab::Origin,
    rule::access::Column,
    runtime::{WorldEdit, collect_entities},
    settings::Owner,
};

#[cfg(all(test, thrum_play, target_os = "macos"))]
#[test]
fn a_lost_shader_worker_is_distinct_from_a_completed_no_change() -> Result {
    use crate::{Game, Scene};
    let mut game = Game::new("In-memory shader link")
        .scene(|_: &mut Scene| {})
        .test()?;
    game.session.services_mut().hosted = true;
    *game.tools.link_mut() = Some(Box::new(Connection::new(thrum_link::Link::in_page())));
    for (id, completes) in [(12, true), (13, false), (14, true)] {
        assert!(matches!(
            game.dev_request(id, Request::ReloadEngineShaders)?,
            Reply::Defer
        ));
        assert!(game.dev_request(99, Request::ReloadEngineShaders).is_err());
        let link = game.tools.link_mut().as_mut().unwrap();
        assert!(link.waits_for_a_frame());
        let worker = link.start_engine_reload().unwrap();
        assert!(link.start_engine_reload().is_none());
        assert!(!link.waits_for_a_frame());
        assert!(link.engine_worker_busy());
        game.answer_engine_shaders();
        assert_eq!(
            game.tools.link_mut().as_mut().unwrap().take_test_reply(),
            ""
        );
        if completes {
            worker.send(None).unwrap();
        }
        drop(worker);
        game.answer_engine_shaders();
        game.answer_engine_shaders();
        let body = game.tools.link_mut().as_mut().unwrap().take_test_reply();
        let answer: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["id"], id);
        assert_eq!(answer["tick"], game.committed_tick());
        if completes {
            assert_eq!(answer["result"], Value::Null);
            assert!(answer.get("error").is_none());
        } else {
            assert!(
                answer["error_code"].is_string(),
                "a lost worker must not be a successful no-op: {answer}"
            );
        }
    }
    Ok(())
}

const MAX_PENDING_ACTIONS: usize = 1024;
/// The most ticks one request runs.
const MOST_TICKS: u32 = 120;

#[cfg(feature = "multiplayer")]
pub(super) use super::session::network::{Access, MatchNetworkState};

enum Reply {
    Now(Value),
    /// The host, or a later picture, answers.
    Defer,
}

impl LinkedAction {
    fn eligible(&self, screen: &crate::frame::input::ScreenInput) -> bool {
        self.epoch.is_some() && self.epoch == screen.binding_epoch(self.context)
    }
}

impl TestGame {
    pub(super) fn set_link(&mut self, link: Option<Box<Connection>>) {
        *self.tools.link_mut() = link;
        #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
        if let Some(link) = self.tools.link_mut() {
            link.observe(self.session.diagnostics());
        }
    }
}

impl TestGame {
    /// Connect a windowless development game to the tool's loopback address.
    ///
    /// ```
    /// # use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// let _result = game.__dev_connect("127.0.0.1:5555".parse().unwrap());
    /// ```
    ///
    /// # Errors
    /// The address is not on loopback or the tool cannot be reached.
    #[doc(hidden)]
    pub fn __dev_connect(&mut self, address: std::net::SocketAddr) -> Result {
        let address = Address::loopback(address)?;
        // Standalone checked dev fixtures can connect without the hosted launcher.
        if self.definition.rules_digest().is_some()
            && self.session.record().recording.is_none()
            && (self.committed_tick() == 0
                || self.session.record().initial_image.is_some()
                    && self.session.record().initial_digest == Some(self.digest()))
            && !self.session.replaying()
            && !self.session.replay_finished()
        {
            self.retain_inputs()?;
        }
        self.set_link(Some(Box::new(
            Connection::open(address)
                .map_err(|error| Error::invalid("dev link", error.to_string()))?,
        )));
        self.session.world_mut().stop_profiling();
        Ok(())
    }

    /// Service available requests between ticks. Returns whether the tool is still attached.
    ///
    /// ```
    /// # use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(!game.__dev_pump());
    /// ```
    #[doc(hidden)]
    pub fn __dev_pump(&mut self) -> bool {
        self.say_stopped();
        let Some(link) = self.tools.link_mut() else {
            return false;
        };
        self.screens
            .active_mut()
            .primary_mut()
            .left_out
            .get_or_insert_default();
        for Envelope { id, request } in link.receive() {
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            {
                self.screens.active_mut().primary_mut().activity.redraw = true;
            }
            if let Request::Picture {
                step,
                show,
                fresh,
                starts,
                size,
            } = &request
                && self.ask_picture(dev::PictureAsk {
                    id,
                    step: *step,
                    show: dev::Layers::of(show),
                    fresh: *fresh,
                    starts: *starts,
                    size: *size,
                })
            {
                continue;
            }
            if let Request::CodeReload { library, pass } = request {
                #[cfg(not(all(thrum_play, target_os = "macos")))]
                drop((library, pass));
                #[cfg(all(thrum_play, target_os = "macos"))]
                if self.session.services().hosted
                    && let Some(link) = self.tools.link_mut()
                    && link.pending_code_reload.is_none()
                {
                    link.pending_code_reload = Some(dev::PendingCodeReload { id, library, pass });
                    continue;
                }
                let error = Error::invalid(
                    "code reload",
                    "in-place code reload requires a running native host with no other reload in flight",
                );
                let response = stopped::refusal(id, self.session.world().tick(), &error);
                self.tools
                    .link_mut()
                    .as_mut()
                    .expect("attached tool")
                    .send(&response);
                continue;
            }
            let response = match self.dev_request(id, request) {
                Ok(Reply::Now(result)) => {
                    json!({"id": id, "tick": self.session.world().tick(), "result": result})
                }
                Ok(Reply::Defer) => continue,
                Err(error) => stopped::refusal(id, self.session.world().tick(), &error),
            };
            self.tools
                .link_mut()
                .as_mut()
                .expect("attached tool")
                .send(&response);
        }
        #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
        self.answer_engine_shaders();
        let link = self.tools.link_mut().as_mut().expect("attached tool");
        link.flush();
        if link.closed() {
            let link = self.tools.link_mut().take().expect("attached tool");
            self.screens.active_mut().restore_tool_hold(None);
            self.hold_carried(false);
            for hold in link.actions {
                if hold.epoch.is_some()
                    && self
                        .session
                        .world()
                        .state()
                        .players
                        .roster
                        .get(hold.player)
                        .is_some()
                {
                    self.session
                        .controls_mut()
                        .sampler
                        .neutralize_dev_control(&hold, None)
                        .expect("validated dev action");
                }
            }
            self.session.world_mut().stop_profiling();
            return false;
        }
        true
    }

    /// Answer a request that was left for the host.
    pub(super) fn dev_answer(&mut self, id: u64, result: Result<Value>) {
        let tick = self.session.world().tick();
        if let Some(link) = self.tools.link_mut() {
            link.send(&match result {
                Ok(result) => json!({"id": id, "tick": tick, "result": result}),
                Err(error) => stopped::refusal(id, tick, &error),
            });
            link.flush();
        }
    }

    /// Say that the host still works on a request, and on which part of it.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(super) fn dev_say(&mut self, id: u64, part: &str) {
        let tick = self.session.world().tick();
        if let Some(link) = self.tools.link_mut() {
            link.send(&json!({"id": id, "progress": {"tick": tick, "part": part}}));
            link.flush();
        }
    }

    /// Take the size that the pictures have from now on. The host makes the target anew for it.
    fn size_pictures(&mut self, size: Option<[u32; 2]>) -> Result {
        const LONGEST: u32 = 4096;
        let Some(size) = size else {
            return Ok(());
        };
        if !size.iter().all(|pixels| (16..=LONGEST).contains(pixels)) {
            return Err(Error::invalid(
                "picture",
                format!("size is [width, height], each from 16 to {LONGEST} pixels"),
            ));
        }
        let link = self.tools.link_mut().as_mut();
        if link.is_some_and(|link| link.take_size(size)) {
            return Ok(());
        }
        Err(Error::invalid(
            "picture",
            "this game has a window or a page, whose size its pictures have. Start it offscreen to choose one",
        ))
    }

    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(clippy::unused_self, reason = "a match alone has somebody else to ask")
    )]
    pub(super) fn check_picture_steps(&self, step: u32) -> Result {
        if step == 0 {
            return Ok(());
        }
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            return Err(Error::invalid(
                "dev picture",
                "a picture can step ticks only in a solo game",
            ));
        }
        if step > MOST_TICKS {
            return Err(Error::invalid(
                "dev picture",
                format!("a picture steps at most {MOST_TICKS} ticks"),
            ));
        }
        Ok(())
    }

    /// Run the ticks an outstanding picture asked for, once its capture is armed, so the
    /// captured submission is the one whose host call committed them.
    #[cfg(thrum_play)]
    pub(super) fn run_picture_steps(&mut self, armed: Option<u64>) -> Result {
        let Some(link) = self.tools.link_mut() else {
            return Ok(());
        };
        if link.walking && link.picture.is_some() {
            link.picture_steps -= 1;
            link.walking = link.picture_steps > 0;
            return self.dev_step(1);
        }
        if link.picture_steps == 0 || link.picture.is_none() || link.picture != armed {
            return Ok(());
        }
        let steps = std::mem::take(&mut link.picture_steps);
        self.dev_step(steps)
    }

    /// Run the ticks a picture asked for before it is drawn at all, for one that shows what the ticks
    /// leave the walkers with in mind.
    #[cfg(thrum_play)]
    pub(super) fn step_for_minds(&mut self) -> Result {
        let link = self
            .tools
            .link_mut()
            .as_mut()
            .filter(|link| link.picture.is_some());
        let steps = link.map_or(0, |link| std::mem::take(&mut link.picture_steps));
        self.dev_step(steps)
    }

    /// What there is in a game to draw over it, whether or not anybody asks.
    pub(super) fn layers(&self) -> dev::Layers {
        let has = |id: std::any::TypeId| {
            let mut columns = self.definition.program().columns.iter();
            self.is_3d() && columns.any(|column| column.type_id == id)
        };
        let walks = has(std::any::TypeId::of::<crate::Walker3d>());
        dev::Layers {
            minds: walks || has(std::any::TypeId::of::<crate::Senses3d>()),
            physics: has(std::any::TypeId::of::<crate::Body3d>()),
            // A level can be all that a game has, and a rule can make it at any time.
            solid: true,
        }
    }

    /// Draw these over every picture from now on.
    fn dev_show(&mut self, wanted: dev::Layers) -> Result<Reply> {
        self.check_layers(wanted)?;
        self.tools
            .link_mut()
            .as_mut()
            .expect("attached tool")
            .always_shows = wanted;
        Ok(Reply::Now(json!({})))
    }

    /// Refuse to draw what the game has nothing of.
    pub(super) fn check_layers(&self, wanted: dev::Layers) -> Result {
        let has = self.layers();
        if wanted.minds && !has.minds {
            let why = "minds draws what a 3D game's Walker3d and Senses3d have in mind, and no rule of this game has either";
            return Err(Error::invalid("show", why));
        }
        if wanted.physics && !has.physics {
            let why = "physics draws what holds the bodies of a 3D game, and no rule of this game has a Body3d";
            return Err(Error::invalid("show", why));
        }
        Ok(())
    }

    /// Take the rule times of the ticks committed since the last take, when an agent asked
    /// for frame costs. The host takes them once per frame for the picture that frame serves.
    ///
    /// ```
    /// # use thrum::{Game, Scene};
    /// let game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.__dev_cost_call().is_none());
    /// ```
    #[doc(hidden)]
    #[must_use]
    pub fn __dev_cost_call(&self) -> Option<dev::costs::Call> {
        let link = self.tools.link()?;
        if !link.costs.armed() {
            return None;
        }
        let profile = self.session.world().authority().profile.as_ref()?;
        let (ticks, ran) = profile.take_call();
        Some(self.definition.program().call_costs(ticks, &ran))
    }

    fn sync_profile_activity(&mut self) {
        let wanted = self
            .tools
            .link()
            .is_some_and(|link| !link.profiles.is_empty() || link.costs.armed());
        self.session.world_mut().time_rules(wanted);
    }

    fn dev_frame_costs(&mut self, asked: dev::CostsAsked) -> Result<Value> {
        let gpu = asked.gpu.unwrap_or(true);
        let link = self.tools.link_mut().as_mut().expect("attached tool");
        match asked.operation {
            dev::CostOperation::Start => {
                link.costs.arm(gpu);
                if let Some(profile) = &self.session.world().authority().profile {
                    // Rule time before this request belongs to no picture taken with costs.
                    drop(profile.take_call());
                }
                self.sync_profile_activity();
                Ok(json!({"armed": true, "gpu": gpu, "retained": dev::costs::RETAINED}))
            }
            dev::CostOperation::Stop => {
                link.costs.disarm();
                self.sync_profile_activity();
                Ok(json!({"armed": false}))
            }
            dev::CostOperation::Late => Ok(link.late.told(asked.all, asked.tick)),
            dev::CostOperation::Read => {
                let (Some(session), Some(submission)) = (asked.session, asked.submission) else {
                    return Err(Error::invalid(
                        "frame costs",
                        "name the session and submission of a picture taken after starting frame costs",
                    ));
                };
                let started = dev::Instant::now();
                let mut report = link
                    .costs
                    .report(session, submission)
                    .map_err(|error| Error::invalid("frame costs", error.to_string()))?;
                report["observer"]["report_ns"] = u64::try_from(started.elapsed().as_nanos())
                    .unwrap_or(u64::MAX)
                    .into();
                if !asked.all {
                    dev::costs::shorten(&mut report);
                }
                Ok(report)
            }
        }
    }

    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn publish_dev_picture(&mut self, id: u64, mut result: Result<Value>) {
        // A game that waits at a failure still draws. Whoever looks at that learns why nothing moves.
        if let (Ok(result), Some(stopped)) = (&mut result, self.stopped()) {
            result["stopped"] = stopped.told["error"].clone();
        }
        let tick = self.screens.active().published().current().page.id().tick;
        if let Some(link) = self.tools.link_mut()
            && link.picture == Some(id)
        {
            link.picture = None;
            if let Ok(result) = &result
                && let (Some(submission), Some(device_generation), Some(tick)) = (
                    result["submission"].as_u64(),
                    result["device_generation"].as_u64(),
                    result["newer_tick"].as_u64(),
                )
            {
                link.pictured = Some(tick);
                link.costs.pictured(
                    id,
                    submission,
                    dev::costs::Pictured {
                        device_generation,
                        tick,
                    },
                );
            }
            let response = match result {
                Ok(result) => json!({"id": id, "tick": result["newer_tick"], "result": result}),
                Err(error) => stopped::refusal(id, tick, &error),
            };
            link.send(&response);
            link.flush();
            self.begin_pictures();
        }
    }

    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(super) fn dev_open_tools(&mut self) {
        if let Some(link) = self.tools.link_mut() {
            link.send(&json!({"event": "open_tools"}));
        }
    }

    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn publish_dev_frame(&mut self, sample: &thrum_render::runtime::FrameSample) {
        let Some(link) = self.tools.link_mut() else {
            return;
        };
        let rows = thrum_app::profile::completed_pass_rows(sample);
        let frame =
            json!({"tick": sample.tick, "submission": sample.submission_order, "rows": rows});
        let profiles: Vec<_> = link.profiles.iter().copied().collect();
        for id in profiles {
            link.send(&json!({"id": id, "event": "frame", "tick": sample.tick, "result": { "frame": frame }}));
        }
        link.flush();
    }

    pub(super) fn publish_dev_tick(&mut self) {
        let Some(link) = self.tools.link() else {
            return;
        };
        if link.watches.is_empty() && link.profiles.is_empty() {
            return;
        }
        let tick = self.session.world().tick();
        let world = self.session.world().read();
        let mut messages: Vec<_> = link.watches.iter().map(|(id, watch)| {
            let result = world.handle(watch.entity.stable()).map_or(Ok(Value::Null), |handle| {
                self.dev_entity_read(&world, handle, watch.entity, &watch.components, &watch.field)
            });
            match result {
                Ok(result) => json!({"id": id, "event": "entity", "tick": tick, "result": result}),
                Err(error) => json!({"id": id, "event": "entity", "tick": tick, "error": error.to_string(), "error_code": error.code()}),
            }
        }).collect();

        if !link.profiles.is_empty() {
            let profile = self
                .session
                .world()
                .authority()
                .profile
                .as_ref()
                .expect("active profile");
            let program = self.definition.program();
            let (prefabs, _) = self.dev_prefab_counts(Some(profile));
            let rules = program.profile_rows(self.session.world().state().stage.scene, profile);
            let result = json!({"rules": rules, "prefabs": prefabs});
            messages.extend(
                link.profiles.iter().map(
                    |id| json!({"id": id, "event": "profile", "tick": tick, "result": result}),
                ),
            );
        }
        let link = self.tools.link_mut().as_mut().expect("attached tool");
        for message in messages {
            link.send(&message);
        }
        link.flush();
    }

    pub(super) fn sample_dev_actions(&mut self, poll: bool) -> Result {
        self.hold_again();
        let Some(link) = self.tools.link_mut().as_deref_mut() else {
            if poll {
                self.poll_devices();
            }
            return Ok(());
        };
        let (world, controls) = self.session.tool_controls();
        let first = self.screens.active().primary().seats.seating.people()[0].player;
        let screen = &self.screens.active().primary().input;
        let roster = &world.state().players.roster;
        link.actions.retain_mut(|hold| {
            if roster.get(hold.player).is_none() {
                return false;
            }
            // Sample idle when a context goes away, even without physical
            // device polling. Keys and axes need a release to re-arm.
            if hold.epoch.is_some() && !hold.eligible(screen) && !hold.action.edit.holds_still() {
                controls
                    .sampler
                    .neutralize_dev_control(hold, None)
                    .expect("validated dev action");
                hold.epoch = None;
            }
            true
        });
        if poll {
            if screen.speaks() {
                controls.sampler.poll_devices(first, screen);
            }
            for friend in &screen.friends {
                if friend.input.speaks() {
                    controls.sampler.poll_devices(friend.player, &friend.input);
                }
            }
        }
        if world.state().paused_after(&controls.inputs.pause) && !controls.inputs.time_step {
            return Ok(());
        }
        let sampled = |player| {
            let hands = screen.hands_of(first, player);
            hands
                .filter(|hands| poll && hands.speaks())
                .map(|device| -> &dyn crate::input::device::DeviceSource { device })
        };
        for index in (0..link.actions.len()).rev() {
            if link.actions[index].action.ticks == Some(0) {
                let hold = link.actions.swap_remove(index);
                if hold.eligible(screen) || hold.action.edit.holds_still() {
                    controls
                        .sampler
                        .neutralize_dev_control(&hold, sampled(hold.player))?;
                }
            }
        }
        for hold in &mut link.actions {
            if hold.action.edit.places_look() {
                // Like the captured mouse, retain the last angle but only
                // offer it when the screen can sample this context again.
                hold.epoch = screen.binding_epoch(hold.context);
            }
            if hold.eligible(screen) || hold.action.edit.holds_still() {
                controls
                    .sampler
                    .dev_control(hold.player, &hold.action, None)?;
            }
        }
        for mut pending in link.pending_actions.drain(..) {
            if roster.get(pending.player).is_none() {
                continue;
            }
            let previous = link.actions.iter().position(|hold| {
                hold.player == pending.player && pending.action.same_control(&hold.action)
            });
            let eligible = pending.eligible(screen);
            if matches!(pending.action.edit, ActionEdit::Release) {
                if let Some(index) = previous {
                    let hold = link.actions.swap_remove(index);
                    if hold.eligible(screen) || hold.action.edit.holds_still() {
                        controls
                            .sampler
                            .neutralize_dev_control(&hold, sampled(hold.player))?;
                    }
                } else if eligible {
                    // A release can follow a one-sample press in the same
                    // batch without a persistent hold. Keep its edge, not its down.
                    let sampled = sampled(pending.player);
                    controls
                        .sampler
                        .dev_control(pending.player, &pending.action, sampled)?;
                }
                continue;
            }
            match pending.action.edit {
                ActionEdit::Press => {
                    let blocked =
                        previous.is_some_and(|index| !link.actions[index].eligible(screen));
                    if eligible && !blocked {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                    continue;
                }
                ActionEdit::Hold { .. } if previous.is_some() => {
                    let hold = &mut link.actions[previous.expect("existing hold")];
                    if eligible && hold.eligible(screen) && pending.action.ticks.is_some() {
                        hold.action.ticks = pending.action.ticks;
                    }
                    continue;
                }
                ActionEdit::Hold { .. } if eligible => {
                    pending.action.edit = ActionEdit::Hold { edge: true };
                    controls
                        .sampler
                        .dev_control(pending.player, &pending.action, None)?;
                    pending.action.edit = ActionEdit::Hold { edge: false };
                }
                ActionEdit::Heading { .. } | ActionEdit::Aim { .. } | ActionEdit::Zoom { .. } => {
                    if pending.epoch.is_none() {
                        continue;
                    }
                    // A turn made in context updates the device angle even
                    // if the next sample is in a different context.
                    pending.epoch = screen.binding_epoch(pending.context);
                    if pending.epoch.is_some() {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                    if let Some(index) = previous {
                        link.actions[index] = pending;
                    } else {
                        link.actions.push(pending);
                    }
                    continue;
                }
                ActionEdit::Steer { .. } => {
                    if let Some(index) = previous {
                        let hold = &mut link.actions[index];
                        if !hold.eligible(screen) {
                            continue;
                        }
                        if hold.action.edit == pending.action.edit {
                            if eligible && pending.action.ticks.is_some() {
                                hold.action.ticks = pending.action.ticks;
                            }
                            continue;
                        }
                        if !eligible {
                            controls
                                .sampler
                                .neutralize_dev_control(hold, sampled(hold.player))?;
                        }
                        link.actions.swap_remove(index);
                    }
                    if eligible {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                }
                ActionEdit::Hold { .. } => {}
                ActionEdit::Release => unreachable!("neutral action already handled"),
            }
            if !eligible {
                pending.epoch = None;
            }
            link.actions.push(pending);
        }
        Ok(())
    }

    /// Where a linked tool steered a player's look, if it did.
    pub(super) fn linked_look(
        &self,
        player: crate::Player,
        map: &str,
        field: &str,
    ) -> Option<crate::Aim> {
        let link = self.tools.link()?;
        let map = crate::names::presented(map);
        link.actions
            .iter()
            .filter(|hold| {
                hold.player == player
                    && (hold.eligible(&self.screens.active().primary().input)
                        || hold.action.edit.holds_still())
            })
            .find(|hold| hold.action.map == map && hold.action.field == field)
            .and_then(|hold| match hold.action.edit {
                ActionEdit::Heading { angle } => crate::Heading::of(angle).as_aim(),
                ActionEdit::Aim { aim } => Some(aim),
                _ => None,
            })
    }

    pub(super) fn count_dev_action_tick(&mut self) {
        if let Some(link) = self.tools.link_mut() {
            for action in &mut link.actions {
                if action.eligible(&self.screens.active().primary().input)
                    && let Some(left) = &mut action.action.ticks
                {
                    *left = left.saturating_sub(1);
                }
            }
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn fail_match_dev_replies(
        &mut self,
        settings: Vec<(u64, Result)>,
        edits: Vec<(u64, Result)>,
        error: &Error,
    ) {
        let refused =
            |(id, _): (u64, Result)| (id, Err(Error::invalid("dev edit", error.to_string())));
        self.send_match_dev_replies(
            settings.into_iter().map(refused).collect(),
            edits.into_iter().map(refused).collect(),
        );
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn send_match_dev_replies(
        &mut self,
        setting_replies: Vec<(u64, Result)>,
        edit_replies: Vec<(u64, Result)>,
    ) {
        for (id, outcome) in setting_replies {
            self.finish_setting(id, outcome);
        }
        for (id, outcome) in edit_replies {
            self.dev_answer(id, outcome.map(|()| Value::Null));
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn clear_match_dev_state(&mut self, abandoned: Vec<u64>) {
        self.session.network_mut().match_network = MatchNetworkState::default();
        self.refuse_match_inputs(abandoned, "left the match before the change committed");
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn refuse_match_inputs(&mut self, abandoned: Vec<u64>, reason: &'static str) {
        let tick = self.session.world().tick();
        if let Some(link) = self.tools.link_mut()
            && !abandoned.is_empty()
        {
            let err = Error::invalid("dev match", reason);
            for id in abandoned {
                let _key = link.edits.take(id);
                link.send(&stopped::refusal(id, tick, &err));
            }
            link.flush();
        }
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    fn dev_reload_content(&mut self, id: u64) -> Result<Reply> {
        if self.session.services().hosted
            && let Some(link) = self.tools.link_mut()
            && link.pending_content.is_none()
        {
            link.pending_content = Some(id);
            Ok(Reply::Defer)
        } else {
            Err(Error::invalid(
                "content",
                "a data reload requires an attached solo game and no pending reload",
            ))
        }
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    fn dev_reload_shader(&mut self, id: u64, shaders: BTreeMap<String, String>) -> Result<Reply> {
        if self.session.services().hosted
            && let Some(link) = self.tools.link_mut()
            && link.pending_shader.is_none()
        {
            link.pending_shader = Some((id, shaders));
            Ok(Reply::Defer)
        } else {
            Err(Error::invalid(
                "shader reload",
                "reload requires a running renderer with an available request slot",
            ))
        }
    }

    /// Ask the render owner to compile its saved engine shaders while the game keeps running.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    fn dev_reload_engine_shaders(&mut self, id: u64) -> Result<Reply> {
        if self.session.services().hosted
            && let Some(link) = self.tools.link_mut()
            && link.queue_engine_reload(id)
        {
            Ok(Reply::Defer)
        } else {
            Err(Error::invalid(
                "engine shaders",
                "reload requires a running renderer with an available request slot",
            ))
        }
    }

    /// Answer a finished [`Self::dev_reload_engine_shaders`]. The next frame draws the result.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    fn answer_engine_shaders(&mut self) {
        let tick = self.session.world().tick();
        let Some(link) = self.tools.link_mut() else {
            return;
        };
        let Some((id, outcome)) = link.take_engine_reply() else {
            return;
        };
        let mut response = json!({"id": id, "tick": tick, "result": Value::Null});
        match outcome {
            dev::EngineReply::Unchanged => {}
            dev::EngineReply::Interrupted => {
                let refused = Error::invalid(
                    "engine shaders",
                    "the shader worker stopped before reporting an outcome",
                );
                response = stopped::refusal(id, tick, &refused);
            }
            dev::EngineReply::Reloaded(reloaded) => {
                response["result"] =
                    json!({"files": reloaded.files, "outcome": reloaded.to_string()});
            }
            dev::EngineReply::Refused(error) => {
                let refused = Error::invalid("engine shaders", error.to_string());
                response = stopped::refusal(id, tick, &refused);
                if let Some((file, line, column)) = error.place() {
                    response["place"] = json!({"file": file, "line": line, "column": column});
                }
            }
        }
        link.send(&response);
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    fn dev_reload_effects(&mut self, effects: BTreeMap<String, Value>) -> Result<Reply> {
        let mut parsed = BTreeMap::new();
        for (name, value) in effects {
            let spec: crate::frame::particle::EffectSpec = serde_json::from_value(value)
                .map_err(|error| Error::invalid(&name, error.to_string()))?;
            parsed.insert(crate::data::schema_id(&name, &[]), spec);
        }
        self.install_effects(parsed);
        Ok(Reply::Now(json!({"reloaded": true})))
    }

    fn dev_take_reload_handoff(&mut self) -> Result<Reply> {
        let handoff = self.take_code_handoff()?;
        let raw = serde_json::to_string(&handoff)
            .map_err(|error| Error::invalid("code reload", error.to_string()))?;
        Ok(Reply::Now(
            json!({"handoff":raw,"paused":self.session.world().authority().state.paused(),
                "digest":format!("{:016x}", self.digest()),"seed":self.session.world().authority().state.random.seed}),
        ))
    }

    /// Begin one of the attached tool's watches, under the ID of the request that asked for it.
    fn watch(&mut self, of: impl FnOnce(&mut Connection) -> &mut BTreeSet<u64>, id: u64) -> Reply {
        of(self.tools.link_mut().as_mut().expect("attached tool")).insert(id);
        self.sync_profile_activity();
        Reply::Now(Value::Null)
    }

    fn dev_request(&mut self, id: u64, request: Request) -> Result<Reply> {
        match request {
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            Request::ReloadContent => self.dev_reload_content(id),
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            Request::ReloadShader { shaders } => self.dev_reload_shader(id, shaders),
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            Request::ReloadEffects { effects } => self.dev_reload_effects(effects),
            #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
            Request::ReloadEngineShaders => self.dev_reload_engine_shaders(id),
            Request::Picture { .. } => Err(Error::invalid(
                "dev picture",
                "a picture needs a running renderer, and at most 64 of them wait",
            )),
            Request::Pixel(pointed) => self.ask_pixel(id, &pointed),
            Request::WatchPointing => self.watch_pointing(id),
            Request::FrameCosts(asked) => self.dev_frame_costs(asked).map(Reply::Now),
            #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            Request::TraceInspect {
                tick,
                input,
                viewport,
            } => self
                .inspect_input(tick, input.as_deref(), viewport)
                .map(Reply::Now),
            #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            Request::TraceRange { tick, ticks } => self.inspect_range(tick, ticks).map(Reply::Now),
            #[cfg(feature = "dev")]
            Request::TraceRecording { tick, offset, from } => {
                self.recording_fragment(tick, offset, from).map(Reply::Now)
            }
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            Request::TracePrepare {
                tick,
                input,
                viewport,
                digests,
            } => self
                .prepare_trace(id, tick, input.as_deref(), viewport, digests)
                .map(Reply::Now),
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            Request::TraceCommit => self.commit_trace().map(Reply::Now),
            Request::Moment { tick, seconds } => {
                self.moment(tick, seconds.unwrap_or(30)).map(Reply::Now)
            }
            Request::Go { tick } => self.dev_go(id, tick),
            Request::TakeOver => self.take_over().map(Reply::Now),
            Request::Say { text } => Ok(Reply::Now(self.tell_person(text))),
            Request::TakeReloadHandoff => self.dev_take_reload_handoff(),
            Request::CodeReload { .. } => Err(Error::invalid(
                "code reload",
                "in-place code reload requires a running native host",
            )),
            Request::Status => Ok(Reply::Now(self.dev_status_value())),
            Request::Show { show } => self.dev_show(dev::Layers::of(&show)),
            Request::Entities {
                group,
                has,
                components,
                limit,
            } => self
                .dev_entities(group, has.as_deref(), &components, limit)
                .map(Reply::Now),
            Request::Entity {
                entity,
                components,
                field,
            } => self
                .dev_named_entity(&entity, &components, &field)
                .map(Reply::Now),
            Request::Minds { entity } => self.dev_minds(entity.as_deref()).map(Reply::Now),
            Request::Figure { entity, worst } => {
                self.dev_figure(entity.as_deref(), worst).map(Reply::Now)
            }
            #[cfg(all(feature = "sound", thrum_play))]
            Request::Listen {
                seconds,
                ticks,
                only,
            } => self.dev_listen(seconds, ticks, only).map(Reply::Now),
            #[cfg(all(feature = "sound", thrum_play))]
            Request::ListenTo { sound } => self.dev_listen_to(&sound).map(Reply::Now),
            Request::WatchMinds => Ok(self.watch(|link| &mut link.minds, id)),
            Request::Resource { name, field } => self
                .session
                .world()
                .state()
                .dev_resource(&name)?
                .0
                .read_field(&field, &self.session.world().authority().layers)
                .map(Reply::Now),
            Request::Census => {
                let (prefabs, unassigned) = self.dev_prefab_counts(None);
                Ok(Reply::Now(
                    json!({"prefabs": prefabs, "unassigned": unassigned}),
                ))
            }
            Request::World => self.dev_world().map(Reply::Now),
            Request::Catalog => self.dev_catalog().map(Reply::Now),
            Request::RuleOrder => Ok(Reply::Now(
                json!({"rules":self.definition.program().rule_schedule()}),
            )),
            Request::Settings => self.live_controls().map(Reply::Now),
            Request::WatchEntity {
                entity,
                components,
                field,
            } => self.watch_entity(id, &entity, components, field),
            Request::WatchProfile => Ok(self.watch(|link| &mut link.profiles, id)),
            Request::Stop { subscription } => {
                let link = self.tools.link_mut().as_mut().expect("attached tool");
                link.watches.remove(&subscription);
                link.profiles.remove(&subscription);
                link.minds.remove(&subscription);
                self.unwatch_pointing(subscription);
                self.sync_profile_activity();
                Ok(Reply::Now(Value::Null))
            }
            Request::SetComponent {
                entity,
                name,
                field,
                value,
            } => self.dev_admit_request(
                id,
                DevEdit::Component {
                    entity,
                    name,
                    field,
                    value,
                },
            ),
            Request::SetResource { name, field, value } => {
                self.dev_admit_request(id, DevEdit::Resource { name, field, value })
            }
            Request::Spawn { prefab } => self.dev_admit_request(id, DevEdit::Spawn { prefab }),
            Request::Despawn { entity } => self.dev_admit_request(id, DevEdit::Despawn { entity }),
            Request::SetSetting { edit } => self.live_edit(id, edit),
            Request::SceneValues => self.dev_scene_values().map(Reply::Now),
            Request::SetSceneValue(set) => self.dev_set_scene_value(set).map(Reply::Now),
            Request::Made { entity } => self.dev_made(entity.as_deref()).map(Reply::Now),
            Request::Screen { hand } => {
                Ok(self.ask_hands(id, hand)?.map_or(Reply::Defer, Reply::Now))
            }
            Request::Input { action } => self.queue_dev_action(action).map(Reply::Now),
            Request::Pause => self
                .again(Self::dev_pause)
                .map(|()| Reply::Now(Value::Null)),
            Request::Resume => self
                .again(Self::dev_resume)
                .map(|()| Reply::Now(Value::Null)),
            Request::Mark => self.dev_mark().map(Reply::Now),
            Request::Rewind { mark } => self
                .again(|game| game.dev_rewind(mark.as_deref()))
                .map(Reply::Now),
            Request::Step { ticks } => self
                .again(|game| game.dev_step(ticks))
                .map(|()| Reply::Now(Value::Null)),
            Request::Network => self.dev_network_snapshot().map(Reply::Now),
            Request::SetNetwork {
                delay_ms,
                jitter_ms,
                loss_ppm,
                seat,
            } => self
                .dev_set_network(delay_ms, jitter_ms, loss_ppm, seat)
                .map(Reply::Now),
        }
    }

    fn watch_entity(
        &mut self,
        id: u64,
        entity: &str,
        components: Vec<String>,
        field: Vec<String>,
    ) -> Result<Reply> {
        let (entity, handle) = self.dev_entity(entity)?;
        if field.is_empty() {
            self.dev_entity_columns(&components)?;
        } else {
            self.dev_entity_read(
                &self.session.world().read(),
                handle,
                entity,
                &components,
                &field,
            )?;
        }
        let watch = EntityWatch {
            entity,
            components,
            field,
        };
        let link = self.tools.link_mut().as_mut().expect("attached tool");
        link.watches.insert(id, watch);
        Ok(Reply::Now(Value::Null))
    }

    /// One entity's values, and what else it has when no field was named.
    fn dev_named_entity(
        &self,
        entity: &str,
        components: &[String],
        field: &[String],
    ) -> Result<Value> {
        let (entity, handle) = self.dev_entity(entity)?;
        let world = self.session.world().read();
        let mut read = self.dev_entity_read(&world, handle, entity, components, field)?;
        if field.is_empty() {
            read["has"] = self.dev_components(&world, handle);
        }
        Ok(read)
    }

    fn dev_pause(&mut self) -> Result {
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            self.check_match_pause_authority()?;
            if !self.session.world().state().paused() {
                self.pause();
            }
            return Ok(());
        }
        if self.hold_carried(true) {
            return Ok(());
        }
        self.session
            .controls_mut()
            .inputs
            .pause
            .retain(|request| request.ask != crate::runtime::PauseAsk::Switch(false));
        if self.screens.active().tool_hold().is_none() {
            let switch = self.session.world().state().pause.as_ref();
            self.screens
                .active_mut()
                .restore_tool_hold(Some(switch.is_some_and(|pause| pause.by.is_some())));
        }
        self.keep_tool_hold()
    }

    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            clippy::unnecessary_wraps,
            reason = "in a match not everybody may resume"
        )
    )]
    pub(super) fn dev_resume(&mut self) -> Result {
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            self.check_match_pause_authority()?;
            if self.session.world().state().paused() {
                self.unpause();
            }
            return Ok(());
        }
        if self.hold_carried(false) {
            return Ok(());
        }
        // A game that paused itself under the tool's hold stays as a player would find it.
        if self.screens.active_mut().release_tool_hold() != Some(true)
            && self.session.world().state().paused()
        {
            self.unpause();
        }
        Ok(())
    }

    pub(super) fn dev_step(&mut self, ticks: u32) -> Result {
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            return Err(Error::invalid(
                "dev step",
                "stepping ticks is not supported in a match",
            ));
        }
        if ticks > MOST_TICKS {
            return Err(Error::invalid(
                "dev step",
                format!("step at most {MOST_TICKS} ticks at a time"),
            ));
        }
        if self.session.replay_finished() {
            return Ok(());
        }
        // The clock and a tool must consume the same stream. A large
        // request stops at the last recorded tick, before any live input.
        if self.session.replaying() {
            for _ in 0..ticks {
                self.replay_commit()?;
                if !self.session.replaying() {
                    break;
                }
            }
            return Ok(());
        }
        for _ in 0..ticks {
            if self.is_carrying() {
                // The recorded turn says how each of its ticks was stepped.
                self.step()?;
                continue;
            }
            self.go_on_from_the_end()?;
            self.session.controls_mut().inputs.time_step = self.session.world().state().paused()
                && self.session.controls().inputs.pause.is_empty();
            self.step()?;
            self.keep_tool_hold()?;
        }
        Ok(())
    }

    /// Hold the clock with a pause, as any other tool does, where a recorded turn ended. Standing
    /// there took no tick. Playing on does.
    fn go_on_from_the_end(&mut self) -> Result {
        if self.stands_at_the_end() {
            self.dev_pause()?;
        }
        Ok(())
    }

    #[cfg(all(target_os = "macos", thrum_play, feature = "multiplayer"))]
    pub(crate) fn in_match(&self) -> bool {
        !matches!(self.session.dev_access(), Access::Solo)
    }

    #[cfg(feature = "multiplayer")]
    fn match_ticket(&self) -> Option<&str> {
        match &self.session.network().connection.state {
            super::multiplayer::SessionState::Hosting { ticket, .. } => ticket.as_deref(),
            _ => None,
        }
    }

    /// Whether sound is playing, what is, and every play that was not heard with its reason.
    fn sound_status(&self) -> Value {
        let mut speaker = self.screens.active().primary().speaker.borrow_mut();
        speaker.settle();
        let music = speaker.music().track;
        let unheard: Vec<_> = speaker
            .tally
            .unheard_sounds()
            .map(|(sound, why, times)| json!({"sound": sound, "why": why.name(), "times": times}))
            .collect();
        let status = json!({
            "output": "none",
            "started": speaker.tally.started,
            "unheard": unheard,
            "music": (!music.is_silence()).then(|| format!("{music:?}")),
        });
        #[cfg(feature = "sound")]
        if let Some(output) = &mut speaker.output {
            let mut status = status;
            let heard = output.heard();
            status["output"] = json!(if output.is_unheard() {
                "muted"
            } else if heard.playing {
                "playing"
            } else {
                "silent"
            });
            status["loops"] =
                json!({"in_range": heard.loops_in_range, "sounding": heard.voiced_emitters});
            return status;
        }
        status
    }

    fn dev_status_value(&self) -> Value {
        #[cfg(feature = "multiplayer")]
        let (in_match, role, windowed_host, can_edit_shared, can_edit_world, seat, ticket) = {
            let access = self.session.dev_access();
            let (role, windowed_host) = match access {
                Access::Solo => ("solo", true),
                Access::MatchListenHost => ("host", true),
                Access::MatchHeadlessHost => ("host", false),
                Access::MatchGuest { windowed_host } => ("guest", windowed_host),
            };
            let in_match = !matches!(access, Access::Solo);
            let can_edit_shared = self.check_shared_setting_authority("status").is_ok();
            let can_edit_world = matches!(access, Access::Solo | Access::MatchListenHost);
            let seat = self.my_player().ok().map(crate::Player::index);
            (
                in_match,
                role,
                windowed_host,
                can_edit_shared,
                can_edit_world,
                seat,
                self.match_ticket(),
            )
        };
        #[cfg(not(feature = "multiplayer"))]
        let (in_match, role, windowed_host, can_edit_shared, can_edit_world, seat, ticket) = (
            false,
            "solo",
            true,
            self.check_shared_setting_authority("status").is_ok(),
            true,
            Some(0usize),
            None::<&str>,
        );
        let can_edit_world = can_edit_world && self.session.require_live_input("status").is_ok();
        let mut status = json!({
            "version": dev::VERSION,
            "digest": (in_match || self.session.record().recording.is_some()).then(|| format!("{:016x}", self.digest())),
            "scene": self.definition.program().dev_place(self.session.world().authority().state.stage.scene, self.session.world().authority().state.stage.phase),
            "paused": self.session.world().authority().state.paused() || self.carry_waits() || self.is_stopped(),
            "game_tick": self.session.world().authority().state.tick_number(self.session.world().tick()),
            "tick_rate": self.definition.program().rate(),
            "profile_work": self.session.world().authority().profile.as_ref().map_or(0, dev::Profile::work),
            "late_work": self.session.world().authority().profile.as_ref().map_or(0, dev::Profile::late_work),
            "profile_watchers": self.tools.link().map_or(0, |link| link.profiles.len()),
            "frame_cost_work": self.tools.link().map_or(0, |link| link.costs.work()),
            "frame_costs": self.tools.link().map(|link| json!({
                "armed": link.costs.armed(),
                "gpu": link.costs.wants_gpu(),
                "retained": link.costs.retained(),
            })),
            "in_match": in_match,
            "role": role,
            "windowed_host": windowed_host,
            "can_edit_shared": can_edit_shared,
            "can_edit_world": can_edit_world,
            "seat": seat,
            "sound": self.sound_status(),
        });
        if let Some(stopped) = self.stopped() {
            status["stopped"] = Value::Object(stopped.told.clone());
        }
        if let Some(link) = self.tools.link() {
            // What can be drawn over the game, and whether every picture has it.
            let (can, on) = (self.layers(), link.always_shows);
            let layers = [
                ("minds", can.minds, on.minds),
                ("physics", can.physics, on.physics),
                ("solid", can.solid, on.solid),
            ];
            let listed = layers.iter().filter(|(_, can, _)| *can);
            let listed = listed.map(|(name, _, on)| ((*name).to_owned(), Value::from(*on)));
            status["shows"] = Value::Object(listed.collect());
        }
        if let Some(parts) = self.tools.link().and_then(|link| link.look.as_ref()) {
            let looks = self.screens.active().primary().looks.borrow();
            let lamps = &looks.lamps;
            status["look"] = json!({
                "parts": parts,
                "lamps": {"shown": lamps.lit, "left_out": lamps.dropped, "most": self.screens.active().look().lamps},
                "rate": self.tools.link().and_then(|link| link.rate.as_ref()),
            });
        }
        if let Some(adapter) = self.tools.link().and_then(|link| link.adapter.as_ref()) {
            status["adapter"] = adapter.clone();
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            if let Some(raw) = super::play::web::dev_string("thrumNavigation")
                && let Ok(navigation) = serde_json::from_str::<Value>(&raw)
            {
                status["navigation"] = navigation;
            }
        }
        #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
        if let Some(stats) = self.tools.link().and_then(|link| link.cooked.as_ref()) {
            let stats = stats.lock().expect("cooked asset stats");
            status["assets"] = json!({"generation":stats.drawn,"manifest":stats.drawn_manifest_hash.map(|hash|hash.to_string()),
                "device_generation":stats.drawn_device_generation,"failures":stats.failures,"error":stats.errors.last()});
            if let Some(models) = stats.instances {
                status["assets"]["models"] = json!({"shown":models.shown,"in_view":models.in_view,"poses":models.poses,
                    "main_draws":models.main_draws,"draws":models.draws});
            }
        }
        if self.session.record().trace_live.is_some()
            && let Some(recording) = &self.session.record().recording
        {
            let (first, last) = self.retained_range().unzip();
            status["recording"] = json!({"root": if recording.starts_from_image(){"image"}else{"start"},
                "first_tick":first,"latest_tick":last});
            #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            if self.definition.rules_digest().is_some() {
                status["recording"]["inspect"] = json!(true);
            }
        }
        if let Some(ticket) = ticket {
            status["ticket"] = Value::from(ticket);
        }
        if let Some(turn) = self.carried_status() {
            status["turn"] = turn;
        }
        status
    }

    fn dev_settings_value(&self) -> Result<Value> {
        let panel = self.settings_panel(true)?;
        let mut document: Value = serde_json::from_str(&panel.controls.describe_json())
            .map_err(|error| Error::invalid("settings panel", error.to_string()))?;
        #[cfg(feature = "multiplayer")]
        let (can_edit_shared, shared_authority, can_edit_local) = (
            self.check_shared_setting_authority("settings").is_ok(),
            match self.session.dev_access() {
                Access::Solo
                | Access::MatchListenHost
                | Access::MatchGuest {
                    windowed_host: true,
                } => "host",
                Access::MatchHeadlessHost
                | Access::MatchGuest {
                    windowed_host: false,
                } => "lowest_seat",
            },
            !matches!(self.session.dev_access(), Access::MatchHeadlessHost),
        );
        #[cfg(not(feature = "multiplayer"))]
        let (can_edit_shared, shared_authority, can_edit_local) = (
            self.check_shared_setting_authority("settings").is_ok(),
            "host",
            true,
        );
        for control in document["controls"]
            .as_array_mut()
            .expect("typed controls array")
        {
            let key = control["key"].as_str().expect("typed control key");
            let local = matches!(panel.owner(key), Some(Owner::Local(_)));
            control["owner"] = Value::from(if local { "local" } else { "shared" });
            control["editable"] = Value::from(if local {
                can_edit_local
            } else {
                can_edit_shared
            });
            control["authority"] = Value::from(if local { "local" } else { shared_authority });
        }
        Ok(document)
    }

    #[cfg(feature = "multiplayer")]
    fn check_match_pause_authority(&self) -> Result {
        let pausing = self
            .definition
            .multiplayer()
            .map_or(super::Pausing::Nobody, |options| options.pausing);
        match pausing {
            super::Pausing::Nobody => Err(Error::invalid(
                "dev pause",
                "pausing is disabled in this match",
            )),
            super::Pausing::Host => {
                if matches!(self.session.dev_access(), Access::MatchListenHost) {
                    Ok(())
                } else {
                    Err(Error::invalid(
                        "dev pause",
                        "only the host may pause this match",
                    ))
                }
            }
            super::Pausing::Anyone => {
                self.my_player()
                    .map_err(|_| Error::invalid("dev pause", "no local player in this match"))?;
                Ok(())
            }
        }
    }

    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(clippy::unused_self, reason = "only a match has a network")
    )]
    fn dev_network_snapshot(&self) -> Result<Value> {
        #[cfg(not(feature = "multiplayer"))]
        {
            Err(Error::invalid(
                "dev network",
                "network conditions are only available in a match",
            ))
        }
        #[cfg(feature = "multiplayer")]
        {
            if matches!(self.session.dev_access(), Access::Solo) {
                return Err(Error::invalid(
                    "dev network",
                    "network conditions are only available in a match",
                ));
            }
            let role = match self.session.dev_access() {
                Access::MatchListenHost | Access::MatchHeadlessHost => "host",
                Access::MatchGuest { .. } => "guest",
                Access::Solo => unreachable!(),
            };
            let net = &self.session.network().match_network;
            let peers: Vec<Value> = net
                .peers
                .iter()
                .map(|peer| {
                    json!({
                        "seat": peer.seat,
                        "link_id": peer.link_id,
                        "rtt_ms": peer.rtt_ms,
                        "loss_rate": peer.loss_rate,
                        "conditions": {
                            "delay_ms": peer.delay_ms,
                            "jitter_ms": peer.jitter_ms,
                            "loss_ppm": peer.loss_ppm,
                        }
                    })
                })
                .collect();
            let mut snapshot = json!({
                "role": role,
                "conditions": {
                    "delay_ms": net.delay_ms,
                    "jitter_ms": net.jitter_ms,
                    "loss_ppm": net.loss_ppm,
                },
                "metrics": {
                    "rtt_ms": net.rtt_ms,
                    "loss_rate": net.loss_rate,
                    "ticks_ahead": net.ticks_ahead,
                    "corrections": net.corrections,
                    "taken_back": net.taken_back,
                },
                "peers": peers,
            });
            if !net.why.is_empty() {
                snapshot["ahead"] = json!({"whole_world": net.whole, "why": net.why});
            }
            if let Some(ticket) = self.match_ticket() {
                snapshot["ticket"] = Value::from(ticket);
            }
            Ok(snapshot)
        }
    }

    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(clippy::unused_self, reason = "only a match has a network")
    )]
    fn dev_set_network(
        &mut self,
        delay_ms: u64,
        jitter_ms: u64,
        loss_ppm: u32,
        seat: Option<usize>,
    ) -> Result<Value> {
        #[cfg(not(feature = "multiplayer"))]
        {
            let _ = (delay_ms, jitter_ms, loss_ppm, seat);
            Err(Error::invalid(
                "dev network",
                "network conditions are only available in a match",
            ))
        }
        #[cfg(feature = "multiplayer")]
        {
            if matches!(self.session.dev_access(), Access::Solo) {
                return Err(Error::invalid(
                    "dev network",
                    "network conditions are only available in a match",
                ));
            }
            if loss_ppm > 1_000_000 || jitter_ms > delay_ms || delay_ms > 120_000 {
                return Err(Error::invalid(
                    "dev network",
                    "expected delay_ms <= 120000, jitter_ms <= delay_ms, and loss_ppm <= 1000000",
                ));
            }
            let conditioner = thrum_transport::memory::Conditioner {
                delay_ms,
                jitter_ms,
                loss_ppm,
                ..thrum_transport::memory::Conditioner::default()
            };
            self.session.network_mut().match_network.delay_ms = delay_ms;
            self.session.network_mut().match_network.jitter_ms = jitter_ms;
            self.session.network_mut().match_network.loss_ppm = loss_ppm;
            self.session.network_mut().match_network.pending_recondition =
                Some((seat, conditioner));
            self.dev_network_snapshot()
        }
    }

    fn dev_admit_request(&mut self, id: u64, edit: DevEdit) -> Result<Reply> {
        #[cfg(feature = "multiplayer")]
        match self.session.dev_access() {
            Access::Solo => {}
            Access::MatchListenHost => {
                drop(self.prepare_recorded_edit(&edit)?);
                self.session.network_mut().edits.queue(&edit, id)?;
                return Ok(Reply::Defer);
            }
            Access::MatchHeadlessHost => {
                return Err(Error::invalid(
                    "dev edit",
                    "a windowless host does not accept dev edits",
                ));
            }
            Access::MatchGuest {
                windowed_host: true,
            } => {
                return Err(Error::invalid(
                    "dev edit",
                    "only the host may send dev edits in a match",
                ));
            }
            Access::MatchGuest {
                windowed_host: false,
            } => {
                return Err(Error::invalid(
                    "dev edit",
                    "a match under a windowless host does not accept dev edits",
                ));
            }
        }
        #[cfg(not(feature = "multiplayer"))]
        let _ = id;
        self.dev_admit(edit).map(Reply::Now)
    }

    fn dev_resource_edit(&self, name: &str, field: &[String], value: &Value) -> Result<WorldEdit> {
        let (current, read_only) = self.session.world().state().dev_resource(name)?;
        if read_only {
            return Err(Error::invalid(name, "the running scene value is read-only"));
        }
        if self
            .definition
            .shared_settings()
            .iter()
            .any(|entry| entry.kind == current.id())
        {
            return Err(Error::invalid(
                name,
                "use the setting control for a shared setting",
            ));
        }
        let mut next = current.copy_box();
        let mut names =
            crate::ids::layer::EditNames::new(&self.definition.program().content.prefabs);
        next.edit_field(field, value, &mut names)?;
        crate::data::value::check_value(next.as_ref())?;
        self.definition
            .program()
            .content
            .check_value(next.as_ref(), || name.to_owned())?;
        Ok(WorldEdit::Resource(next.into(), names.layers))
    }

    fn queue_dev_action(&mut self, mut action: dev::SeatAction) -> Result<Value> {
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            let local_seat = self.my_player().map(crate::Player::seat).map_err(|_| {
                Error::invalid("dev input", "this screen has no player seat in the match")
            })?;
            if action.seat != local_seat {
                return Err(Error::invalid(
                    "dev input",
                    "in a match, dev input can only steer this machine's own seat",
                ));
            }
        }
        if action.seat >= crate::player::SEAT_COUNT {
            return Err(Error::invalid("dev input", "seat is out of range"));
        }
        let player = self
            .session
            .world()
            .state()
            .players
            .roster
            .occupant(action.seat)
            .ok_or_else(|| Error::invalid("dev input", "no player in that seat"))?
            .player;
        let (name, context, edit) = self
            .session
            .controls()
            .sampler
            .validate_dev_control(player, &action)?;
        crate::names::presented(name)
            .as_ref()
            .clone_into(&mut action.map);
        action.edit = edit;
        if let Some(ticks) = action.ticks
            && (!(1..=120).contains(&ticks)
                || matches!(edit, ActionEdit::Release)
                || (matches!(edit, ActionEdit::Press) && ticks != 1))
        {
            return Err(Error::invalid(
                "dev input",
                "hold or steer for 1 to 120 ticks, press for 1, or release without a duration",
            ));
        }
        // A key that goes down during a pause is never read as play. Without a duration this edit
        // would do nothing, and a hold would block the next one until its release.
        if !(matches!(edit, ActionEdit::Release) || edit.places_look())
            && action.ticks.is_none()
            && self
                .session
                .world()
                .state()
                .paused_after(&self.session.controls().inputs.pause)
        {
            return Err(Error::invalid(
                "dev input",
                "the game is paused, so give `ticks`: how many stepped ticks a hold or steer lasts, or 1 for a press. Without `ticks`, resume the game first",
            ));
        }
        let pending = &mut self
            .tools
            .link_mut()
            .as_mut()
            .expect("attached tool")
            .pending_actions;
        if pending.len() >= MAX_PENDING_ACTIONS {
            return Err(Error::invalid(
                "dev input",
                "too many events before the next sample",
            ));
        }
        let epoch = self.screens.active().primary().input.binding_epoch(context);
        pending.push(LinkedAction {
            action,
            player,
            context,
            epoch,
        });
        Ok(Value::Null)
    }

    pub(super) fn prepare_recorded_edit(&self, edit: &DevEdit) -> Result<WorldEdit> {
        match edit {
            DevEdit::Component {
                entity,
                name,
                field,
                value,
            } => {
                let (entity, handle) = self.dev_entity(entity)?;
                let program = self.definition.program();
                let mut names = crate::ids::layer::EditNames::new(&program.content.prefabs);
                let column = self.dev_column(name)?;
                if column.type_id == std::any::TypeId::of::<crate::Player>()
                    || column.type_id == std::any::TypeId::of::<Origin>()
                {
                    return Err(Error::invalid(
                        crate::names::presented(column.name),
                        "the engine owns that component",
                    ));
                }
                let replace = (column.edit)(
                    &mut names,
                    self.session.world().authority().bindings(),
                    &self.session.world().read(),
                    handle,
                    field,
                    value,
                )?;
                program.content.check_value(replace.as_ref(), || {
                    crate::names::presented(column.name).into_owned()
                })?;
                Ok(WorldEdit::Component(entity, replace, names.layers))
            }
            DevEdit::Resource { name, field, value } => self.dev_resource_edit(name, field, value),
            DevEdit::Spawn { prefab } => Ok(WorldEdit::Spawn(
                self.definition.program().prefabs.spawn_named(prefab)?,
            )),
            DevEdit::Despawn { entity } => Ok(WorldEdit::Despawn(self.dev_entity(entity)?.0)),
        }
    }

    fn dev_admit(&mut self, edit: DevEdit) -> Result<Value> {
        self.session.require_live_input("dev edit")?;
        if self.session.controls().inputs.edit.is_some() || self.session.record().has_waiting_edit()
        {
            return Err(Error::invalid(
                "dev edit",
                "an edit waits for the recorded turn's next tick; step it first",
            ));
        }
        let prepared = self.prepare_recorded_edit(&edit)?;
        if self.carry_waits() {
            self.session.record_mut().hold_edit(edit);
            return self.commit_change();
        }
        // A live input log keeps the admitting tick so replay can apply the
        // change at the same point. A carried turn waits for its own tick.
        // Otherwise replace the paused world without sampling any devices.
        #[cfg(not(target_arch = "wasm32"))]
        let streaming = self.session.record().recorded_file.is_some();
        #[cfg(target_arch = "wasm32")]
        let streaming = false;
        if self.session.world().state().paused() && !streaming && !self.is_carrying() {
            self.edit(crate::runtime::Operation::Edit(prepared))?;
            return Ok(Value::Null);
        }
        self.session.controls_mut().inputs.edit = Some(prepared);
        if self.session.record().recording.is_some() {
            self.session.controls_mut().inputs.recorded_edit = Some(edit);
        }
        self.commit_change()
    }

    fn dev_column(&self, name: &str) -> Result<Column> {
        let columns = &self.definition.program().columns;
        let mut found = columns
            .iter()
            .copied()
            .filter(|column| dev::names_match(column.name, name));
        let column = found.next().ok_or_else(|| {
            let known = columns.iter().map(|column| column.name);
            crate::error::unknown_name("component", name, known)
        })?;
        if found.next().is_some() {
            return Err(Error::invalid(
                name,
                "ambiguous component, use its full name",
            ));
        }
        Ok(column)
    }

    fn dev_columns<'a>(&self, names: &'a [String]) -> Result<Vec<(&'a str, Column)>> {
        names
            .iter()
            .map(|name| Ok((name.as_str(), self.dev_column(name)?)))
            .collect()
    }

    fn dev_entity_columns<'a>(&self, names: &'a [String]) -> Result<Vec<(&'a str, Column)>> {
        if names.is_empty() {
            Ok(self
                .definition
                .program()
                .columns
                .iter()
                .map(|&column| (column.name, column))
                .collect())
        } else {
            self.dev_columns(names)
        }
    }

    fn dev_entity(&self, id: &str) -> Result<(Entity, Handle)> {
        let entity = u128::from_str_radix(id, 16)
            .map(Entity)
            .map_err(|_| Error::invalid(id, "expected a hexadecimal entity identity"))?;
        let handle = self
            .session
            .world()
            .runtime()
            .handle(entity.stable())
            .ok_or_else(|| Error::invalid(id, "entity is no longer alive"))?;
        Ok((entity, handle))
    }

    fn dev_entities(
        &self,
        group: Group,
        has: Option<&str>,
        components: &[String],
        limit: usize,
    ) -> Result<Value> {
        enum Selection {
            Prefab(u128),
            Unassigned,
            Component(thrum_core::sim::ComponentKey),
        }
        let world = self.session.world().read();
        let columns = self.dev_columns(components)?;
        let selection = match group {
            Group::Prefab { name } => {
                Selection::Prefab(self.definition.program().prefabs.named(&name)?.dev_key())
            }
            Group::Unassigned => Selection::Unassigned,
            Group::Component { name } => Selection::Component(self.dev_column(&name)?.key),
        };
        let has = has
            .map(|name| self.dev_column(name).map(|column| column.key))
            .transpose()?;
        let mut ordered = Vec::new();
        if limit != 0 {
            collect_entities(&world, &mut ordered);
        }
        let rows = ordered
            .into_iter()
            .filter(|&(_, handle)| match selection {
                Selection::Prefab(key) => self.dev_origin(&world, handle) == Some(key),
                Selection::Unassigned => self.dev_origin(&world, handle).is_none(),
                Selection::Component(key) => world.has_component(handle, key),
            })
            .filter(|&(_, handle)| has.is_none_or(|key| world.has_component(handle, key)))
            .take(limit)
            .map(|(id, handle)| {
                let mut row = self.dev_row(&world, handle, id, &columns);
                row["has"] = self.dev_components(&world, handle);
                row
            })
            .collect();
        Ok(Value::Array(rows))
    }

    /// The components an entity has, each by the shortest name a request accepts.
    fn dev_components(&self, world: &WorldRead<'_>, handle: Handle) -> Value {
        let columns = &self.definition.program().columns;
        columns
            .iter()
            .filter(|column| world.has_component(handle, column.key))
            .map(|column| {
                let last = column.name.rsplit("::").next().unwrap_or(column.name);
                let shared = columns
                    .iter()
                    .filter(|other| dev::names_match(other.name, last))
                    .count();
                crate::names::presented(if shared == 1 { last } else { column.name }).into_owned()
            })
            .collect()
    }

    fn dev_entity_read(
        &self,
        world: &WorldRead<'_>,
        handle: Handle,
        entity: Entity,
        components: &[String],
        field: &[String],
    ) -> Result<Value> {
        if field.is_empty() {
            return Ok(self.dev_row(world, handle, entity, &self.dev_entity_columns(components)?));
        }
        // A field path applies to one requested component, just as a
        // resource field path applies to one named resource.
        let [name] = components else {
            return Err(Error::invalid(
                "dev entity",
                "select exactly one component with a field path",
            ));
        };
        let column = self.dev_column(name)?;
        (column.inspect)(
            self.session.world().authority().bindings(),
            world,
            handle,
            field,
            &self.session.world().authority().layers,
        )
        .ok_or_else(|| Error::invalid(name, "entity does not have that component"))?
    }

    fn dev_row(
        &self,
        world: &WorldRead<'_>,
        handle: Handle,
        id: Entity,
        selected: &[(&str, Column)],
    ) -> Value {
        let bindings = self.session.world().authority().bindings();
        let fields: BTreeMap<_, _> = selected
            .iter()
            .filter_map(|(name, column)| {
                (column.inspect)(
                    bindings,
                    world,
                    handle,
                    &[],
                    &self.session.world().authority().layers,
                )
                .map(|fields| {
                    (
                        crate::names::presented(name),
                        fields.expect("an empty path reads the whole component"),
                    )
                })
            })
            .collect();
        json!({"entity": format!("{:032x}", id.0), "components": fields})
    }

    fn dev_prefab_counts(
        &self,
        profile: Option<&dev::Profile>,
    ) -> (BTreeMap<&'static str, usize>, usize) {
        let program = self.definition.program();
        let mut counts: HashMap<_, _> = program
            .prefabs
            .keys_and_names()
            .map(|(key, name)| {
                if let Some(profile) = profile {
                    profile.count_prefab();
                }
                (key, (name, 0_usize))
            })
            .collect();
        let world = self.session.world().read();
        let mut unassigned = 0;
        for (_, handle) in lives(&world) {
            if let Some(key) = self.dev_origin(&world, handle)
                && let Some((_, count)) = counts.get_mut(&key)
            {
                *count += 1;
            } else {
                unassigned += 1;
            }
        }
        (counts.into_values().collect(), unassigned)
    }

    pub(super) fn dev_origin(&self, world: &WorldRead<'_>, handle: Handle) -> Option<u128> {
        let program = self.definition.program();
        if program.prefabs.is_empty() {
            return None;
        }
        world
            .with(
                self.session.world().authority().bindings().read::<Origin>(),
                handle,
                |stored| stored.0.prefab,
            )
            .ok()
    }
}

fn lives<'a>(world: &'a WorldRead<'_>) -> impl Iterator<Item = (Entity, Handle)> + 'a {
    (0..world.capacity()).filter_map(|slot| {
        let slot = world.live_at_slot(u32::try_from(slot).expect("checked capacity"))?;
        Some((Entity(slot.stable_id().0), slot.handle()))
    })
}

#[cfg(test)]
mod layer_tests;

#[cfg(test)]
mod paused_edit_tests {
    use crate::{Game, Resource, Result, Scene};
    #[derive(Resource)]
    struct Score {
        points: u32,
    }
    #[derive(Scene)]
    struct Evening;

    #[test]
    fn a_live_prefab_edit_uses_the_compiled_catalog_after_loading() -> Result {
        use crate::{__derive::Declaration, Prefab};
        static COIN: Declaration = Declaration::new(
            "blue_coin",
            module_path!(),
            "COIN",
            Prefab::<()>::__requirement(),
        );
        static FOREIGN: Declaration = Declaration::new(
            "other_coin",
            module_path!(),
            "FOREIGN",
            Prefab::<()>::__requirement(),
        );
        #[derive(Resource)]
        struct Reward {
            item: Prefab,
            pending: Option<[Prefab; 1]>,
        }
        let game = crate::__library_load_scope(|| {
            COIN.__register();
            let coin = Prefab::<()>::__declared(&COIN);
            let game = Game::new("A reward")
                .prefab(coin, ())
                .resource(Reward {
                    item: coin,
                    pending: None,
                })
                .scene(|_: &mut Scene| {})
                .test()?;
            game.dev_resource_edit("Reward", &["item".into()], &serde_json::json!("blue_coin"))?;
            Ok::<_, crate::Error>(game)
        })?;
        let edit =
            || game.dev_resource_edit("Reward", &["item".into()], &serde_json::json!("blue_coin"));
        edit()?;
        crate::__library_load_scope(|| {
            FOREIGN.__register();
            edit()?;
            game.dev_resource_edit(
                "Reward",
                &["pending".into()],
                &serde_json::json!(["blue_coin"]),
            )?;
            assert!(
                game.dev_resource_edit(
                    "Reward",
                    &["item".into()],
                    &serde_json::json!("other_coin")
                )
                .is_err()
            );
            Ok(())
        })
    }

    fn scoring() -> Game {
        Game::new("Playback")
            .add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::paused_edit_tests",
                Some("ordering"),
                None,
                (None, None, "thrum", None),
            ))
            .resource(Score { points: 2 })
            .scene(|_: &mut Scene| {})
    }

    fn change_score() -> super::Request {
        super::Request::SetResource {
            name: "Score".into(),
            field: vec!["points".into()],
            value: serde_json::json!(9),
        }
    }

    #[test]
    fn a_live_edit_cannot_steal_a_tick_from_recorded_input() -> Result {
        let mut game = scoring().test()?;
        game.start_recording()?;
        game.pause();
        game.step()?;
        game.unpause();
        game.step()?;
        let expected = game.digest();
        let recording = game.finish_recording().unwrap();
        let mut replay = scoring().open_recording(recording)?;
        for tick in 0..=2 {
            let before = replay.digest();
            let refused = replay.dev_request(37 + tick, change_score()).is_err();
            let points = replay.resource::<Score>()?.points;
            assert!(
                refused,
                "edit at {tick} reached tick {} with {points} points",
                replay.committed_tick()
            );
            assert_eq!(points, 2);
            assert_eq!((replay.committed_tick(), replay.digest()), (tick, before));
            let report = replay.dev_status_value();
            assert_eq!(report["can_edit_world"], false);
            assert_eq!(report["can_edit_shared"], false);
            if tick < 2 {
                replay.replay_commit()?;
            }
        }
        assert_eq!(replay.digest(), expected);
        Ok(())
    }

    #[test]
    fn a_completed_headless_play_hands_input_back_to_the_caller() -> Result {
        let mut game = scoring().test()?;
        game.start_recording()?;
        game.step()?;
        let mut solo = scoring().play_run(game.finish_recording().unwrap())?;
        solo.dev_request(42, change_score())?;
        assert_eq!(
            (solo.committed_tick(), solo.resource::<Score>()?.points),
            (2, 9)
        );
        solo.dev_request(43, super::Request::Step { ticks: 1 })?;
        assert_eq!(solo.committed_tick(), 3);
        Ok(())
    }

    #[cfg(feature = "multiplayer")]
    #[test]
    fn session_mode_alone_determines_the_tool_endpoint() -> Result {
        let mut game = scoring().test()?;
        game.session.join_match(false);
        let guest = game.dev_status_value();
        assert_eq!(guest["role"], "guest");
        assert_eq!(guest["windowed_host"], false);
        assert_eq!(guest["can_edit_world"], false);
        game.session.host_match(true);
        let host = game.dev_status_value();
        assert_eq!(host["role"], "host");
        assert_eq!(host["windowed_host"], true);
        assert_eq!(host["can_edit_world"], true);
        #[cfg(thrum_play)]
        {
            assert_eq!(game.session.leave_match(), Vec::<u64>::new());
            assert_eq!(game.dev_status_value()["role"], "solo");
        }
        Ok(())
    }

    #[test]
    fn one_tool_step_and_one_clock_step_share_the_same_recorded_input() -> Result {
        let build = || {
            Game::new("Recorded controls")
                .add(crate::RulesModule::declared(
                    module_path!(),
                    "crate::game::dev::paused_edit_tests",
                    Some("recorded_controls"),
                    None,
                    (None, None, "thrum", None),
                ))
                .scene(|_: &mut Scene| {})
        };
        let mut original = build().test()?;
        original.start_recording()?;
        original.pause();
        original.step()?;
        let paused = original.digest();
        original.unpause();
        original.step()?;
        let finished = original.digest();
        let mut replay = build().open_recording(original.finish_recording().unwrap())?;

        replay.dev_request(37, super::Request::Step { ticks: 1 })?;
        assert_eq!(replay.committed_tick(), 1);
        assert!(
            replay.session.world().state().paused(),
            "tool stepped the live controls while a recorded pause was due"
        );
        assert_eq!(replay.digest(), paused);
        replay.replay_commit()?;
        assert_eq!(replay.committed_tick(), 2);
        assert_eq!(replay.digest(), finished);
        assert!(replay.session.replay_finished());
        replay.dev_request(38, super::Request::Step { ticks: 2 })?;
        assert_eq!((replay.committed_tick(), replay.digest()), (2, finished));
        Ok(())
    }

    #[test]
    fn carried_field_edits_patch_the_admitting_world_and_refuse_a_retired_target() -> Result {
        #[derive(crate::Component)]
        struct Ground {
            grip: u32,
            depth: u32,
        }
        let build = || {
            Game::new("Ground")
                .add(crate::RulesModule::declared(
                    module_path!(),
                    "crate::game::dev::paused_edit_tests",
                    Some("ground"),
                    None,
                    (None, None, "thrum", None),
                ))
                .component::<Ground>()
                .scene(|_: &mut Scene| {})
        };
        let mut recorded = build().test()?;
        recorded.start_recording()?;
        recorded.step_ticks(3)?;
        let mut game = build().carry(recorded.finish_recording().unwrap())?;
        let ground = game.spawn((Ground { grip: 1, depth: 2 },))?;
        let change = |grip: u32| super::DevEdit::Component {
            entity: format!("{:x}", ground.0),
            name: "Ground".into(),
            field: vec!["grip".into()],
            value: grip.into(),
        };
        assert!(game.carry_waits());
        let reply = game.dev_admit(change(7))?;
        assert_eq!(reply["waits_for_the_next_tick"], true);
        assert!(game.dev_admit(change(8)).is_err(), "only one pending edit");
        game.set(ground, Ground { grip: 1, depth: 19 })?;
        game.dev_step(1)?;
        let value = game.get::<Ground>(ground)?;
        assert_eq!(
            (value.grip, value.depth),
            (7, 19),
            "only the requested field changes"
        );
        game.dev_admit(change(11))?;
        assert!(game.despawn(ground)?);
        let before = (game.committed_tick(), game.digest());
        assert!(game.dev_step(1).is_err());
        assert_eq!((game.committed_tick(), game.digest()), before);
        game.dev_step(1)?;
        assert_eq!(
            game.committed_tick(),
            before.0 + 1,
            "the bad edit was consumed once"
        );
        Ok(())
    }

    #[test]
    fn manual_and_scene_edits_replace_the_held_page() -> Result {
        let mut game = Game::new("Paused")
            .resource(Score { points: 2 })
            .scene(|_: &mut Scene| {})
            .scene(|_: &mut Scene<Evening>| {})
            .test()?;
        game.step()?;
        let tick = game.session.world().tick();
        let start = game.session.world().runtime().timeline();
        game.run(|mut score: crate::ResMut<'_, Score>| score.points += 7)?;
        assert_eq!(game.session.world().tick(), tick);
        assert_eq!(game.session.world().runtime().timeline(), start + 1);
        assert!(game.session.world().runtime().has_current_publication());
        assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
        assert!(game.rewind(1).is_err());
        assert_eq!(game.resource::<Score>()?.points, 9);
        game.go_to(Evening)?;
        assert_eq!(game.session.world().runtime().timeline(), start + 2);
        assert_eq!(game.session.world().tick(), tick);
        assert!(game.session.world().runtime().has_current_publication());
        assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
        Ok(())
    }

    #[test]
    fn a_tool_hold_shows_the_same_player_pause_to_each_local_screen() -> Result {
        use crate::prelude::*;
        use std::sync::{Arc, Mutex};

        let samples = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&samples);
        let mut game = Game::new("One switch")
            .local_players(LocalPlayers::up_to(2))
            .scene(move |scene: &mut Scene| {
                scene.players().spawn(|| (Transform2d::ORIGIN,));
                scene.split(Split::per_player());
                let log = Arc::clone(&log);
                scene.each_frame(move |me: Me, pause: Pause<'_>| {
                    log.lock().unwrap().push((me.player(), pause.by()));
                });
            })
            .test()?;
        game.screen().key(Key::D, true);
        game.step()?;
        game.screen().advance(seconds(0.016))?;
        let pad = game.plug_in_pad();
        for button in [Pad::START, Pad::SOUTH] {
            game.pad(pad).press(button);
            game.step()?;
            game.screen().advance(seconds(0.016))?;
        }
        let players: Vec<_> = game.players().iter().collect();
        assert_eq!(players.len(), 2);
        for switch in [None, Some(players[0]), Some(players[1])] {
            game.unpause();
            game.step()?;
            if let Some(player) = switch {
                game.request_pause_for(player, crate::runtime::PauseAsk::Switch(true));
                game.step()?;
            }
            game.dev_pause()?;
            assert!(game.session.world().state().paused());
            samples.lock().unwrap().clear();
            game.screen().picture(true)?;
            assert_eq!(
                *samples.lock().unwrap(),
                [(players[0], switch), (players[1], switch)]
            );
            game.dev_resume()?;
        }
        Ok(())
    }

    #[test]
    fn a_structural_edit_on_a_held_page_removes_the_entity_once() -> Result {
        #[derive(crate::Component)]
        struct Chip(u32);
        let mut game = Game::new("Paused")
            .component::<Chip>()
            .scene(|_: &mut Scene| {})
            .test()?;
        let pawn = game.spawn((Chip(3),))?;
        game.dev_pause()?;
        let edit = super::DevEdit::Despawn {
            entity: format!("{:x}", pawn.0),
        };
        let tick = game.session.world().tick();
        let start = game.session.world().runtime().timeline();
        game.dev_admit(edit.clone())?;
        assert!(!game.alive(pawn));
        assert!(game.dev_admit(edit).is_err());
        assert_eq!(game.session.world().tick(), tick);
        assert_eq!(game.session.world().runtime().timeline(), start + 1);
        assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
        Ok(())
    }

    #[test]
    fn a_tool_can_replace_a_field_between_ticks_without_spending_an_input() -> Result {
        let mut game = Game::new("Paused")
            .resource(Score { points: 2 })
            .scene(|_: &mut Scene| {})
            .test()?;
        game.dev_pause()?;
        let tick = game.session.world().tick();
        let start = game.session.world().runtime().timeline();
        let change = |field: &str| super::DevEdit::Resource {
            name: "Score".into(),
            field: vec![field.into()],
            value: 38.into(),
        };
        assert!(game.dev_admit(change("missing")).is_err());
        assert_eq!(game.session.world().runtime().timeline(), start);
        game.dev_admit(change("points"))?;
        assert_eq!(game.resource::<Score>()?.points, 38);
        assert_eq!(game.session.world().tick(), tick);
        assert_eq!(game.session.world().runtime().timeline(), start + 1);
        assert!(game.session.world().runtime().has_current_publication());
        assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
        assert!(game.rewind(1).is_err());
        Ok(())
    }
}
