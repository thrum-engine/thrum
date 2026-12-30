//! Compose a launched run with its local screens and optional tooling.
//! A trial with no viewer owns no presentation or publication leases.
#[cfg(feature = "multiplayer")]
use crate::game::session::SessionMode;
use crate::{
    Component, Data, Entities, Entity, Error, Event, Filter, PhaseType, ResMut, Resource, Result,
    SceneType, Seconds, Spawn,
    execution::program::Program,
    execution::{Invocation, ReadContextParts, RuleFunction, params::Context},
    frame::events::Keep,
    game::{
        definition, save,
        screen::{self, published::PublishedView},
        session::RunSession,
    },
    names::type_name,
    player::{FIRST_SEATS, Roster, RosterChange, SEAT_COUNT},
    presentation::Presentation,
    rule::{RuleOrigin, RuleShape},
    run::input::{AdmittedInput, TickInputs},
    runtime::{Authority, CommitPolicy, CommittedTickRecord, Operation, Transition},
};
use std::{
    any::Any,
    sync::{Arc, Mutex},
};
#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
use thrum_core::sim::CrewPolicy;

pub(in crate::game) type GameDefinition =
    definition::GameDefinition<Authority, screen::recipe::FrameSchedule, Program, save::Capture>;

/// A run with any screen consumer has exactly one presentation. A headless
/// counter or bot trial never allocates one or leases a page for a viewer.
pub(in crate::game) struct Screens {
    on_display: Option<Box<Presentation>>,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    trace: Option<Box<super::screen::trace::Screen>>,
}
impl Screens {
    pub(in crate::game) fn new(on_display: Option<Box<Presentation>>) -> Self {
        Self {
            on_display,
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            trace: None,
        }
    }
}
#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl Screens {
    pub(in crate::game) fn trace(&self) -> Option<&super::screen::trace::Screen> {
        self.trace.as_deref()
    }

    pub(in crate::game) fn put_trace(&mut self, screen: Box<super::screen::trace::Screen>) {
        self.trace = Some(screen);
    }

    pub(in crate::game) fn take_trace(&mut self) -> Option<Box<super::screen::trace::Screen>> {
        self.trace.take()
    }
}

impl Screens {
    pub(in crate::game) fn get(&self) -> Option<&Presentation> {
        self.on_display.as_deref()
    }
    pub(in crate::game) fn get_mut(&mut self) -> Option<&mut Presentation> {
        self.on_display.as_deref_mut()
    }
    pub(in crate::game) fn active(&self) -> &Presentation {
        self.get().expect("a run with a viewer")
    }
    pub(in crate::game) fn active_mut(&mut self) -> &mut Presentation {
        self.get_mut().expect("a run with a viewer")
    }
}

impl TestGame {
    pub(in crate::game) fn published_view(&self) -> PublishedView<'_> {
        PublishedView {
            definition: self.definition.recipe(),
            presentation: self.screens.active(),
        }
    }
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
/// Inputs captured once at scene preparation or reload. No bindings,
/// worker executor or borrow of live simulation state escapes the host.
#[derive(Clone, Copy)]
pub(in crate::game) struct RenderSetup<'a> {
    pub(in crate::game) view: PublishedView<'a>,
    pub(in crate::game) crew: CrewPolicy,
    pub(in crate::game) cars: bool,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl TestGame {
    pub(in crate::game) fn render_setup(&self) -> RenderSetup<'_> {
        RenderSetup {
            view: self.published_view(),
            crew: self.session.world().runtime().crew_policy(),
            cars: self.definition.art().cars,
        }
    }
}

/// The local screen of a windowless game.
///
/// ```
/// use thrum::prelude::*;
/// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
/// let _screen = game.screen();
/// ```
pub struct TestScreen<'t>(pub(in crate::game) &'t mut TestGame);

#[doc = harness_example!("The headless game harness, stepped by a test without a window.", "let _: &mut thrum::TestGame = &mut game;", "game.step().unwrap();")]
pub struct TestGame {
    #[cfg(feature = "dev")]
    pub(in crate::game) tools: crate::dev::Tools,
    pub(in crate::game) session: RunSession,
    pub(in crate::game) definition: Arc<GameDefinition>,
    pub(in crate::game) screens: Screens,
}

impl TestGame {
    pub(crate) fn install_effects(
        &mut self,
        effects: std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>,
    ) {
        self.screens.active_mut().install_effects(effects);
    }

    /// Read the fixed collision and marks of the committed scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.level2d().piece_count(), 0);
    /// ```
    pub fn level2d(&self) -> crate::Level2d<'_> {
        let state = self.session.world().state();
        crate::Level2d::view(
            &state.environment.level_built.0,
            &state.environment.level,
            None,
            crate::Num::ratio(1, u64::from(self.definition.program().rate())),
        )
    }

    /// Read the fixed 3D collision and marks of the committed scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// let game = Game::new("Field")
    ///     .scene(|scene: &mut Scene| { scene.ground(Ground::flat().on(GROUND)); })
    ///     .test().unwrap();
    /// assert_eq!(game.level3d().ground_height(3, 4), Some(Num::ZERO));
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn level3d(&self) -> crate::Level3d<'_> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .level3d()
    }

    /// Count the fixed collision builds during this test run.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.level_builds(), 0);
    /// ```
    pub fn level_builds(&self) -> u64 {
        let flat = self
            .session
            .world()
            .candidate()
            .derived
            .level_cache
            .builds();
        #[cfg(not(thrum_flat))]
        let flat = flat
            + self
                .session
                .world()
                .candidate()
                .derived
                .level3d_cache
                .builds();
        flat
    }

    /// Read a record from the same immutable content a rule sees.
    ///
    /// # Errors
    /// The ID does not resolve in the game's content or the test fixtures.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// fn enemy(game: &thrum::TestGame, id: Id<Enemy>) -> Result<&Enemy> { game.content(id) }
    /// ```
    pub fn content<T: crate::ContentType>(&self, id: crate::Id<T>) -> Result<&T> {
        self.definition
            .program()
            .content
            .read()
            .by_id(id)
            .ok_or_else(|| {
                Error::refused(
                    "T0602",
                    type_name::<T>(),
                    format!("no record for {id:?}"),
                    "Use a declared ID or add the fixture with TestSetup::with_content.",
                )
            })
    }

    /// Change shared settings between ticks in this test.
    ///
    /// # Errors
    /// The setting is unregistered or has an invalid value.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Settings)] struct Feel { #[toggle] assist: bool }
    /// let mut game = Game::new("Room").settings::<Feel>().scene(|_: &mut Scene| {}).test().unwrap();
    /// game.set_settings(Feel { assist: true }).unwrap();
    /// ```
    pub fn set_settings<T: crate::Settings>(&mut self, value: T) -> Result {
        value.validate()?;
        self.set_resource(value)
    }

    /// Turn the pause switch on at the next step.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.pause();
    /// game.step().unwrap();
    /// ```
    pub fn pause(&mut self) {
        self.request_pause(crate::runtime::PauseAsk::Switch(true));
    }

    /// Turn the pause switch off at the next step. The game's clock resumes
    /// unless a pausing modal is still open.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.pause();
    /// game.step().unwrap();
    /// game.unpause();
    /// game.step().unwrap();
    /// ```
    pub fn unpause(&mut self) {
        self.request_pause(crate::runtime::PauseAsk::Switch(false));
    }

    /// Queue a local pause request. Alone it is that of the player whose window this is; in a match
    /// the host admits it for the seat it came from.
    pub(crate) fn request_pause(&mut self, ask: crate::runtime::PauseAsk) {
        self.request_pause_for(self.first_here(), ask);
    }

    pub(in crate::game) fn request_pause_for(
        &mut self,
        player: crate::Player,
        ask: crate::runtime::PauseAsk,
    ) {
        // Keep one overflow request so admission can report the refusal once.
        if self.session.controls().inputs.pause.len() > TickInputs::MAX_PAUSES {
            return;
        }
        self.session
            .controls_mut()
            .inputs
            .pause
            .push(crate::runtime::PauseRequest { player, ask });
    }

    #[doc = harness_example!("Advance the game by one tick.", "game.step().unwrap();", "assert_eq!(game.events::<Point>(), [Point]);")]
    /// # Errors
    /// A rule or transition refused the tick.
    pub fn step(&mut self) -> Result {
        self.step_report().map(drop)
    }

    /// The oldest unanswered offer of this type for a player.
    ///
    /// ```
    /// let game = thrum::Game::new("Trades").scene(|_: &mut thrum::Scene| {}).test()?;
    /// assert!(game.offer::<u32>(thrum::Player::FIRST).is_none());
    /// # Ok::<(), thrum::Error>(())
    /// ```
    pub fn offer<T: Data>(&self, player: crate::Player) -> Option<crate::Pending<T>> {
        self.session.world().state().offers.pending(player)
    }

    /// Read the current players.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.players().host(), Player::FIRST);
    /// ```
    pub fn players(&self) -> crate::Players<'_> {
        crate::Players(&self.session.world().state().players.roster)
    }

    /// Admit a person in the next tick and return the reserved identity.
    ///
    /// # Errors
    /// All seats are occupied by people.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// let player = game.join().unwrap();
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(player), PlayerStatus::Here);
    /// ```
    pub fn join(&mut self) -> Result<crate::Player> {
        self.reserve_player(false)
    }

    /// Admit a bot in the next tick and return the reserved identity.
    ///
    /// # Errors
    /// All seats are occupied.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// let bot = game.add_bot().unwrap();
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(bot), PlayerStatus::Bot);
    /// ```
    pub fn add_bot(&mut self) -> Result<crate::Player> {
        self.reserve_player(true)
    }

    fn reserve_player(&mut self, bot: bool) -> Result<crate::Player> {
        let mut roster = self.input_roster();
        let limit = self
            .session
            .world()
            .candidate()
            .seat_limit
            .unwrap_or(FIRST_SEATS);
        let seat = if bot {
            roster.bot_seat([false; SEAT_COUNT], limit)
        } else {
            roster.person_seat(limit)
        }
        .ok_or_else(|| {
            Error::refused(
                "T0506",
                "player roster",
                "the game is full",
                "Wait for a seat to become free.",
            )
        })?;
        self.session
            .controls_mut()
            .inputs
            .roster
            .push(RosterChange::Join { seat, bot });
        Ok(roster.enter(seat, bot))
    }

    pub(in crate::game) fn input_roster(&self) -> Roster {
        let mut roster = self.session.world().state().players.roster.clone();
        for change in &self.session.controls().inputs.roster {
            change.preview(&mut roster);
        }
        roster
    }

    /// Have this player leave in the next tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.leave(Player::FIRST);
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(Player::FIRST), PlayerStatus::Gone);
    /// ```
    pub fn leave(&mut self, player: crate::Player) {
        self.session
            .controls_mut()
            .inputs
            .roster
            .push(RosterChange::Leave(player));
    }

    /// Have this player go away in the next tick, retaining their seat.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.away(Player::FIRST);
    /// game.step().unwrap();
    /// assert!(matches!(game.players().status(Player::FIRST), PlayerStatus::Away { .. }));
    /// ```
    pub fn away(&mut self, player: crate::Player) {
        self.session
            .controls_mut()
            .inputs
            .roster
            .push(RosterChange::Away(player));
    }

    /// Have this player return to their seat in the next tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.away(Player::FIRST);
    /// game.step().unwrap();
    /// game.back(Player::FIRST);
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(Player::FIRST), PlayerStatus::Here);
    /// ```
    pub fn back(&mut self, player: crate::Player) {
        self.session
            .controls_mut()
            .inputs
            .roster
            .push(RosterChange::Back(player));
    }

    /// Read this player's current character.
    ///
    /// # Errors
    /// The player is still joining, has no character, or has left.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.character(Player::FIRST).is_err());
    /// ```
    pub fn character(&self, player: crate::Player) -> Result<Entity> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .character(player)
    }

    /// Re-admit one retained tick after rewinding.
    ///
    /// # Errors
    /// A retained input or rule refused the replayed tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.step().unwrap();
    /// let before = game.digest();
    /// game.rewind(1).unwrap();
    /// assert!(game.replay_next().unwrap());
    /// assert_eq!(game.digest(), before);
    /// ```
    pub fn replay_next(&mut self) -> Result<bool> {
        let stepped = self.session.replay_next()?;
        if stepped {
            let mut committed = self.session.outputs().take();
            self.collect_step_events(&mut committed);
            self.settle_seats();
            self.settle_replay(&committed.save_requests);
            self.session.outputs().recycle(committed);
            self.rejoin_recording();
            self.session.resume_controls();
            self.sync_input_state();
            #[cfg(feature = "dev")]
            self.publish_dev_tick();
        }
        Ok(stepped)
    }

    // A replay, like a replica, steps the input it was given. It must not
    // sample the screen, read the local save slot, or re-admit commands.
    pub(in crate::game) fn step_admitted(&mut self, input: &TickInputs) -> Result {
        #[cfg(feature = "multiplayer")]
        let publish = !self.screens.active().primary().prediction.whole.on();
        #[cfg(not(feature = "multiplayer"))]
        let publish = true;
        #[cfg(feature = "multiplayer")]
        let checkpoints = matches!(self.session.mode(), SessionMode::MatchHost { .. });
        #[cfg(not(feature = "multiplayer"))]
        let checkpoints = false;
        self.session.advance(
            AdmittedInput::check(input)?,
            publish,
            CommitPolicy {
                checkpoints,
                digest: false,
            },
        )?;
        let mut committed = self.session.outputs().take();
        self.collect_step_events(&mut committed);
        if checkpoints {
            self.save_committed_requests(&committed.save_requests);
        }
        self.session.outputs().recycle(committed);
        self.sync_input_state();
        Ok(())
    }

    pub(in crate::game) fn collect_step_events(&mut self, committed: &mut CommittedTickRecord) {
        self.record_offer_notices();
        if self.screens.get().is_some() {
            self.present_step(committed);
        }
        let read = self.session.deliver(committed.fresh_emissions.lengths());
        if !self.session.services().hosted && read {
            self.session.inbox().collect(&mut committed.fresh_emissions);
        }
    }

    fn present_step(&mut self, committed: &mut CommittedTickRecord) {
        #[cfg(feature = "multiplayer")]
        let ahead = self.screens.active().primary().prediction.whole.on();
        #[cfg(not(feature = "multiplayer"))]
        let ahead = false;
        if ahead {
            #[cfg(feature = "multiplayer")]
            self.show_confirmed_tick(committed);
        } else {
            if committed.entering {
                self.screens
                    .active_mut()
                    .finish_scene(self.definition.recipe(), self.session.services().hosted);
            }
            if let Some(published) = committed.published.take() {
                self.screens.active_mut().accept_publication(published);
            }
            self.screens
                .active_mut()
                .accept_pose_cuts(&committed.pose_cuts);
            #[cfg(not(thrum_flat))]
            self.sample_figures();
            self.collect_frame_events(committed);
        }
    }

    pub(in crate::game) fn record_pose_cuts(&mut self) {
        self.screens
            .active_mut()
            .accept_pose_cuts(self.session.world().state().hierarchy.cuts.identities());
    }

    fn collect_frame_events(&mut self, sent: &CommittedTickRecord) {
        let Some((events, screens)) = self.screens.active_mut().record_events() else {
            return;
        };
        let tick = sent.endpoint.tick();
        if sent.entering {
            #[cfg(feature = "multiplayer")]
            screens[0].predicted_events.reset();
            let before = events.counts_through(tick.checked_sub(1));
            for callback in &self.definition.frames()[self.session.world().state().stage.scene] {
                for screen in screens.iter_mut() {
                    callback.enter_scene(screen, tick, &before);
                }
            }
        }
        let skip = sent.unseen_from();
        let capacity = self.definition.program().rate() as usize;
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &sent.control_emissions {
            let ahead = &screens[0].predicted_events;
            let news =
                |kind, index| index >= skip(kind) && ahead.is_news(tick, ranges, kind, index);
            events.push(
                tick,
                capacity,
                &sent.fresh_emissions,
                &sent.answered,
                &sent.departed,
                Keep::News(&news),
            );
            let screen = &mut screens[0].predicted_events;
            screen.confirm(tick);
            if screen.early {
                screen.certain(&sent.fresh_emissions, skip);
            }
            return;
        }
        events.push(
            tick,
            capacity,
            &sent.fresh_emissions,
            &sent.answered,
            &sent.departed,
            Keep::After(&skip),
        );
    }

    #[doc = harness_example!("Advance the game by the requested number of ticks.", "game.step_ticks(3).unwrap();", "assert_eq!(game.events::<Point>().len(), 3);")]
    /// # Errors
    /// A rule or transition refused one of the ticks.
    pub fn step_ticks(&mut self, count: u64) -> Result {
        for _ in 0..count {
            self.step()?;
        }
        Ok(())
    }

    #[doc = harness_example!("Advance through the requested time without waiting on a clock.", "game.step_for(seconds(2)).unwrap();", "assert_eq!(game.events::<Point>().len(), 2);")]
    /// # Errors
    /// A rule or transition refused one of the ticks.
    pub fn step_for(&mut self, time: Seconds) -> Result {
        self.step_ticks(time.ticks(self.definition.program().rate()))
    }

    #[doc = harness_example!("Advance to the first state accepted by the predicate, within the time limit.", "let start = game.digest();", "game.step_until(seconds(2), |game| Ok(game.digest() != start)).unwrap();")]
    /// # Errors
    /// The predicate was unsatisfied before the limit, or a rule or the predicate refused.
    pub fn step_until(
        &mut self,
        limit: Seconds,
        mut condition: impl FnMut(&Self) -> Result<bool>,
    ) -> Result {
        if condition(self)? {
            return Ok(());
        }
        for _ in 0..limit.ticks(self.definition.program().rate()) {
            self.step()?;
            if condition(self)? {
                return Ok(());
            }
        }
        Err(Error::refused(
            "T0501",
            format!("tick {}", self.session.world().tick()),
            "the step_until predicate was false at the time limit",
            "Check the predicate or allow more simulated time.",
        ))
    }

    #[doc = harness_example!("Return to an earlier tick in the test's retained history.", "let start = game.digest();", "game.step().unwrap();", "game.rewind(1).unwrap();", "assert_eq!(game.digest(), start);")]
    /// # Errors
    /// The requested tick is outside the retained history.
    pub fn rewind(&mut self, ticks: usize) -> Result {
        self.session.saves().storage.check_rewind()?;
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        if self.session.record().recorded_file.is_some() {
            return Err(Error::invalid(
                "recording",
                "cannot rewind a live recording",
            ));
        }
        crate::fault::quietly(|| self.session.world_mut().rewind(ticks))?;
        let tick = self.session.world().tick();
        let window = self.session.world().history_ticks().get();
        let record = self.session.record_mut();
        if let Some(recording) = &mut record.recording {
            if recording.first_tick() > tick {
                self.restart_recording_after_change()?;
            } else {
                record.displaced.rewind(recording, tick, window);
            }
        }
        self.session.controls_mut().pending_commands.clear();
        self.session.controls_mut().inputs = TickInputs::default();
        self.session.record_mut().screen_events.clear();
        let screen = self.screens.active_mut().primary_mut();
        screen.submission.outbox.get_mut().clear();
        screen.submission.replies.get_mut().clear();
        screen.submission.asked_options.get_mut().clear();
        screen.submission.requested_pause.set(None);
        let (live, storage) = self.session.checkpoint();
        storage.rewind(live.state(), tick)?;
        self.session.saves_mut().cancel();
        self.screens.active_mut().primary_mut().reset_pose_cuts();
        self.screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .drop_travelling();
        self.screens.active_mut().primary_mut().drop_kicks();
        self.publish_screen_page();
        self.record_pose_cuts();
        self.session.inbox().clear();
        if let Some(events) = self.screens.active_mut().events_mut() {
            let tick = self.session.world().tick();
            let lost_counts = events.truncate(tick);
            let restored = events.counts_through(Some(tick));
            for callback in self.definition.frames().iter().flatten() {
                for screen in self.screens.active_mut().viewers_mut() {
                    callback.rewind(screen, tick, &restored, lost_counts);
                }
            }
        }
        *self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut() = None;
        self.session.resume_controls();
        self.settle_seats();
        self.sync_input_state();
        Ok(())
    }

    #[doc = harness_example!("Count layer index builds during this test.", "assert_eq!(game.space_index_builds(), 0);")]
    /// # Panics
    /// Only if an internal space update panicked while holding its lock.
    pub fn space_index_builds(&self) -> u64 {
        let flat = self
            .session
            .world()
            .candidate()
            .derived
            .space
            .lock()
            .expect("test space")
            .builds();
        #[cfg(not(thrum_flat))]
        let flat = flat
            + self
                .session
                .world()
                .candidate()
                .derived
                .space3d
                .lock()
                .expect("test space")
                .builds();
        flat
    }

    #[doc(hidden)]
    /// Count the places worked out for things on or under a parent, in this game across ticks and pictures.
    /// A chain costs a few for each of its links in a tick or a picture, however long it is.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Loose").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.spawn((Transform2d::ORIGIN,)).unwrap();
    /// let before = game.attached_places();
    /// game.step().unwrap();
    /// assert_eq!(game.attached_places(), before);
    /// ```
    pub fn attached_places(&self) -> usize {
        self.published_view().state().hierarchy.tree.places_worked()
    }

    /// Count builds of one layer's spatial grid during this test.
    ///
    /// # Panics
    /// Only if an internal space update panicked while holding its lock.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.space_layer_builds(Layer::new("walls")), 0);
    /// ```
    pub fn space_layer_builds(&self, layer: crate::Layer) -> u64 {
        let flat = self
            .session
            .world()
            .candidate()
            .derived
            .space
            .lock()
            .expect("test space")
            .layer_builds(layer);
        #[cfg(not(thrum_flat))]
        let flat = flat
            + self
                .session
                .world()
                .candidate()
                .derived
                .space3d
                .lock()
                .expect("test space")
                .layer_builds(layer);
        flat
    }

    #[doc = harness_example!("Digest the committed world and its resources.", "let start = game.digest();", "game.set_resource(Score(2)).unwrap();", "assert_ne!(game.digest(), start);")]
    /// # Panics
    /// Only if an engine registration invariant is broken.
    pub fn digest(&self) -> u64 {
        self.session
            .world()
            .runtime()
            .world_digest(self.session.world().state(), |_, _| {})
            .expect("all SDK columns have canonical encoding")
    }

    #[doc = harness_example!("Spawn a tuple of components at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.alive(entity));")]
    /// # Errors
    /// The bundle is invalid or the world is full.
    /// # Panics
    /// Only if an internal harness rule is invoked more than once.
    pub fn spawn(&mut self, bundle: impl Spawn) -> Result<Entity> {
        let mut bundle = Some(bundle);
        self.run(move |mut entities: Entities<'_>| {
            entities.spawn(bundle.take().expect("rule runs once"))
        })
    }

    #[doc = harness_example!("Despawn this entity at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.despawn(entity).unwrap());", "assert!(!game.alive(entity));")]
    /// # Errors
    /// The edit was refused.
    pub fn despawn(&mut self, entity: Entity) -> Result<bool> {
        self.run(move |mut entities: Entities<'_>| entities.despawn(entity))
    }

    #[doc = harness_example!("Set a component at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "game.set(entity, Health(5)).unwrap();", "assert_eq!(game.get::<Health>(entity).unwrap().0, 5);")]
    /// # Errors
    /// The entity is gone or the component value was refused.
    /// # Panics
    /// Only if an internal harness rule is invoked more than once.
    pub fn set<T: crate::data::WritableComponent>(&mut self, entity: Entity, value: T) -> Result {
        self.get::<T>(entity)?;
        let mut value = Some(value);
        self.run(move |mut entities: Entities<'_>| {
            entities.insert(entity, value.take().expect("rule runs once"));
        })
    }

    #[doc = harness_example!("Read a copy of this entity's component.", "let entity = game.spawn((Health(3),)).unwrap();", "assert_eq!(game.get::<Health>(entity).unwrap().0, 3);")]
    /// # Errors
    /// The entity is gone or the component is absent.
    pub fn get<T: Component>(&self, entity: Entity) -> Result<T> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .get::<T>(entity)
    }

    #[doc = harness_example!("Read a copy of a resource in the current world.", "assert_eq!(game.resource::<Score>().unwrap().0, 0);")]
    /// # Errors
    /// The resource is absent.
    pub fn resource<T: Data>(&self) -> Result<T> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .resource::<T>()
    }

    #[doc = harness_example!("Change a registered resource at the current tick.", "game.set_resource(Score(2)).unwrap();", "assert_eq!(game.resource::<Score>().unwrap().0, 2);")]
    /// # Errors
    /// The resource is missing or the value is invalid.
    pub fn set_resource<T: Resource>(&mut self, value: T) -> Result {
        let mut value = Some(value);
        self.run(move |mut resource: ResMut<'_, T>| {
            if let Some(value) = value.take() {
                *resource = value;
            }
        })
    }

    #[doc = harness_example!("Whether this entity is still alive.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.alive(entity));")]
    pub fn alive(&self, entity: Entity) -> bool {
        self.session
            .world()
            .runtime()
            .handle(entity.stable())
            .is_some()
    }

    #[doc = harness_example!("Find all matching live entities in spawn order.", "let a = game.spawn((Health(3),)).unwrap();", "let b = game.spawn((Health(5),)).unwrap();", "assert_eq!(game.find::<With<Health>>(), [a, b]);")]
    pub fn find<F: Filter>(&self) -> Vec<Entity> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .find::<F>()
    }

    #[doc = harness_example!("Count live entities that match a filter.", "game.spawn((Health(3),)).unwrap();", "assert_eq!(game.count::<With<Health>>(), 1);")]
    pub fn count<F: Filter>(&self) -> u32 {
        u32::try_from(self.find::<F>().len()).unwrap_or(u32::MAX)
    }

    #[doc = harness_example!("Find the sole entity that matches a filter.", "let entity = game.spawn((Health(3),)).unwrap();", "assert_eq!(game.single::<With<Health>>().unwrap(), entity);")]
    /// # Errors
    /// The filter matches zero entities or more than one.
    pub fn single<F: Filter>(&self) -> Result<Entity> {
        self.session
            .world()
            .queries(&self.session.controls().inputs.roster)
            .single::<F>()
    }

    #[doc = harness_example!("Read the current phase's typed value.", "assert_eq!(game.phase::<Stage>().unwrap(), Stage::Play);")]
    /// # Errors
    /// The running scene has no phase of this type.
    pub fn phase<P: PhaseType>(&self) -> Result<P> {
        let state = self.session.world().state();
        state
            .stage
            .phase
            .and_then(|phase| {
                self.definition
                    .program()
                    .names()
                    .phase_value(state.stage.scene, phase)
            })
            .cloned()
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<P>(),
                    "no phase of that type is running",
                    "Enter a scene with the requested phase type.",
                )
            })
    }

    #[doc = harness_example!("Read the value with which the running scene was entered.", "game.go_to(Finished(8)).unwrap();", "assert_eq!(game.scene::<Finished>().unwrap().0, 8);")]
    /// # Errors
    /// The requested scene is not the running scene.
    pub fn scene<S: SceneType>(&self) -> Result<S> {
        self.session
            .world()
            .state()
            .stage
            .scene_value
            .as_ref()
            .and_then(|value| value.0.any().downcast_ref::<S>())
            .cloned()
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<S>(),
                    "this scene is not running",
                    "Check in_scene or enter the requested scene.",
                )
            })
    }

    #[doc = harness_example!("Whether a scene of this type is running.", "assert!(game.in_scene::<()>());", "assert!(!game.in_scene::<Finished>());")]
    pub fn in_scene<S: SceneType>(&self) -> bool {
        self.definition.program().names().scene::<S>()
            == Some(self.session.world().state().stage.scene)
    }

    #[doc = harness_example!("Enter the named scene immediately, without advancing a tick.", "game.go_to(Finished(8)).unwrap();", "assert_eq!(game.scene::<Finished>().unwrap().0, 8);")]
    /// # Errors
    /// The scene is not registered or its transition was refused.
    pub fn go_to<S: SceneType>(&mut self, value: S) -> Result {
        let index = self
            .definition
            .program()
            .names()
            .scene::<S>()
            .ok_or_else(|| {
                Error::refused(
                    "T0305",
                    type_name::<S>(),
                    "the requested scene was never registered",
                    "Add its description with Game::scene(..).",
                )
            })?;
        self.edit(Operation::Transition(Transition::Scene(
            index,
            Arc::new(value),
        )))
    }

    #[doc = harness_example!("Enter another phase of the running scene without advancing a tick.", "game.go_to_phase(Stage::Overtime).unwrap();", "assert_eq!(game.phase::<Stage>().unwrap(), Stage::Overtime);")]
    /// # Errors
    /// The phase does not belong to the running scene or the transition was refused.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "phase requests take a phase value like scene requests"
    )]
    pub fn go_to_phase<P: PhaseType>(&mut self, phase: P) -> Result {
        let index = self
            .definition
            .program()
            .names()
            .phase(self.session.world().state().stage.scene, &phase)
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<P>(),
                    "the running scene has no such phase",
                    "Add a phase block to the scene description.",
                )
            })?;
        self.edit(Operation::Transition(Transition::Phase(index)))
    }

    #[doc = harness_example!("Read events of this type since the preceding read.", "game.step().unwrap();", "assert_eq!(game.events::<Point>(), [Point]);", "assert!(game.events::<Point>().is_empty());")]
    pub fn events<E: Event>(&mut self) -> Vec<E> {
        self.session.inbox().take::<E>()
    }

    #[doc = harness_example!("Run one rule or closure immediately at the current tick.", "game.run(|mut score: ResMut<Score>| score.0 += 1).unwrap();", "assert_eq!(game.resource::<Score>().unwrap().0, 1);")]
    /// # Errors
    /// The rule cannot acquire its parameters, returns an error as a rule
    /// result, or proposes an invalid edit.
    ///
    /// For a rule that takes [`crate::Random`], pass the named function
    /// directly. Each call draws as that function's first run at this tick.
    ///
    /// # Panics
    /// Only if an internal harness invariant is broken.
    pub fn run<M, O: Send + 'static>(
        &mut self,
        function: impl RuleShape<M, O> + RuleFunction<M, O>,
    ) -> Result<O> {
        self.run_invocation(function.compile())
    }

    pub(in crate::game) fn run_invocation<O: Send + 'static>(
        &mut self,
        mut invocation: Invocation<O>,
    ) -> Result<O> {
        crate::simulation::steps::name(&mut invocation);
        let random_identity = invocation.random_identity()?;
        if let Some(identity) = random_identity {
            self.definition.program().rule_names.check(
                invocation.name,
                identity,
                RuleOrigin::Manual,
            )?;
            self.session
                .world()
                .check_manual(invocation.name, identity, RuleOrigin::Manual)?;
        }
        self.definition
            .program()
            .prepare_manual(&invocation, self.session.world().state())?;
        let output = Arc::new(Mutex::new(None));
        let result = Arc::clone(&output);
        let name = invocation.name;
        let signature = invocation.signature.clone();
        let identity = invocation.identity;
        let stream = invocation.stream;
        let invoke = move |context: &mut Context<'_, '_>, parts: &ReadContextParts<'_>| {
            let mut value = invocation.call(context, parts)?;
            let outcome: &mut dyn Any = &mut value;
            if let Some(outcome) = outcome.downcast_mut::<Result>() {
                std::mem::replace(outcome, Ok(()))?;
            }
            *result.lock().expect("manual result") = Some(value);
            Ok(())
        };
        self.edit(Operation::Manual(Invocation {
            name,
            signature,
            stream,
            identity,
            invoke: Box::new(invoke),
        }))?;
        if let Some(identity) = random_identity {
            self.session
                .world_mut()
                .remember_manual(name, identity, RuleOrigin::Manual);
        }
        Ok(output
            .lock()
            .expect("manual result")
            .take()
            .expect("manual rule ran"))
    }

    pub(in crate::game) fn edit(&mut self, operation: Operation) -> Result {
        let changed = self.session.apply_edit(operation)?;
        self.record_offer_notices();
        if matches!(
            self.session.world().candidate().transition,
            Some(Transition::Scene(..))
        ) {
            *self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut() = None;
            self.screens
                .active()
                .primary()
                .submission
                .requested_pause
                .set(None);
            self.session.controls_mut().inputs.pause.clear();
            self.screens
                .active_mut()
                .finish_scene(self.definition.recipe(), self.session.services().hosted);
        }
        self.session.emit_edit();
        let mut edit = self.session.outputs().take();
        if edit.entering {
            self.collect_frame_events(&edit);
        }
        self.session.inbox().collect(&mut edit.fresh_emissions);
        self.session.outputs().recycle(edit);
        if changed {
            self.session.world_mut().rebaseline();
            self.sync_input_state();
            // The ring can be fully leased by readers. In that case the
            // next draw seals the same baseline when a page becomes free.
            self.publish_screen_page();
            self.record_pose_cuts();
            self.restart_recording_after_change()?;
        }
        Ok(())
    }
}
