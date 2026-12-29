use crate::{Frame, Key, PointerCapture, Result, Seconds, frame::events::EventRing};

use crate::data::Stored;

use super::{
    TestGame,
    observation::{Contact, ScreenEvent as Raw},
};
use crate::frame::{
    standing::{Source, Standing},
    ui::{Interface, TestActivation, TestTarget},
};

/// What a scene does to its finished pictures besides a shader of the game's own.
#[derive(Clone, Copy)]
pub(super) struct Finish {
    pub(super) grade: Option<crate::Grade>,
    /// A frame function draws outlines.
    #[cfg_attr(not(thrum_play), expect(dead_code, reason = "a device draws them"))]
    pub(super) outlined: bool,
}

#[derive(Clone)]
pub(super) struct SceneView {
    pub(super) shader: Option<crate::ShaderAsset>,
    pub(super) camera: crate::Camera2d,
    pub(super) camera3d: Option<crate::Camera3d>,
    /// Whether the scene names its `Camera3d` or a frame function aims it. A 3D game shows any
    /// other scene over the sky.
    pub(super) aimed: bool,
    pub(super) sky: crate::Sky,
    #[cfg(feature = "dev")]
    pub(super) lines: crate::ids::tuning::Lines,
    /// The frame functions that take a value of the screen to change it, by its type.
    #[cfg(feature = "dev")]
    pub(super) setters: Vec<(std::any::TypeId, &'static str)>,
    pub(super) ground: Option<crate::Ground>,
    pub(super) acoustics: crate::Acoustics,
    pub(super) lens: Option<(crate::Lens, crate::frame::lens::Glass)>,
    pub(super) finish: Finish,
    pub(super) music: Option<crate::MusicAsset>,
    pub(super) background: crate::Color,
    pub(super) context: crate::InputContext,
    pub(super) lighting: Option<crate::Lighting2d>,
    /// Somebody plays here. Any pad works a scene that is all menus.
    pub(super) players: bool,
    pub(super) split: crate::Split,
    pub(super) max_particles: usize,
    pub(super) has_max_particles: bool,
    pub(super) label: &'static str,
    /// The models it names, and the scenes its screen may ask for.
    pub(super) models: Vec<crate::ModelAsset>,
    pub(super) leads: Vec<usize>,
}

/// The ticks between two pictures of a display that shows fifteen a second.
#[cfg(all(feature = "dev", thrum_play))]
pub(super) const MOST_UNSEEN: u32 = 4;

/// The pictures that build one up after a jump, for an agent that waits for it. Of the pixels of the
/// `3d` and `first-person` templates and of `examples/dale`, 1.1%, 0.9% and 0.1% are then more than 12
/// display codes from the same view after 300 pictures; 80 pictures leave 0.2%, 0.1% and none, and
/// take ten times as long (M3 Max, 24 December 2026). A paused game goes on building meanwhile, so
/// asking again later shows it finished.
#[cfg(all(feature = "dev", thrum_play))]
const BUILT_UP: u32 = 8;

impl SceneView {
    /// How high level ground lies, or none where there are hills or nothing.
    #[cfg(not(thrum_flat))]
    pub(super) fn floor(&self) -> Option<f32> {
        self.ground.as_ref()?.level().map(|_| 0.0)
    }

    /// Give the screen what this scene starts with.
    fn start(&self, screen: &mut crate::frame::ViewerScreen, viewport: Option<[f32; 2]>) {
        let mut camera = self.camera;
        if let Some(viewport) = viewport {
            camera.observe_viewport(viewport);
        }
        screen.set_value(camera);
        screen.set_value(self.lighting.unwrap_or_default());
        if let Some(camera) = self.camera3d {
            screen.set_value(camera);
            screen.set_value(self.sky);
            screen.set_value(self.acoustics.clone());
            screen.set_value(self.lens.map_or_else(crate::Lens::clean, |pair| pair.0));
            screen.set_value(self.finish.grade.unwrap_or_default());
        }
        screen.speaker.get_mut().drop_travelling();
        let looks = screen.looks.get_mut();
        looks.particles = None;
        looks.drawn3d = None;
        looks.models.still();
        // A shader's values are this screen's, and a scene entered again starts at zero.
        if screen.with_value::<crate::ShaderInputs, _>(|slot| slot.is_some()) {
            screen.set_value(crate::ShaderInputs::default());
        }
        if let Some(track) = self.music {
            let mut music =
                screen.with_value::<crate::Music, _>(|music| music.cloned().unwrap_or_default());
            music.track = track;
            screen.set_value(music);
        }
    }
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl super::Presentation {
    pub(super) fn activity(&self) -> thrum_render::runtime::PresentationActivity {
        let viewers = self.viewers();
        let moving = viewers.iter().any(|screen| {
            let looks = screen.looks.borrow();
            screen.activity.redraw
                || screen.activity.camera_moved
                || screen
                    .activity
                    .time_read
                    .load(std::sync::atomic::Ordering::Relaxed)
                || screen.input.moving()
                || screen.interface.borrow().moving()
                || !looks.bursts.is_empty()
                || looks.particles.as_ref().is_some_and(|p| {
                    !p.settled.is_empty() || !p.settled3d.is_empty() || !p.pending_emits.is_empty()
                })
        });
        let travelling = crate::sound::AudioDirector::has_pending_travelling(
            viewers.iter().map(|s| s.speaker.borrow()),
        );
        thrum_render::runtime::PresentationActivity { moving, travelling }
    }
}

impl TestGame {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn max_particle_capacity(&self) -> u32 {
        if self.presentation.effects().is_empty()
            && !self.definition.views.iter().any(|v| v.has_max_particles)
        {
            return 0;
        }
        let max = self
            .definition
            .views
            .iter()
            .map(|v| v.max_particles)
            .max()
            .unwrap_or(crate::frame::particle::DEFAULT_MAX_PARTICLES);
        u32::try_from(max).unwrap_or(u32::MAX)
    }

    /// Whether this game's scenes show a 3D world.
    pub(super) fn is_3d(&self) -> bool {
        !cfg!(thrum_flat)
            && self
                .definition
                .views
                .iter()
                .any(|view| view.camera3d.is_some())
    }

    /// The 3D camera the last picture was drawn through, in a scene that has one.
    #[cfg(all(thrum_play, feature = "dev"))]
    pub(super) fn seen_solid(&self) -> Option<crate::dev::costs::Seen> {
        let state = &self.session.world.authority.state;
        self.definition.views[state.stage.scene].camera3d?;
        let view =
            self.presentation.primary().view3d.filter(|_| {
                self.presentation.primary().shown_scene == Some(state.stage.scene_entry)
            })?;
        Some(crate::dev::costs::Seen::Solid {
            eye: view.eye,
            forward: view.forward(),
            up: view.up(),
            fov: view.fov,
        })
    }

    pub(super) fn sync_input_state(&mut self) {
        self.presentation.discard_test_picture(false);
        let state = &self.session.world.authority.state;
        self.presentation.primary_mut().input.paused(state.paused());
        let entry = state.stage.scene_entry;
        if self.session.input_scene != Some(entry) {
            self.presentation
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .take();
            *self.presentation.primary_mut().interface.get_mut() = Interface::default();
            let view = &self.definition.views[state.stage.scene];
            let context = view.context;
            self.presentation.primary_mut().set_value(context);
            self.presentation.primary_mut().input.context(context);
            // A recording has every look its player had.
            let camera = view.camera3d.filter(|_| !self.is_playing_back());
            self.presentation
                .primary_mut()
                .input
                .begin_scene(camera.and_then(crate::Camera3d::begins));
            self.session.input_scene = Some(entry);
            self.presentation.primary_mut().seats.seating.enter_scene();
        }
        self.sync_touch_bindings();
    }

    /// Keep this screen's aims for every map a rule or a frame function reads, and the maps
    /// themselves for the menu that lists them.
    pub(super) fn watch_actions(&mut self) {
        let shared = self.definition.program.input.actions();
        let local = self
            .definition
            .frames
            .iter()
            .flatten()
            .flat_map(|frame| &frame.actions);
        let input = &mut self.presentation.primary_mut().input;
        input.maps.clear();
        for map in shared.chain(local.copied()) {
            if !input.maps.iter().any(|known| known.name == map.name) {
                input.maps.push(map);
            }
        }
        input.aims.watch(input.maps.iter().copied());
        input.zooms.watch(input.maps.iter().copied());
    }

    /// The platform took the pointer for this screen, or gave it back.
    pub(super) fn pointer_captured(&mut self, captured: bool) {
        let wanted = self.wants_pointer();
        self.presentation
            .primary_mut()
            .input
            .captured(captured, wanted);
    }

    /// Say what of the picture this game gives its player to change.
    pub(super) fn describe_window(&mut self) {
        let cameras = [
            std::any::TypeId::of::<crate::Camera2d>(),
            std::any::TypeId::of::<crate::Camera3d>(),
        ];
        let mut frames = self.definition.frames.iter().flatten();
        let window = self.presentation.primary_mut().window.get_mut();
        window.shakes = frames.any(|frame| cameras.iter().any(|kind| frame.takes_screen(*kind)));
        window.lit = self
            .definition
            .views
            .iter()
            .any(|view| view.camera3d.is_some());
    }

    /// Whether an aim holds the pointer, and so reads the mouse's raw movement.
    pub(super) fn wants_raw_pointer(&self) -> bool {
        self.wants_pointer() && self.presentation.primary().input.aim_holds_mouse()
    }

    pub(super) fn sync_touch_bindings(&mut self) {
        let scene = self.published_view().state().stage.scene;
        self.presentation.primary_mut().sync_touch_bindings(
            &self.definition.frames[scene],
            self.definition.program.input.touch_bindings(),
        );
    }

    #[cfg(thrum_ui)]
    pub(super) fn has_touch_bindings(&self) -> bool {
        self.definition
            .program
            .input
            .touch_bindings()
            .any(|(_, list)| !list.is_empty())
            || self
                .definition
                .frames
                .iter()
                .flatten()
                .any(|frame| !frame.touch.is_empty())
    }

    /// Get the first player's screen in this test.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().advance(seconds(0.02)).unwrap();
    /// ```
    pub fn screen(&mut self) -> TestScreen<'_> {
        TestScreen(self)
    }

    pub(super) fn capture_request(&self) -> Option<PointerCapture> {
        self.presentation
            .primary()
            .input
            .request(self.wants_pointer())
    }

    pub(super) fn wants_pointer(&self) -> bool {
        let scene = self.published_view().state().stage.scene;
        if self.presentation.primary().interface.borrow().modal() {
            return false;
        }
        self.presentation.primary().wants_capture(
            &self.definition.frames[scene],
            self.definition.program.input.capture_bindings(),
        )
    }

    pub(crate) fn screen_key(&mut self, key: Key, pressed: bool) {
        let Some((place, down)) = self.hand_key(key, pressed) else {
            return;
        };
        self.observe_input_at(place, || Raw::Key(format!("{key:?}"), pressed));
        if down {
            self.menu_key(place, key);
        }
    }

    /// Work a modal with a key. In boxes the focus goes where a window's would, by where things stand.
    pub(super) fn menu_key(&mut self, place: usize, key: Key) {
        let viewer = if place < self.presentation.viewers().len() {
            place
        } else {
            0
        };
        #[cfg(all(
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        if let Some(to) = self.way(viewer, key) {
            self.presentation.viewers_mut()[viewer]
                .interface
                .get_mut()
                .focus = Some(to);
            return;
        }
        self.presentation.viewers_mut()[viewer]
            .interface
            .get_mut()
            .key(key);
    }

    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    fn way(&mut self, viewer: usize, key: Key) -> Option<u64> {
        let way = [Key::Left, Key::Right, Key::Up, Key::Down];
        let way = way.iter().position(|way| *way == key)?;
        let interface = self.presentation.viewers_mut()[viewer].interface.get_mut();
        let from = interface.focus.filter(|_| interface.goes_by_place(key))?;
        let ways = self.ways(viewer)?;
        let own = ways.iter().find(|(id, _)| *id == from);
        Some(own.and_then(|(_, ways)| ways[way]).unwrap_or(from))
    }

    /// Where the keys go from each control visible in the submitted picture.
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    fn ways(&self, viewer: usize) -> Option<Vec<(u64, [Option<u64>; 4])>> {
        use super::play::hosted::interface::Display;
        let interface = self.presentation.viewers()[viewer].interface.borrow();
        let extent = crate::frame::ViewRect::pixels(interface.submitted_viewport);
        Display::ways(&self.definition.theme, (extent, 1.0), &interface.submitted).ok()
    }

    /// Take a reading of this screen's pad, and work a modal with its new presses.
    pub(crate) fn screen_pad(&mut self, reading: crate::__derive::PadReading) {
        self.observe_pad(0, reading);
        for (intent, down) in self.presentation.primary_mut().input.pad(reading) {
            if down {
                self.menu_key(0, intent.key());
            }
        }
    }

    /// The screen time of the next picture. With no display, and while a tool holds the game
    /// paused, each tick supplies one interval, and reading the same tick again advances neither
    /// effects nor shader clocks.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(super) fn picture_dt(&mut self, display: f32, viewport: [f32; 2]) -> f32 {
        let held = self.presentation.primary().tool_hold.is_some()
            && self.published_view().state().paused();
        let Some(link) = &mut self.session.dev_link else {
            return display;
        };
        link.viewport = Some(viewport);
        let ticked = std::mem::take(&mut link.pending_screen_dt);
        self.presentation.primary_mut().speaker.get_mut().stepped = ticked > 0.0;
        if ticked > 0.0 || link.has_no_display() || held {
            ticked
        } else {
            display
        }
    }

    /// The host draws the last tick of a batch. If another tick comes first,
    /// consume the previous tick's events and start its effect lifetimes here.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(super) fn finish_unseen_tick(&mut self) -> Result {
        let Some(link) = &mut self.session.dev_link else {
            return Ok(());
        };
        let dt = std::mem::take(&mut link.pending_screen_dt);
        #[cfg(target_os = "macos")]
        let viewport = link
            .offscreen_extent
            .map(|extent| extent.map(|v| v as f32))
            .or(link.viewport);
        #[cfg(not(target_os = "macos"))]
        let viewport = link.viewport;
        self.presentation.primary_mut().speaker.get_mut().stepped = dt > 0.0;
        if dt > 0.0 {
            if !self.publish_screen_page() {
                return Err(crate::Error::invalid(
                    "screen",
                    "no current publication is available",
                ));
            }
            self.draw_sample(dt, Some(1.0), viewport)?;
            self.submit_screen_picture();
            #[cfg(target_os = "macos")]
            if let Some(link) = &mut self.session.dev_link {
                link.unseen_ticks += 1;
            }
        }
        Ok(())
    }

    /// A 3D picture is built up from the ones before it. With no display, and after more ticks than a
    /// slow one skips, what the last picture showed says nothing about this one, so start the build
    /// again, and keep a waiting picture until it is whole. A picture a few ticks on is drawn tick by
    /// tick instead, as a player sees it. A `fresh` one starts again on every device.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(super) fn cut_after_unseen_ticks(&mut self) -> Result {
        let solid = self.is_3d();
        // A picture whose costs were asked for is the one its ticks were run for, so it does not wait.
        let link = self
            .session
            .dev_link
            .as_mut()
            .filter(|link| solid && !link.costs.armed());
        let Some(link) = link else {
            return Ok(());
        };
        let alone = link.has_no_display();
        let fresh = link.picture.is_some() && std::mem::take(&mut link.fresh);
        if !alone && !fresh {
            return Ok(());
        }
        let builds_up = self.presentation.look().drawn().builds_up_over_frames();
        let far = link.picture_steps >= MOST_UNSEEN;
        if link.picture.is_some() && (far || fresh) && !link.walking {
            // The walkers' ways are drawn as the last of the ticks leaves them, so they are run first.
            link.walking = builds_up
                && !fresh
                && !link.shows().minds
                && link.picture_steps <= BUILT_UP
                && link.unseen_ticks == 0;
            if !link.walking {
                let steps = std::mem::take(&mut link.picture_steps);
                self.dev_step(steps)?;
            }
        }
        let link = self.session.dev_link.as_mut().expect("attached tool");
        if fresh || link.unseen_ticks >= MOST_UNSEEN {
            self.presentation.primary_mut().view3d_cuts += 1;
            link.settling = if builds_up { BUILT_UP } else { 0 };
        }
        link.unseen_ticks = 0;
        Ok(())
    }

    pub(super) fn submit_screen_picture(&mut self) {
        self.commit_camera();
        for screen in self.presentation.viewers_mut() {
            screen.looks.get_mut().submitted(screen.seconds);
        }
        self.observe_input(|| Raw::Submit);
        self.apply_screen_interface();
    }

    pub(super) fn submit_screen_interface(&mut self) {
        // A test screen's advance shows its picture to the rig as a window's
        // submission does: the damping carries on from it.
        self.commit_camera();
        self.observe_input(|| Raw::SubmitInterface);
        self.apply_screen_interface();
    }

    fn apply_screen_interface(&mut self) {
        for viewer in 0..self.presentation.viewers().len() {
            self.submit_interface(viewer);
        }
    }

    fn submit_interface(&mut self, viewer: usize) {
        self.presentation.viewers_mut()[viewer]
            .interface
            .get_mut()
            .submit();
        // A window's own layout says what of a menu stands beyond the picture. Without one, this does.
        #[cfg(all(
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        if !self.session.hosted
            && self.presentation.viewers_mut()[viewer]
                .interface
                .get_mut()
                .strays()
            && let Some(ways) = self.ways(viewer)
        {
            let interface = self.presentation.viewers_mut()[viewer].interface.get_mut();
            interface.laid_out(|id| ways.iter().any(|(own, _)| *own == id));
        }
        let screen = &mut self.presentation.viewers_mut()[viewer];
        let interface = screen.interface.get_mut();
        let wish = interface.draft_pause;
        let changed = wish != interface.owns_pause;
        if changed {
            interface.owns_pause = wish;
        }
        let context = if interface.modal() {
            crate::InputContext::MODAL
        } else {
            screen.value::<crate::InputContext>().unwrap_or_default()
        };
        let player = screen.player.unwrap_or(crate::Player::FIRST);
        let hands = &mut self.presentation.primary_mut().input;
        let input = if viewer == 0 {
            hands
        } else {
            let Some(seat) = hands.friends.iter_mut().find(|f| f.player == player) else {
                return;
            };
            &mut seat.input
        };
        if changed {
            input.paused_here(wish);
        }
        input.context_here(context);
        if viewer != 0 {
            self.ask_hold(viewer, wish, changed);
            return;
        }
        if self.presentation.viewers().len() == 1 {
            let input = &mut self.presentation.primary_mut().input;
            if changed {
                input.paused(wish);
            }
            input.context(context);
        }

        self.sync_touch_bindings();
        if self.ask_hold(viewer, wish, changed) {
            self.observe_input(|| Raw::Queued {
                command: None,
                replies: 0..0,
                scene: false,
                pause: None,
                hold: Some(wish),
            });
        }
    }

    /// The player whose modal this screen's hold is, where that player may pause.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            clippy::unnecessary_wraps,
            reason = "in a match not everybody may pause"
        )
    )]
    fn hold_player(&self) -> Option<crate::Player> {
        #[cfg(feature = "multiplayer")]
        if self.session.match_screen.is_some() {
            use super::multiplayer::Pausing;
            let player = self.my_player().ok()?;
            let pausing = self
                .definition
                .multiplayer
                .as_ref()
                .map_or(Pausing::Nobody, |options| options.pausing);
            let may =
                pausing == Pausing::Anyone || (pausing == Pausing::Host && player.seat() == 0);
            return may.then_some(player);
        }
        Some(self.first_here())
    }

    /// Ask for this screen's modal hold while the world's record of it differs
    /// from what the picture shows: at once on a change, and again every
    /// `HOLD_ASK_TICKS` committed ticks, so a request lost to a reset or a
    /// reconnect, or a hold ended by a scene change, is made good.
    fn ask_hold(&mut self, viewer: usize, wish: bool, changed: bool) -> bool {
        const HOLD_ASK_TICKS: u64 = 20;
        // A trip has already been recorded with its pause requests. Keep
        // the latest submitted wish for comparison with the returned world.
        #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
        if self.session.world.present().is_none() {
            self.presentation.viewers_mut()[viewer]
                .submission
                .pending_hold = Some(wish);
            return false;
        }
        let Some(player) = (if viewer == 0 {
            self.hold_player()
        } else {
            self.presentation.viewers()[viewer].player
        }) else {
            return false;
        };
        let held = self.session.world.authority.state.holds_pause(player);
        let tick = self.committed_tick();
        let ask = crate::runtime::PauseAsk::Hold(wish);
        let queued = self
            .session
            .inputs
            .pause
            .iter()
            .any(|request| request.player == player && request.ask == ask);
        let interface = self.presentation.viewers_mut()[viewer].interface.get_mut();
        if wish == held {
            interface.asked_hold = None;
            return false;
        }
        let due = changed
            || interface.asked_hold.is_none_or(|(asked, at)| {
                asked != wish || tick >= at.saturating_add(HOLD_ASK_TICKS)
            });
        if !due || queued {
            return false;
        }
        interface.asked_hold = Some((wish, tick));
        self.request_pause_for(player, ask);
        true
    }

    pub(super) fn draw(&mut self, dt: f32) -> Result {
        if !self.publish_screen_page() {
            return Err(crate::Error::invalid(
                "screen",
                "no current publication is available",
            ));
        }
        self.draw_sample(dt, None, None).map(drop)
    }

    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    fn record_pending_command_waits(&mut self) {
        let state = &self.session.world.authority.state;
        let screen = self.presentation.primary_mut();
        if !state.paused() {
            screen.warned_commands.clear();
            return;
        }
        for command in &state.commands {
            if self.definition.program.paused_command_reader(
                state.stage.scene,
                state.stage.phase,
                command.kind(),
            ) {
                continue;
            }
            // Keep the send's allocation alive while its identity is in this table.
            if let std::collections::hash_map::Entry::Vacant(entry) =
                screen.warned_commands.entry(command.send_identity())
            {
                entry.insert(command.clone());
                let message = format!(
                    "{}: the command is waiting for the game to resume. To read it during the pause, use .even_when_paused() on its rule.",
                    command.name()
                );
                if self.session.hosted {
                    eprintln!("{message}");
                }
                screen.diagnostics.push(message);
            }
        }
    }

    /// Tell the maker once that a blow which stops the world stops a match for everybody.
    #[cfg(feature = "multiplayer")]
    fn tell_of_hit_stop(&mut self) {
        let pause = self.session.world.authority.state.pause.as_ref();
        if self.session.match_screen.is_none()
            || self.presentation.primary().prediction.whole.on()
            || !pause.is_some_and(|pause| pause.still > 0 || pause.stood)
            || !self.presentation.primary_mut().told.insert("hit stop")
        {
            return;
        }
        let message = "stop.hold(..) holds the world for everybody in this match, and the others see it a round trip late, as a jerk. In a match, use a kick and a flash on the screens of the two who fight.";
        if self.session.hosted {
            crate::notice::say(message);
        }
        self.presentation
            .primary_mut()
            .diagnostics
            .push(message.to_owned());
    }

    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    pub(super) fn record_offer_notices(&mut self) {
        use crate::input::offer::OfferNotice;
        for notice in self.session.world.candidate.offer_notices.drain(..) {
            let message = match notice {
                OfferNotice::Waiting(name) => format!(
                    "{name}: the answer is waiting for the game to resume. To read it during the pause, call accept on admission in an eligible rule marked .even_when_paused()."
                ),
                OfferNotice::LostUnread(name) => format!(
                    "{name}: the choice was lost unread. Call accept in an unfiltered scene rule on resume or in an eligible rule marked .even_when_paused() on admission. Phase blocks, during, every and when still apply with .even_when_paused()."
                ),
            };
            if self.session.hosted {
                eprintln!("{message}");
            }
            self.presentation.primary_mut().diagnostics.push(message);
        }
    }

    /// Whether the screen has asked for something that only a tick can admit.
    #[cfg(any(
        feature = "dev",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) fn screen_waits(&self) -> bool {
        self.presentation
            .primary()
            .submission
            .requested_scene
            .borrow()
            .is_some()
            || self.session.saves.restore.is_some()
            || !self
                .presentation
                .primary()
                .submission
                .outbox
                .borrow()
                .is_empty()
            || !self
                .presentation
                .primary()
                .submission
                .replies
                .borrow()
                .is_empty()
            || !self.session.inputs.roster.is_empty()
            || !self.session.inputs.settings.is_empty()
    }

    pub(super) fn publish_screen_page(&mut self) -> bool {
        if !self.session.world.publish_current() {
            return false;
        }
        self.observe_publication();
        true
    }

    pub(super) fn observe_publication(&mut self) {
        let Some(page) = self.session.world.runtime.latest() else {
            return;
        };
        if !std::sync::Arc::ptr_eq(&page, &self.presentation.published().current().page) {
            let world = self.session.outputs.seal(
                &self.session.world.authority,
                &self.session.world.runtime,
                page,
            );
            self.presentation.accept_publication(world);
        }
    }

    fn seal_picture(&mut self) {
        self.observe_publication();
        #[cfg(feature = "multiplayer")]
        {
            let confirmed = self
                .session
                .unconfirmed
                .last_confirmed()
                .and_then(|tick| self.session.world.state_at(tick));
            self.presentation
                .confirm(confirmed.map(|state| self.session.outputs.confirmed(state)));
        }
    }

    /// Pass on what the frame functions asked of the pause switch, unless a tool has the switch.
    fn ask_for_pause(&mut self) -> Option<bool> {
        let pause = self
            .presentation
            .primary()
            .submission
            .requested_pause
            .take()?;
        if let Some(own) = &mut self.presentation.primary_mut().tool_hold {
            *own = pause;
            return None;
        }
        self.presentation.primary_mut().input.paused(pause);
        self.request_pause(crate::runtime::PauseAsk::Switch(pause));
        Some(pause)
    }

    /// Write what the frame functions saved, and what the player chose.
    fn keep_what_was_asked(&mut self) -> Result {
        let saves = std::mem::take(
            self.presentation
                .primary_mut()
                .submission
                .save_requests
                .get_mut(),
        );
        // The public save controls are available only to the initial local player.
        if !saves.is_empty() && self.input_roster().get(crate::Player::FIRST).is_some() {
            self.save_committed_requests(&saves);
        }
        #[cfg(feature = "multiplayer")]
        for (slot, reason) in self
            .presentation
            .primary_mut()
            .submission
            .match_saves
            .refused
            .get_mut()
            .drain(..)
        {
            self.session.saves.storage.fail(slot.name(), reason);
        }
        self.persist_settings()?;
        self.persist_bindings();
        Ok(())
    }

    fn accept_submission(&mut self, dt: f32) -> Result<Option<bool>> {
        self.keep_what_was_asked()?;
        self.move_camera_on(dt);
        self.grant_seat_wishes();
        let requested = self.ask_for_pause();
        Ok(requested)
    }

    fn move_camera_on(&mut self, dt: f32) {
        for screen in self.presentation.viewers_mut() {
            if let Some(mut camera) = screen.value::<crate::Camera2d>() {
                camera.advance(dt);
                screen.set_value(camera);
            }
        }
    }

    fn prepare_session_picture(&mut self) {
        self.record_pending_command_waits();
        #[cfg(feature = "multiplayer")]
        self.tell_of_hit_stop();
        self.prepare_save_picture();
        #[cfg(feature = "multiplayer")]
        {
            self.prepare_lobby_picture();
            self.presentation
                .primary_mut()
                .session
                .observe(&self.session.connection);
        }
    }

    pub(super) fn draw_sample(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
    ) -> Result<f32> {
        self.draw_sample_with(dt, sample_alpha, viewport, |_| {})
    }

    // Resolve session-dependent inputs once. While the rules are away the
    // display can submit more pictures, each based on the same endpoint.
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(super) fn prepare_lent_display(&mut self) {
        self.prepare_session_picture();
        self.seal_picture();
        #[cfg(not(thrum_flat))]
        {
            self.presentation.arrange(&self.definition);
            for viewer in 0..self.presentation.viewers().len() {
                self.project_looks(viewer);
            }
        }
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(super) fn settle_lent_display(&mut self) -> Result {
        if self.presentation.take_lent_picture() {
            for viewer in 0..self.presentation.viewers().len() {
                if let Some(wish) = self.presentation.viewers_mut()[viewer]
                    .submission
                    .pending_hold
                    .take()
                {
                    self.ask_hold(viewer, wish, false);
                }
            }
            self.gather_submissions();
            self.session.inputs.settings.append(
                self.presentation
                    .primary_mut()
                    .submission
                    .asked_options
                    .get_mut(),
            );
            self.keep_what_was_asked()?;
            self.grant_seat_wishes();
            self.ask_for_pause();
        }
        Ok(())
    }

    /// The seat list must be final before the host lends cooked rigs,
    /// including the first frame a new player can see.
    pub(super) fn draw_sample_with(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        lend: impl FnOnce(&mut [crate::frame::ViewerScreen]),
    ) -> Result<f32> {
        self.observe_input(|| Raw::Draw {
            dt,
            alpha: sample_alpha,
            viewport,
            layout: None,
        });
        #[cfg(feature = "dev")]
        let _listens = self.listen_to_picture();
        #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
        if self.session.world.present().is_none() {
            self.presentation.note_lent_picture();
            let alpha = self.draw_viewers(dt, sample_alpha, viewport, lend)?;
            self.move_camera_on(dt);
            return Ok(alpha);
        }
        let queues = self.queues_before_frame();
        self.prepare_session_picture();
        self.seal_picture();
        let alpha = self.draw_viewers(dt, sample_alpha, viewport, lend)?;
        // What the menu changed about the world goes to its next tick.
        self.session.inputs.settings = std::mem::take(
            self.presentation
                .primary_mut()
                .submission
                .asked_options
                .get_mut(),
        );
        self.tell_idle();
        let requested = self.accept_submission(dt)?;
        if let Some(queues) = queues {
            self.observe_frame_outputs(&queues, requested);
        }
        Ok(alpha)
    }
    pub(super) fn driver(&mut self) -> super::FrameDriver<'_> {
        super::FrameDriver {
            viewer: 0,
            definition: &self.definition,
            presentation: &mut self.presentation,
            hosted: self.session.hosted,
        }
    }
}
#[cfg(not(thrum_flat))]
impl super::FrameDriver<'_> {
    /// A frame can select a new look. Its only sources are the screen
    /// device and the controls that came with this picture.
    pub(super) fn camera_turn(&self, camera: Option<&crate::Camera3d>) -> Option<[f32; 2]> {
        Self::turn_for(&self.presentation.viewers()[self.viewer], camera)
    }

    fn turn_for(
        screen: &crate::frame::ViewerScreen,
        camera: Option<&crate::Camera3d>,
    ) -> Option<[f32; 2]> {
        let look = camera?.look?;
        let input = &screen.input;
        if !look.is_read(input) {
            return None;
        }
        let sampled = screen
            .turns
            .iter()
            .find(|t| t.map == look.map && t.field == look.field);
        let crate::Aim { yaw, pitch } = sampled
            .and_then(|t| {
                t.chosen
                    .or_else(|| (!input.speaks() || t.replay).then_some(t.current).flatten())
            })
            .unwrap_or_else(|| look.on_device(input))
            .within(look.limits);
        Some(
            [yaw.turns_f32(), pitch.signed_turns().float()]
                .map(|turns| turns * std::f32::consts::TAU),
        )
    }
}

impl super::FrameDriver<'_> {
    #[cfg(not(thrum_flat))]
    pub(super) fn placed(&self) -> Standing<'_> {
        self.presentation.viewers()[self.viewer].standing(
            &self.presentation.published().current().context,
            self.presentation.published().slots(),
        )
    }

    #[cfg(not(thrum_flat))]
    /// Bind one published column, then visit only live slots.
    pub(super) fn all_with<C: crate::Component>(
        &self,
    ) -> Vec<(thrum_core::Handle, crate::Entity, C)> {
        let page = &self.presentation.published().current().page;
        let mut found = Vec::new();
        let column = page.bind::<Stored<C>>();
        if column.is_selected() {
            page.visit(|handle, id| {
                if let Some(value) = column.current(handle) {
                    found.push((handle, crate::Entity(id.0), value.0.clone()));
                }
            });
        }
        found
    }

    pub(super) fn render(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        world_is_theirs: bool,
    ) -> Result<f32> {
        let published = self.presentation.published().current().clone();
        let state = &*published.context;
        let confirmed = published.confirmed_context.as_deref();
        let page = published.page;
        let entry = state.stage.scene_entry;
        let entering = self.presentation.viewers()[self.viewer].shown_scene != Some(entry);
        #[cfg(not(thrum_flat))]
        let turn = if entering {
            self.camera_turn(self.definition.views[state.stage.scene].camera3d.as_ref())
        } else {
            self.camera_turn(self.presentation.viewers()[self.viewer].value().as_ref())
        };
        let (inputs, screens) = self.presentation.frame_inputs();
        #[cfg(feature = "dev")]
        let mut inputs = inputs;
        let world = inputs.published().slots();
        let screen = &mut screens[self.viewer];
        #[cfg(feature = "multiplayer")]
        screen.prediction.draw(dt);
        screen.looks.get_mut().fit(world);
        let effective_viewport = viewport.or(screen.test_window);
        screen.interface.get_mut().draft_viewport = effective_viewport;
        if entering {
            self.definition.views[state.stage.scene].start(screen, effective_viewport);
            #[cfg(feature = "dev")]
            inputs.retune(|tuned, look| {
                tuned.again(&self.definition.program, state.stage.scene, screen, look);
            });
            screen.shown_scene = Some(entry);
        } else if let Some(viewport) = effective_viewport
            && let Some(mut camera) = screen.value::<crate::Camera2d>()
            && camera.observe_viewport(viewport)
        {
            screen.set_value(camera);
        }
        #[cfg(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        let previous_view = (
            screen.view3d,
            screen
                .value::<crate::Camera2d>()
                .map(|camera| camera.view()),
        );
        let committed = page.id().tick;
        if screen.last_page != Some((page.id(), page.timeline())) {
            screen.since_tick = 0.0;
        }
        screen.clocks_go_on(dt);
        let rate = self.definition.program.rate();
        let tick = state.shown_tick(committed, rate);
        let adjacent = !state.rules_wait() && page.previous_id().is_some();
        let alpha = sample_alpha.unwrap_or_else(|| screen.way_through(tick));
        let alpha = state.way_through(alpha);
        let frame = Frame::sample(tick, alpha, adjacent, screen.seconds, dt);
        // A test's picture stands for all of its tick, whatever time it is given, so it reads what the
        // tick told. A host says how far on the way its picture is.
        let behind = sample_alpha.map_or(0.0, |_| frame.behind.into());
        screen.shader_clocks = [frame.seconds(), frame.in_scene()];
        let empty = EventRing::default();
        let frame_scene = state.stage.scene;
        #[cfg(feature = "multiplayer")]
        let frame_scene = if matches!(screen.session.state, crate::SessionState::Closed { .. }) {
            self.definition
                .program
                .names()
                .scene::<crate::Lobby>()
                .unwrap_or(frame_scene)
        } else {
            frame_scene
        };
        // The rig settles before the frame functions, so a centre or view read
        // in one is this picture's before any shake. A teleport stays pending
        // until a picture shows it.
        let level_bounds = Some(
            crate::Level2d::view(
                &state.environment.level_built.0,
                &[],
                state.environment.level.count(),
                None,
                crate::Num::ratio(1, u64::from(rate)),
            )
            .bounds(),
        );
        #[cfg(not(thrum_flat))]
        let alone = screen.snap_camera || entering;
        #[cfg(not(thrum_flat))]
        let went = screen.world_went(frame, page.timeline());
        #[cfg(not(thrum_flat))]
        let view = &self.definition.views[state.stage.scene];
        #[cfg(not(thrum_flat))]
        let picture3d = view.camera3d.map(|_| super::camera3d::Picture {
            state,
            index: world,
            rate,
            turn,
            alpha,
            dt,
            viewport: effective_viewport,
            ground: view.floor(),
            cut: alone,
            snap: alone || (dt <= 0.0 && !screen.keep_camera),
            went: went.filter(|_| !alone),
        });
        #[cfg(thrum_flat)]
        let space = false;
        let settled = super::camera::settle_before_frame(
            screen,
            state,
            world,
            alpha,
            dt,
            entering,
            rate,
            effective_viewport,
            level_bounds,
        );
        #[cfg(not(thrum_flat))]
        let settled3d =
            picture3d.and_then(|picture| super::camera3d::settle_before_frame(screen, picture));
        screen.draw(
            &self.definition.frames[frame_scene],
            crate::frame::Picture {
                world: state,
                confirmed,
                names: self.definition.program.names(),
                events: inputs.events().unwrap_or(&empty),
                reached: crate::frame::events::reached(committed, behind),
                frame,
                index: world,
                page: &page,
                alpha,
                saves: (
                    inputs.saves(),
                    &self.definition.program.content,
                    &self.definition.program.prefabs,
                ),
                offered: crate::frame::menu::Offered {
                    local: inputs.local_settings(),
                    shared: &self.definition.shared_settings,
                    world_is_theirs,
                },
            },
        )?;
        // A frame function that edited the rig, cut, retargeted or shook lands
        // in the picture that made the call.
        super::camera::finish_after_frame(
            settled,
            screen,
            state,
            world,
            alpha,
            dt,
            rate,
            effective_viewport,
            level_bounds,
        );
        #[cfg(not(thrum_flat))]
        let space = picture3d.is_some();
        #[cfg(not(thrum_flat))]
        if let Some(mut picture) = picture3d {
            // A frame function can name another look.
            picture.turn = Self::turn_for(screen, screen.value().as_ref());
            super::camera3d::finish_after_frame(settled3d, screen, picture);
        }
        // Before anything that is drawn in a hand or beside one.
        #[cfg(not(thrum_flat))]
        self.draw_figures(&page, alpha, tick.dt().float(), effective_viewport);
        let max_particles = self.definition.views[frame_scene].max_particles;
        #[cfg(not(thrum_flat))]
        self.settle_drawn3d([alpha, dt], effective_viewport, max_particles);
        let (inputs, screens) = self.presentation.frame_inputs();
        settle_drawing(
            &mut screens[self.viewer],
            effective_viewport,
            (!space).then_some(max_particles),
            inputs.effects(),
        );
        self.settle_labels([alpha, dt], effective_viewport);
        #[cfg(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        {
            let screen = &mut self.presentation.viewers_mut()[self.viewer];
            screen.activity.camera_moved = entering
                || previous_view
                    != (
                        screen.view3d,
                        screen
                            .value::<crate::Camera2d>()
                            .map(|camera| camera.view()),
                    );
        }
        self.gather_picture(&page, alpha, dt);
        Ok(alpha)
    }
    fn gather_picture(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32, dt: f32) {
        report_sprite_limit(
            &mut self.presentation.viewers_mut()[self.viewer],
            self.hosted,
        );
        self.presentation.viewers_mut()[self.viewer].seal_dressing(alpha);
        self.presentation.viewers_mut()[self.viewer].drawn_alpha = Some(alpha);
        if self.viewer + 1 == self.presentation.viewers().len() {
            finish_sound(self.presentation, [alpha, dt], self.hosted);
        }
        self.gather_lights(page, alpha);
        #[cfg(not(thrum_flat))]
        self.gather_lamps(page, alpha);
        if !self.hosted {
            self.gather_sprite_poses(page, alpha);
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
pub struct TestScreen<'t>(pub(super) &'t mut TestGame);

impl TestScreen<'_> {
    /// Offer a physical key transition to the screen.
    ///
    /// ```
    /// use thrum::{Game, Key, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().key(Key::D, true);
    /// ```
    pub fn key(&mut self, key: Key, pressed: bool) {
        self.0.screen_key(key, pressed);
    }

    /// Press and release a pad button, as one press, for example to work a modal by pad.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad(Pad::SOUTH);
    /// ```
    pub fn pad(&mut self, button: crate::Pad) {
        self.pad_hold(button, true);
        self.pad_hold(button, false);
    }

    /// Hold or release a pad button. A trigger held reads as fully pressed.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_hold(Pad::NORTH, true);
    /// ```
    pub fn pad_hold(&mut self, button: crate::Pad, held: bool) {
        let mut reading = self.connected_pad();
        if let Some(axis) = button.axis().filter(|axis| *axis >= 4) {
            reading.axes[axis] = if held { 1.0 } else { 0.0 };
        }
        if let Some(index) = button.button() {
            reading.set(index, held);
        }
        self.0.screen_pad(reading);
    }

    /// Push a pad stick, `Pad::LEFT_STICK` or `Pad::RIGHT_STICK`, to `x` and `y` from −1 to 1, up positive.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_stick(Pad::LEFT_STICK, 0.0, -1.0);
    /// ```
    pub fn pad_stick(&mut self, stick: crate::Pad, x: f32, y: f32) {
        let mut reading = self.connected_pad();
        let first = match stick.name() {
            "LEFT_STICK" => 0,
            "RIGHT_STICK" => 2,
            _ => return,
        };
        reading.axes[first] = x;
        reading.axes[first + 1] = y;
        self.0.screen_pad(reading);
    }

    /// Move one pad axis: a stick's axis from −1 to 1, or a trigger's travel from 0 to 1.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_axis(Pad::RIGHT_TRIGGER, 0.75);
    /// ```
    pub fn pad_axis(&mut self, axis: crate::Pad, value: f32) {
        let mut reading = self.connected_pad();
        if let Some(axis) = axis.axis() {
            reading.axes[axis] = value;
        }
        self.0.screen_pad(reading);
    }

    /// Connect or disconnect this screen's pad.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_connected(true);
    /// ```
    pub fn pad_connected(&mut self, connected: bool) {
        let reading = crate::__derive::PadReading {
            connected,
            ..self.0.presentation.primary().input.pad.raw
        };
        self.0.screen_pad(if connected {
            reading
        } else {
            crate::__derive::PadReading::default()
        });
    }

    fn connected_pad(&self) -> crate::__derive::PadReading {
        crate::__derive::PadReading {
            connected: true,
            ..self.0.presentation.primary().input.pad.raw
        }
    }

    /// Take the rumble pulses this screen's pad received since the last call.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().rumbles().is_empty());
    /// ```
    pub fn rumbles(&mut self) -> Vec<crate::RumblePulse> {
        crate::frame::pad::take_rumble(&self.0.presentation.primary().input.remap)
    }

    /// The prompts in the current picture, each with the device whose glyph it shows.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().prompts().is_empty());
    /// ```
    pub fn prompts(&mut self) -> Vec<(crate::Device, String)> {
        use crate::frame::ui::Element;
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        self.0
            .presentation
            .primary()
            .interface
            .borrow()
            .submitted
            .iter()
            .flat_map(|group| &group.elements)
            .filter_map(|element| match element {
                Element::Prompt(prompt) => Some((prompt.device, prompt.label.clone())),
                _ => None,
            })
            .collect()
    }

    /// Make this screen one to touch, as a phone's is: it shows the touch controls, and its prompts
    /// say how to touch until the player uses something else.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_screen();
    /// ```
    pub fn touch_screen(&mut self) {
        self.0.presentation.primary_mut().input.show_touch();
    }

    /// Set the virtual touch viewport size and safe-area insets `[left, top, right, bottom]` in points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_viewport([393.0, 852.0], [0.0, 59.0, 0.0, 34.0]);
    /// ```
    pub fn touch_viewport(&mut self, size: [f32; 2], insets: [f32; 4]) {
        self.0.sync_touch_bindings();
        self.0.observe_input(|| Raw::Viewport(size, insets));
        self.0
            .presentation
            .primary_mut()
            .input
            .touch
            .set_viewport(size, insets);
    }

    /// Begin a touch contact at `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// ```
    pub fn touch_down(&mut self, id: u64, x: f32, y: f32) {
        self.0.sync_touch_bindings();
        self.0
            .observe_input(|| Raw::Down(Contact::Touch(id), [x, y].map(f64::from)));
        self.0
            .presentation
            .primary_mut()
            .input
            .touch_down(id, [x, y]);
    }

    /// Move an active touch contact to `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_move(1, 140.0, 500.0);
    /// ```
    pub fn touch_move(&mut self, id: u64, x: f32, y: f32) {
        self.0
            .observe_input(|| Raw::Move(Contact::Touch(id), [x, y].map(f64::from)));
        self.0
            .presentation
            .primary_mut()
            .input
            .touch_move(id, [x, y]);
    }

    /// End an active touch contact at `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_up(1, 100.0, 500.0);
    /// ```
    pub fn touch_up(&mut self, id: u64, x: f32, y: f32) {
        self.0
            .observe_input(|| Raw::Up(Contact::Touch(id), Some([x, y].map(f64::from))));
        self.0.presentation.primary_mut().input.touch_up(id);
    }

    /// Cancel an active touch contact.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_cancel(1);
    /// ```
    pub fn touch_cancel(&mut self, id: u64) {
        self.0.observe_input(|| Raw::Cancel(Contact::Touch(id)));
        self.0.presentation.primary_mut().input.touch_cancel(id);
    }

    /// Read the active virtual stick's center in screen points, or `None` when hidden.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().touch_stick_position(), None);
    /// ```
    pub fn touch_stick_position(&self) -> Option<[f32; 2]> {
        self.0
            .presentation
            .primary()
            .input
            .touch
            .stick
            .map(|stick| stick.center)
    }

    /// Read the virtual stick's outer radius in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().touch_stick_radius() > 0.0);
    /// ```
    pub fn touch_stick_radius(&self) -> f32 {
        self.0.presentation.primary().input.touch.stick_radius()
    }

    /// Read the center of a drawn touch button in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().touch_button_center("Jump"), None);
    /// ```
    pub fn touch_button_center(&mut self, label: &str) -> Option<[f32; 2]> {
        self.0.sync_touch_bindings();
        self.0
            .presentation
            .primary()
            .input
            .touch
            .button_center(label)
    }

    /// Sample relative pointer motion.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().move_pointer(5.0, 0.0);
    /// ```
    pub fn move_pointer(&mut self, dx: f32, dy: f32) {
        self.0.observe_input(|| Raw::Motion([dx, dy]));
        self.0
            .presentation
            .primary_mut()
            .input
            .pointer([dx, dy], 0.0);
        self.0.presentation.primary_mut().input.movement([dx, dy]);
    }

    /// Read where a heading or aim looks on this screen now, ahead of the tick that will admit it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] struct Walk { #[bind(Mouse::look())] look: Aim }
    /// fn read(_: Inputs<'_, Walk>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.screen().pointer_captured(true);
    /// game.screen().move_pointer(0.0, -100.0);
    /// assert!(game.screen().look(Walk::LOOK).direction().y > 0);
    /// ```
    pub fn look<A: crate::__derive::ScreenActions, T: crate::__derive::Look>(
        &self,
        action: crate::Action<A, T>,
    ) -> crate::Aim {
        self.0.live_look(&crate::frame::aim::LiveLook::of(action))
    }

    /// Turn the wheel of this screen's mouse by so many notches, away from the player for a positive number, or
    /// move two fingers over its trackpad as far.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// game.screen().wheel(3.0);
    /// assert!(game.screen().zoom(View::ZOOM).times() > num(1.3));
    /// ```
    pub fn wheel(&mut self, notches: f32) {
        let up = f64::from(notches) * crate::frame::zoom::NOTCH;
        self.0.observe_input(|| Raw::Scroll([0.0; 2], [0.0, up]));
        self.0.presentation.primary_mut().input.wheel(up);
    }

    /// Move two fingers on this screen's trackpad apart to so many times as far, or together below 1. For the
    /// fingers on a touch screen, move two with [`Self::touch_move`].
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// game.screen().pinch(0.5);
    /// assert_eq!(game.screen().zoom(View::ZOOM).times(), num(0.5));
    /// ```
    pub fn pinch(&mut self, times: f32) {
        self.0
            .observe_input(|| Raw::Pinch([0.0; 2], f64::from(times)));
        self.0
            .presentation
            .primary_mut()
            .input
            .pinch(f64::from(times));
    }

    /// Read how far in this screen's player has gone, ahead of the tick that will admit it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// assert_eq!(game.screen().zoom(View::ZOOM), Zoom::default());
    /// ```
    pub fn zoom<A: crate::__derive::ScreenActions>(
        &self,
        action: crate::Action<A, crate::Zoom>,
    ) -> crate::Zoom {
        crate::frame::pad::field_of(action)
            .and_then(|field| {
                let map = crate::names::type_name::<A>();
                self.0
                    .presentation
                    .primary()
                    .input
                    .zooms
                    .value(map, field.name)
            })
            .unwrap_or_default()
    }

    /// Inspect the requested capture transition.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().pointer_capture(), None);
    /// ```
    pub fn pointer_capture(&mut self) -> Option<PointerCapture> {
        self.0.capture_request()
    }

    /// Report a platform capture transition to the screen.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pointer_captured(true);
    /// ```
    pub fn pointer_captured(&mut self, captured: bool) {
        self.0.observe_input(|| Raw::Captured(captured));
        self.0.pointer_captured(captured);
    }

    /// Offer a pointer click, with the option for the platform to capture on that gesture.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pointer_click(true);
    /// ```
    pub fn pointer_click(&mut self, gesture_capture: bool) {
        if gesture_capture && self.0.capture_request() == Some(PointerCapture::Acquire) {
            self.pointer_captured(true);
        } else {
            self.key(Key::MouseLeft, true);
            self.key(Key::MouseLeft, false);
        }
    }

    /// Read the sounds this screen's pictures started since the last read, in the order said.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().sounds().is_empty());
    /// ```
    pub fn sounds(&mut self) -> Vec<crate::PlayedSound> {
        self.0
            .presentation
            .primary_mut()
            .speaker
            .get_mut()
            .take_played()
    }

    /// Read the sounds this screen's pictures played that were not heard since the last read, and
    /// why. A test without a mix knows which were out of range, past a limit of zero or on
    /// an entity with no place.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const HORN: SoundAsset = SoundAsset::new("sounds/horn");
    /// let mut game = Game::new("Sea")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.each_frame(|mut audio: Audio| { audio.play(HORN).at(vec2(900, 0)); });
    ///     })
    ///     .test().unwrap();
    /// game.screen().advance(seconds(0.1)).unwrap();
    /// assert!(game.screen().sounds().is_empty());
    /// assert_eq!(game.screen().unheard()[0].why, Unheard::OutOfRange);
    /// ```
    pub fn unheard(&mut self) -> Vec<crate::UnheardSound> {
        self.0
            .presentation
            .primary_mut()
            .speaker
            .get_mut()
            .take_unheard()
    }

    /// Read each entity's sound as this screen heard it in its last picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().sounding().is_empty());
    /// ```
    pub fn sounding(&mut self) -> Vec<crate::SoundingEntity> {
        self.0
            .presentation
            .primary_mut()
            .speaker
            .get_mut()
            .sounding()
    }

    /// Read the music this screen said in its last picture, with each layer's volume.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().music().track, MusicAsset::SILENCE);
    /// ```
    pub fn music(&mut self) -> crate::PlayingMusic {
        self.0.presentation.primary_mut().speaker.get_mut().music()
    }

    /// Give this screen a mix with no device, holding these cooked products by catalog name.
    /// Products whose name ends in `.music` are tracks; the suffix is not part of the name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __mix(&mut self, products: Vec<(String, Vec<u8>)>) {
        use crate::sound::output::{Given, Mixer, Output};
        let mixer = Mixer::buffer().expect("a mix with default limits");
        let deep = self.0.is_3d();
        self.0.presentation.primary_mut().speaker.get_mut().output = Some(Output::new(
            Box::new(mixer),
            Box::new(Given::named(products)),
            &[],
            &[],
            deep,
        ));
    }

    /// Give this screen's mix more cooked products, as a saved file would.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// game.screen().__save_products(Vec::new());
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __save_products(&mut self, products: Vec<(String, Vec<u8>)>) {
        if let Some(output) = &mut self.0.presentation.primary_mut().speaker.get_mut().output {
            output.give(crate::sound::output::Given::named(products).0);
        }
    }

    /// Pull this many 48 kHz frames from the screen's mix and read its record.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// assert_eq!(game.screen().__listen(480).samples.len(), 480);
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __listen(&mut self, frames: usize) -> crate::sound::output::Heard {
        let Some(output) = &mut self.0.presentation.primary_mut().speaker.get_mut().output else {
            return crate::sound::output::Heard::default();
        };
        let samples = output.pull(frames).unwrap_or_default();
        let mut heard = output.heard();
        heard.samples = samples;
        self.0.presentation.primary_mut().speaker.get_mut().settle();
        heard
    }

    /// Read the places where a burst is visible in this picture.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().bursts().is_empty());
    /// ```
    pub fn bursts(&self) -> Vec<crate::Vec2> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .bursts
            .iter()
            .map(|burst| burst.position)
            .collect()
    }

    /// Read how an entity's sprite looks in the last picture: what the frame functions
    /// dressed it with for that picture, over the entity's own colour and layer. `None`
    /// when the entity has no sprite.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .component::<Sprite>()
    ///     .scene(|_: &mut Scene| {})
    ///     .test()
    ///     .unwrap();
    /// let hero = game
    ///     .spawn((Transform2d::ORIGIN, Sprite::named("hero/idle")))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().sprite_look(hero).unwrap().alpha, 1.0);
    /// ```
    pub fn sprite_look(&self, entity: crate::Entity) -> Option<crate::SpriteLook> {
        let sprite = self.0.get::<crate::Sprite>(entity).ok()?;
        Some(
            self.0
                .presentation
                .primary()
                .looks
                .borrow()
                .sprite_look(entity, &sprite),
        )
    }

    /// Read the world place, turn and scale an entity's sprite or 2D shape was drawn at in
    /// the last picture, after prediction and any turn or offset added by a frame function.
    /// `None` before a picture is drawn, or when the entity has no visible sprite or shape.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.camera(Camera2d::exactly(20.0, 10.0));
    ///     })
    ///     .test()
    ///     .unwrap();
    /// let hero = game
    ///     .spawn((Transform2d::at(2, 3), Sprite::named("hero/idle")))
    ///     .unwrap();
    /// game.step().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().sprite_pose(hero).unwrap().position, [2.0, 3.0]);
    /// ```
    pub fn sprite_pose(&self, entity: crate::Entity) -> Option<crate::Pose2d> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .entity_poses
            .get(&entity)
            .copied()
    }

    /// Read the sprites drawn with no entity that the last picture shows, in the order
    /// they were drawn.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().drawn_sprites().is_empty());
    /// ```
    pub fn drawn_sprites(&self) -> Vec<crate::DrawnSprite> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .sprites
            .iter()
            .map(crate::frame::look::Drawn::reading)
            .collect()
    }

    /// Read the shapes drawn in the last picture, in the order they were drawn.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn mark(mut draw: Draw2d) {
    ///     let _ = draw.circle(Vec2::ZERO, 1.0);
    /// }
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| scene.each_frame(mark))
    ///     .test()
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().drawn_shapes().len(), 1);
    /// ```
    pub fn drawn_shapes(&self) -> Vec<crate::DrawnShape> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .shapes
            .settled
            .clone()
    }

    /// Read the live particles settled for the last picture, with their closed-form
    /// positions, turns, sizes, colours, layers and ages.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert!(game.screen().particles().is_empty());
    /// ```
    pub fn particles(&self) -> Vec<crate::DrawnParticle> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or_else(Vec::new, |p| p.settled.clone())
    }

    /// Read the live particles of the last 3D picture, all of them, whether the camera sees them or
    /// not.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DUST: EffectAsset = EffectAsset::new("effects/dust");
    /// let mut game = Game::new("Yard").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.burst(DUST, vec3(0, 1, 0)); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().particles3d()[0].at, [0.0, 1.0, 0.0]);
    /// ```
    pub fn particles3d(&self) -> Vec<crate::DrawnParticle3d> {
        let looks = self.0.presentation.primary().looks.borrow();
        let settled = looks.particles.iter().flat_map(|all| &all.settled3d);
        settled.map(|settled| settled.drawn.clone()).collect()
    }

    /// Read the bursts of the last 3D picture that still have a particle alive.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DUST: EffectAsset = EffectAsset::new("effects/dust");
    /// let mut game = Game::new("Yard").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.burst(DUST, vec3(0, 1, 0)); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().bursts3d()[0].effect, DUST);
    /// ```
    pub fn bursts3d(&self) -> Vec<crate::DrawnBurst3d> {
        let looks = self.0.presentation.primary().looks.borrow();
        let groups = looks.particles.iter().flat_map(|all| &all.groups);
        groups
            .filter(|group| group.burst)
            .map(|group| crate::DrawnBurst3d {
                effect: group.effect,
                at: group.place.at,
            })
            .collect()
    }

    /// Read the tracers, trails and lines of the last 3D picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Lab").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.line([0.0; 3], [0.0, 2.0, 0.0]); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().lines3d()[0].points, [[0.0; 3], [0.0, 2.0, 0.0]]);
    /// ```
    pub fn lines3d(&self) -> Vec<crate::DrawnLine3d> {
        let looks = self.0.presentation.primary().looks.borrow();
        let drawn = looks.drawn3d.iter();
        drawn
            .flat_map(|drawn| drawn.ribbons.iter().map(|line| line.read(&drawn.joints)))
            .collect()
    }

    /// Read the decals of the last 3D picture, the oldest first.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const HOLE: SpriteAsset = SpriteAsset::new("marks/hole");
    /// let mut game = Game::new("Range").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.decal(HOLE, [0.0; 3], Vec3::UP); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().decals()[0].normal, [0.0, 1.0, 0.0]);
    /// ```
    pub fn decals(&self) -> Vec<crate::DrawnDecal> {
        let looks = self.0.presentation.primary().looks.borrow();
        let shown = looks.drawn3d.iter().flat_map(|drawn| &drawn.shown_decals);
        shown.map(|decal| decal.drawn).collect()
    }

    /// Count of particle births skipped because the scene's `max_particles` limit was full.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().skipped_particles(), 0);
    /// ```
    pub fn skipped_particles(&self) -> u64 {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or(0, |p| p.skipped_births)
    }

    /// Whether the screen has allocated particle storage (false for scenes that play no effect).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert!(!game.screen().__has_particle_storage());
    /// ```
    #[doc(hidden)]
    pub fn __has_particle_storage(&self) -> bool {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .particles
            .is_some()
    }

    /// CPU time in nanoseconds spent settling particles in the latest picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().__particles_cpu_ns(), 0);
    /// ```
    #[doc(hidden)]
    pub fn __particles_cpu_ns(&self) -> u64 {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or(0, |p| p.last_settle_ns)
    }

    /// Read the last picture's ambient colour: the scene's own, or the one a frame function
    /// set through `Screen<Lighting2d>`. `None` when the scene is not lit.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| scene.lighting(Lighting2d::ambient(Color::NIGHT)))
    ///     .test()
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().ambient(), Some(Color::NIGHT));
    /// ```
    pub fn ambient(&self) -> Option<crate::Color> {
        self.0.presentation.primary().looks.borrow().lights.ambient
    }

    /// Read the value the last picture gives a field of its sprite shader's `Inputs`: the
    /// last one a frame function set through `Screen<ShaderInputs>`, or zero when none was set
    /// since the scene was entered.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub mod dusk { pub const LEVEL: thrum::ShaderInput<f32> = thrum::__derive::shader_input("dusk", "level"); } }
    /// use art::dusk::LEVEL;
    /// fn dim(mut inputs: Screen<ShaderInputs>) {
    ///     inputs.set(LEVEL, 0.5);
    /// }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(dim)).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().shader_input(LEVEL), 0.5);
    /// ```
    pub fn shader_input<T: crate::ShaderValue>(&self, input: crate::ShaderInput<T>) -> T {
        self.0
            .presentation
            .primary()
            .with_value::<crate::ShaderInputs, _>(|inputs| {
                inputs.map_or_else(|| T::from_components([0.0; 4]), |inputs| inputs.get(input))
            })
    }

    /// Read the last picture's two clocks as its sprite shader reads them: `thrum.time`, this
    /// screen's seconds, which run through a pause, then `thrum.scene_time`, the scene's
    /// seconds at the picture's moment, which stand in a pause. They are
    /// [`Frame::seconds`](crate::Frame::seconds) and [`Frame::in_scene`](crate::Frame::in_scene).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn still(_: Frame) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(still)).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// let [time, scene_time] = game.screen().shader_clocks();
    /// assert!(time >= 0.0 && scene_time >= 0.0);
    /// ```
    pub fn shader_clocks(&self) -> [f32; 2] {
        self.0.presentation.primary().shader_clocks
    }

    /// Read every light the last picture shows, where it shows it: each entity's
    /// [`Light2d`](crate::Light2d) at its pose between ticks, as a frame function dressed it,
    /// then the lights drawn with no entity, up to the scene's count. Empty when the scene is
    /// not lit.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.lighting(Lighting2d::ambient(Color::NIGHT));
    ///         scene.camera(Camera2d::exactly(16.0, 9.0));
    ///     })
    ///     .test()
    ///     .unwrap();
    /// let lamp = game
    ///     .spawn((Transform2d::at(2, 1), Light2d::point(Color::WHITE, 4)))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// let lights = game.screen().lights();
    /// assert_eq!((lights[0].entity, lights[0].at), (Some(lamp), [2.0, 1.0]));
    /// ```
    pub fn lights(&self) -> Vec<crate::LightLook> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .lights
            .lights
            .clone()
    }

    /// Read every lamp the last 3D picture shows, where it shows it: each entity's
    /// [`Light3d`](crate::Light3d) at its pose between ticks, as a frame function dressed it, up to
    /// the count of the game's [`Look`](crate::Look), and the lights that
    /// [`Draw3d::light`](crate::Draw3d::light) drew.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Street")
    ///     .scene(|scene: &mut Scene| scene.camera(Camera3d::default()))
    ///     .test()
    ///     .unwrap();
    /// let lamp = game
    ///     .spawn((Transform3d::at(2, 4, 0), Light3d::point(Color::WHITE, 12).lumens(3000)))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// let lamps = game.screen().lights3d();
    /// assert_eq!((lamps[0].entity, lamps[0].at), (Some(lamp), [2.0, 4.0, 0.0]));
    /// ```
    pub fn lights3d(&self) -> Vec<crate::LightLook3d> {
        self.0
            .presentation
            .primary()
            .looks
            .borrow()
            .lamps
            .lights
            .clone()
    }

    /// Read the picture-only tint and elapsed clip time for this entity.
    ///
    /// ```
    /// fn shown(screen: &thrum::TestScreen<'_>, entity: thrum::Entity) {
    ///     let _ = screen.__sprite_dressing(entity);
    /// }
    /// ```
    #[doc(hidden)]
    pub fn __sprite_dressing(&self, entity: crate::Entity) -> (Option<crate::Color>, Option<f32>) {
        let looks = self.0.presentation.primary().looks.borrow();
        let dressing = looks.dressing.get(&entity);
        (
            dressing.and_then(|value| value.tint),
            dressing
                .and_then(|value| value.playing)
                .map(|playing| self.0.presentation.primary().seconds - playing.since),
        )
    }

    /// Record that the picture was submitted.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__picture_submitted();
    /// ```
    #[doc(hidden)]
    pub fn __picture_submitted(&mut self) {
        self.0.submit_screen_picture();
    }

    /// Draw a picture at the given interval on the screen's own clock and update the
    /// available controls. Picture effects still wait for an explicit submission.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().advance(seconds(0.1)).unwrap();
    /// ```
    ///
    /// # Errors
    /// A frame parameter could not be read.
    pub fn advance(&mut self, time: Seconds) -> Result {
        self.0.draw(time.num().float())?;
        self.0.submit_screen_interface();
        self.0.presentation.discard_test_picture(false);
        Ok(())
    }

    /// Draw and submit a picture, or draw and discard it.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().picture(false).unwrap();
    /// ```
    /// # Errors
    /// A frame parameter could not be read.
    pub fn picture(&mut self, submitted: bool) -> Result {
        self.0.draw(0.0)?;
        if submitted {
            self.0.submit_screen_picture();
        }
        // An explicitly discarded observation must keep the previous submitted controls.
        self.0.presentation.discard_test_picture(!submitted);
        Ok(())
    }

    fn observe_interface(&mut self) -> Result {
        if !self.0.presentation.test_picture_discarded() {
            // Frame-local values can change while a picture is being described. The
            // last description is not necessarily current even at the same tick.
            self.0.draw(0.0)?;
            self.0.submit_screen_interface();
        }
        Ok(())
    }

    /// Activate an enabled control by its label.
    ///
    /// ```
    /// fn resume(screen: &mut thrum::TestScreen) -> thrum::Result { screen.click("Resume") }
    /// ```
    /// # Errors
    /// The control is absent, blocked by a modal, ambiguous, or disabled, or the picture could not be drawn.
    pub fn click(&mut self, label: &str) -> Result {
        self.activate(TestTarget::Label(label.to_owned()))
    }

    /// Activate an enabled card by its key.
    ///
    /// ```
    /// fn select(screen: &mut thrum::TestScreen) -> thrum::Result { screen.choose("heal") }
    /// ```
    /// # Errors
    /// The keyed control is absent, blocked by a modal, ambiguous, or disabled, or the picture could not be drawn.
    pub fn choose(&mut self, key: impl std::fmt::Debug) -> Result {
        let key = format!("{key:?}");
        let id = crate::frame::ui::key_id(&key);
        self.activate(TestTarget::Key(key, id))
    }

    /// Work a card by the text of its key.
    #[cfg(feature = "dev")]
    pub(super) fn choose_named(&mut self, key: &str) -> Result {
        self.activate(TestTarget::Key(
            key.to_owned(),
            crate::frame::ui::key_id(key),
        ))
    }

    /// Give a slider, a toggle or a choice a value by the words a player reads: `"40%"`, `"Off"`,
    /// `"Very hard"`. A slider also takes its number, `"0.4"`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn menu(mut ui: Ui, mut mix: Screen<Mix>) { ui.slider("Music", &mut mix.music, 0.0..=1.0); }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(menu)).test().unwrap();
    /// game.screen().set("Music", "40%").unwrap();
    /// assert_eq!(game.screen().shown("Music").as_deref(), Some("40%"));
    /// ```
    /// # Errors
    /// The control is absent, blocked by a modal, ambiguous, or disabled, it cannot have that value,
    /// or the picture could not be drawn.
    pub fn set(&mut self, label: &str, value: &str) -> Result {
        self.work(TestTarget::Label(label.to_owned()), Some(value))
    }

    /// The value a slider, a toggle or a choice shows, as a player reads it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn menu(mut ui: Ui, mut on: Screen<bool>) { ui.toggle("Subtitles", &mut on); }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(menu)).test().unwrap();
    /// assert_eq!(game.screen().shown("Subtitles").as_deref(), Some("Off"));
    /// ```
    pub fn shown(&mut self, label: &str) -> Option<String> {
        self.observe_interface().ok()?;
        let interface = self.0.presentation.primary().interface.borrow();
        let mut controls = interface.controls();
        controls
            .find(|control| control.label == label)?
            .works
            .shown()
    }

    fn activate(&mut self, target: TestTarget) -> Result {
        self.work(target, None)
    }

    fn work(&mut self, target: TestTarget, value: Option<&str>) -> Result {
        self.observe_interface()?;
        let game = &mut *self.0;
        let interface = game.presentation.primary_mut().interface.get_mut();
        let (id, edit) = target.resolve(interface, value)?;
        // The layout id is a hash of numbers that a page has smaller, so it cannot travel
        // between a native recording and a browser replay.
        game.observe_input(|| match (&target, value) {
            (TestTarget::Label(text), Some(value)) => Raw::SetValue(text.clone(), value.to_owned()),
            (TestTarget::Label(text), None) => Raw::ClickLabel(text.clone()),
            (TestTarget::Key(text, _), _) => Raw::ChooseKey(text.clone()),
        });
        game.presentation
            .primary_mut()
            .interface
            .get_mut()
            .test_activation = Some(TestActivation {
            target,
            id,
            edit,
            consumed: false,
        });

        let drawn = game.draw(0.0);
        let interface = game.presentation.primary_mut().interface.get_mut();
        let action = interface.test_activation.take().expect("named action");
        if !action.consumed {
            drawn?;
            return Err(crate::Error::invalid(
                action.target.label(),
                "the control did not take the action in this picture",
            ));
        }

        // A later frame function can fail after the press has already run.
        // Keep the last complete picture and report that separate failure.
        match drawn {
            Ok(()) => {
                game.submit_screen_picture();
                game.presentation.discard_test_picture(false);
            }
            Err(error) => game
                .presentation
                .primary_mut()
                .diagnostics
                .push(error.to_string()),
        }
        Ok(())
    }

    /// Whether the current picture shows the text. After an explicit discard, this still reads
    /// the last submitted interface.
    ///
    /// ```
    /// fn ready(screen: &mut thrum::TestScreen) -> bool { screen.has_text("Ready") }
    /// ```
    pub fn has_text(&mut self, text: &str) -> bool {
        if self.observe_interface().is_err() {
            return false;
        }
        self.0
            .presentation
            .primary()
            .interface
            .borrow()
            .submitted
            .iter()
            .flat_map(|group| &group.elements)
            .any(|element| element.says(text))
    }

    /// The texts of the current interface that a player could not read in a picture of `size`
    /// output pixels on a display with `density` pixels to a point: with a part outside the
    /// picture or under something else. A line wraps, a group moves and a crowded screen is set
    /// smaller first, so a text is only here when the screen says far too much at once. A game
    /// with touch buttons is held to a screen that shows them. Hold every screen of a game to this
    /// on the displays it is played on.
    ///
    /// ```
    /// use thrum::{Game, Scene, Ui};
    /// fn hint(mut ui: Ui) {
    ///     ui.bottom_center(|ui| { ui.text("Roll with WASD to the chequered flag"); });
    /// }
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| { scene.each_frame(hint); })
    ///     .test()?;
    /// for (size, density) in [([960, 540], 1.0), ([3840, 2160], 2.0), ([1170, 2532], 3.0)] {
    ///     assert!(game.screen().cut_text(size, density)?.is_empty());
    /// }
    /// # thrum::Result::Ok(())
    /// ```
    ///
    /// # Errors
    /// Reports a density that is not a positive number, a frame function that fails, or a theme
    /// whose font cannot be read.
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub fn cut_text(&mut self, size: [u32; 2], density: f64) -> Result<Vec<String>> {
        use super::play::hosted::interface::{Display, whole_density};
        if !(density.is_finite() && density > 0.0) {
            return Err(crate::Error::invalid(
                "density",
                "expected a positive number",
            ));
        }
        self.observe_interface()?;
        self.0.sync_touch_bindings();
        let interface = self.0.presentation.primary().interface.borrow();
        let groups = &interface.submitted;
        let modal = interface.modal();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a picture's points fit the touch controls' f32"
        )]
        let points = size.map(|side| (f64::from(side) / f64::from(whole_density(density))) as f32);
        let touch = (!modal)
            .then(|| self.0.presentation.primary().input.touch.buttons_on(points))
            .flatten();
        let larger = self.0.presentation.primary().comfort().text_size.times();
        let theme = self
            .0
            .definition
            .theme
            .scale(self.0.definition.theme.scale * larger);
        Display::cut_text(&theme, (size, density), groups, touch.as_ref())
    }

    /// Each text, title and control's label in the current picture, with the look it is drawn in,
    /// in the order they are painted: what is described later is painted over what is described
    /// earlier, and a modal over everything else. After an explicit discard, this reads the last
    /// submitted interface.
    ///
    /// ```
    /// fn faded(screen: &mut thrum::TestScreen) -> bool { screen.texts().iter().any(|text| text.alpha < 1.0) }
    /// ```
    pub fn texts(&mut self) -> Vec<crate::ShownText> {
        use crate::frame::ui::{Element, Look, Works};
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        let theme = &self.0.definition.theme;
        let interface = self.0.presentation.primary().interface.borrow();
        let groups = interface.submitted.iter();
        let painted = groups
            .clone()
            .filter(|group| !group.exclusive())
            .chain(groups.filter(|group| group.exclusive()));
        let faded = |mut look: Look, alpha: f32| {
            look.alpha *= alpha;
            look
        };
        painted
            .flat_map(|group| group.within(theme))
            .filter_map(|(element, setting, alpha)| match element {
                Element::Text(words, rank, style) => Some(crate::ShownText::new(
                    &words.text,
                    rank.heading(),
                    false,
                    &faded(Look::of(style.as_ref(), *rank, setting), alpha),
                )),
                // A cell and a tile are drawn without the words they are called by.
                Element::Control(control)
                    if !matches!(control.works, Works::Slot(_) | Works::Tile) =>
                {
                    Some(crate::ShownText::new(
                        &control.label,
                        false,
                        true,
                        &faded(Look::label(theme), alpha),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// Each element of the submitted interface, with any text's style left out, for tests that
    /// prove a style changes nothing but its texts.
    ///
    /// ```
    /// fn elements(screen: &mut thrum::TestScreen) -> usize { screen.__interface_elements().len() }
    /// ```
    #[doc(hidden)]
    pub fn __interface_elements(&mut self) -> Vec<String> {
        use crate::frame::ui::Element;
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        let interface = self.0.presentation.primary().interface.borrow();
        interface
            .submitted
            .iter()
            .flat_map(|group| {
                group.elements.iter().map(move |element| match element {
                    Element::Text(words, rank, _) => {
                        format!("{:?} text {:?} {rank:?}", group.place, words.text)
                    }
                    other => format!("{:?} {other:?}", group.place),
                })
            })
            .collect()
    }

    /// Read diagnostics emitted by this screen.
    ///
    /// ```
    /// fn waiting(screen: &thrum::TestScreen) -> bool { !screen.diagnostics().is_empty() }
    /// ```
    pub fn diagnostics(&self) -> &[String] {
        &self.0.presentation.primary().diagnostics
    }

    /// Select the player whose offer and other local data the test picture reads.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().__view_as(thrum::Player::FIRST);
    /// ```
    #[doc(hidden)]
    pub fn __view_as(&mut self, player: crate::Player) {
        self.0.presentation.primary_mut().player = Some(player);
        self.0.presentation.discard_test_picture(false);
    }

    /// Offer an explicit reply through the same admission path as MyOffer.
    ///
    /// ```
    /// fn choose(screen: &mut thrum::TestScreen, id: thrum::OfferId) { screen.reply(id, 1_u32); }
    /// ```
    pub fn reply<T: crate::Data>(&mut self, id: crate::OfferId, choice: T) {
        let screen = self.0.presentation.primary_mut();
        let player = screen.player.unwrap_or(crate::Player::FIRST);
        self.reply_for(player, id, choice);
    }

    /// Offer a reply on another seated player's behalf in a windowless test.
    ///
    /// ```
    /// fn choose(screen: &mut thrum::TestScreen, player: thrum::Player, id: thrum::OfferId) {
    ///     screen.reply_for(player, id, 1_u32);
    /// }
    /// ```
    pub fn reply_for<T: crate::Data>(
        &mut self,
        player: crate::Player,
        id: crate::OfferId,
        choice: T,
    ) {
        self.0
            .presentation
            .primary_mut()
            .submission
            .replies
            .get_mut()
            .push(crate::input::offer::Reply::new(player, id, choice));
    }

    /// Draw this screen's next pictures for a window of this many pixels across and down,
    /// which sets how much of the world a `fit` or `fit_height` camera shows.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().window(1080.0, 1920.0);
    /// ```
    pub fn window(&mut self, width: f32, height: f32) {
        self.0.presentation.primary_mut().test_window = Some([width, height]);
    }

    /// The running screen's current 2D camera.
    ///
    /// ```
    /// fn camera(screen: &thrum::TestScreen) -> thrum::Camera2d { screen.camera2d() }
    /// ```
    pub fn camera2d(&self) -> crate::Camera2d {
        self.0.presentation.primary().value().unwrap_or(
            self.0.definition.views[self.0.session.world.authority.state.stage.scene].camera,
        )
    }
}

impl super::FrameDriver<'_> {
    /// Gather the picture's ambient colour and lights, at the poses this picture shows, once
    /// its frame functions have dressed and drawn them.
    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    fn gather_lights(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        let view = &self.definition.views[state.stage.scene];
        let screen = &mut screens[self.viewer];
        let ambient = screen
            .value::<crate::Lighting2d>()
            .unwrap_or_default()
            .ambient;
        let mut lights = std::mem::take(&mut screen.looks.get_mut().lights);
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks);
        let pose = |handle, entity| {
            let stood = (!state.hierarchy.tree.is_disabled(entity))
                .then(|| showing.place::<crate::Transform2d>(handle, entity))??;
            (!stood.hidden).then_some(stood.pose)
        };
        let mut diagnostics = Vec::new();
        lights.gather(
            &crate::frame::light::LightScene {
                bounds: screen
                    .value::<crate::Camera2d>()
                    .unwrap_or(view.camera)
                    .picture_bounds(),
                scene: state.stage.scene,
                label: view.label,
                declared: view.lighting,
                ambient,
                page,
                pose: &pose,
            },
            &mut diagnostics,
        );
        drop(looks);
        screen.looks.get_mut().lights = lights;
        for message in diagnostics {
            if self.hosted {
                eprintln!("{message}");
            }
            screen.diagnostics.push(message);
        }
    }

    /// Settle what `Draw3d` drew, now that the view and every pose are final.
    #[cfg(not(thrum_flat))]
    fn settle_drawn3d(
        &mut self,
        [alpha, dt]: [f32; 2],
        viewport: Option<[f32; 2]>,
        most_particles: usize,
    ) {
        use crate::frame::{draw3d, particle::Particles};
        let (inputs, screens) = self.presentation.frame_inputs();
        let screen = &mut screens[self.viewer];
        let looks = screen.looks.get_mut();
        let Some(mut drawn) = looks.drawn3d.take() else {
            return;
        };
        let mut particles = looks.particles.take().unwrap_or_default();
        let uses = screen.with_value::<draw3d::UsesDraw3d, _>(|uses| {
            uses.map(|uses| (uses.settle, uses.thrown.get(), uses.shapes.borrow().clone()))
        });
        if let (Some((settle, thrown, shapes)), Some(view)) = (uses, screen.view3d) {
            let looks = screen.looks.borrow();
            let standing = screen.standing(
                &inputs.published().current().context,
                inputs.published().slots(),
            );
            let level = inputs
                .published()
                .current()
                .context
                .environment
                .level3d
                .view(None, crate::Num::ZERO);
            settle(
                &mut drawn,
                &mut particles,
                &draw3d::Settling {
                    now: screen.seconds_f64,
                    dt,
                    eye: view.eye,
                    showing: standing.showing(alpha, Some(&looks)),
                    events: inputs.events(),
                    most_particles,
                    amount: thrown * screen.with_value::<Particles, _>(Particles::share),
                    effects: inputs.effects(),
                    // A test reads all that there is, and a host draws what the picture shows.
                    sight: viewport
                        .filter(|_| self.hosted)
                        .map(|extent| draw3d::Settling::sight(view, extent)),
                    shapes: &shapes,
                    level,
                    roofs: self.hosted.then(|| draw3d::roof::Roofs::new(level)),
                },
            );
        }
        let looks = screen.looks.get_mut();
        for line in drawn.take_notices() {
            if self.hosted {
                crate::notice::say(&line);
            }
            screen.diagnostics.push(line);
        }
        looks.particles = Some(particles);
        looks.drawn3d = Some(drawn);
    }

    /// Gather a 3D picture's lamps, as [`Self::gather_lights`] does a 2D one's.
    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    #[cfg(not(thrum_flat))]
    fn gather_lamps(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        if self.definition.views[state.stage.scene].camera3d.is_none() {
            return;
        }
        let screen = &mut screens[self.viewer];
        let mut lamps = std::mem::take(&mut screen.looks.get_mut().lamps);
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks);
        let place = |handle, entity| {
            (!state.hierarchy.tree.is_disabled(entity))
                .then(|| showing.shown::<crate::Transform3d>(handle, entity))?
        };
        let carrier = |entity| {
            let mut above =
                std::iter::successors(standing.parent(entity), |of| standing.parent(*of));
            above.find_map(|person| {
                let handle = standing.handle(person)?;
                let walks = page.component::<Stored<crate::Figure>>(handle).is_some()
                    || page.component::<Stored<crate::Walker3d>>(handle).is_some();
                let model = page
                    .component::<Stored<crate::Model>>(handle)
                    .filter(|_| walks)?;
                let stood = showing.shown::<crate::Transform3d>(handle, person)?;
                Some(crate::frame::light3d::Carrier::round(
                    person, &model.0, &stood,
                ))
            })
        };
        let drawn = looks.drawn3d.as_ref();
        let diagnostic = lamps.gather(
            &crate::frame::light3d::LightScene3d {
                label: self.definition.views[state.stage.scene].label,
                page,
                eye: screen.view3d.map_or([0.0; 3], |view| view.eye),
                limit: inputs.look().lamps as usize,
                models: &looks.models,
                level: &state.environment.level3d.recipe,
                place: &place,
                carrier: &carrier,
                attached: &|carriers| standing.carried_by(carriers.iter().copied()),
                seconds: screen.seconds_f64,
            },
            drawn.map_or(&[], |drawn| &drawn.shown_lights),
        );
        drop(looks);
        screen.looks.get_mut().lamps = lamps;
        if let Some(message) = diagnostic {
            if self.hosted {
                eprintln!("{message}");
            }
            screen.diagnostics.push(message);
        }
    }

    /// Keep where a test's picture shows each sprite and shape.
    fn gather_sprite_poses(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        use crate::{Shape2d, Sprite, Transform2d};
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        let screen = &mut screens[self.viewer];
        let mut poses = std::mem::take(&mut screen.looks.get_mut().entity_poses);
        poses.clear();
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks);
        page.visit2::<Stored<Sprite>, Stored<Shape2d>>(|handle, stable, sprite, shape| {
            let entity = crate::Entity(stable.0);
            if sprite.is_none() && shape.is_none() || state.hierarchy.tree.is_disabled(entity) {
                return;
            }
            let stood = showing.shown::<Transform2d>(handle, entity);
            if let Some(stood) = stood.filter(|stood| !stood.hidden) {
                poses.insert(entity, stood.pose);
            }
        });
        drop(looks);
        screen.looks.get_mut().entity_poses = poses;
    }
}
impl TestGame {
    /// Where the world's entities stand in a picture of `page`, on this screen.
    pub(super) fn standing<'a>(
        &'a self,
        page: &'a thrum_core::sim::PublicationPage,
    ) -> Standing<'a> {
        let published = self.presentation.published();
        debug_assert!(std::ptr::eq(published.slots().page(), page));
        self.presentation
            .primary()
            .standing(&published.current().context, published.slots())
    }

    /// The committed tool view is allowed to be ahead of the displayed page.
    pub(super) fn committed(&self) -> Standing<'_> {
        let world = &self.session.world;
        let state = &world.authority.state;
        let source = Source::Committed(
            world.authority.bindings(),
            world.runtime.read(),
            world.runtime.tick(),
        );
        self.presentation.primary().places_from(
            crate::frame::standing::Placement {
                hierarchy: &state.hierarchy,
                environment: &state.environment,
                pause: state.pause.as_ref(),
            },
            source,
        )
    }
}
/// Settle the shapes a picture's frame functions drew, and a 2D picture's particles.
fn settle_drawing(
    screen: &mut crate::frame::ViewerScreen,
    viewport: Option<[f32; 2]>,
    max_particles: Option<usize>,
    effects: &std::collections::BTreeMap<u128, crate::frame::particle::EffectSpec>,
) {
    let camera = screen.value::<crate::Camera2d>().unwrap_or_default();
    let view = crate::frame::shape::ShapeView::from_camera(camera, viewport);
    let amount = screen.with_value(crate::frame::particle::Particles::share);
    let now = screen.seconds_f64;
    let looks = screen.looks.get_mut();
    let remaining = looks.sprite_limit.saturating_sub(looks.sprites.len());
    looks.shapes.settle(view, remaining);
    if let Some(max_particles) = max_particles {
        looks.settle_particles(now, max_particles, amount, effects);
    }
}

/// The doorways that a leaf stands in, and how much each muffles.
#[cfg(not(thrum_flat))]
fn shut_doors(page: &thrum_core::sim::PublicationPage) -> Vec<(crate::doors3d::Doorway, f32)> {
    let mut doors = Vec::new();
    page.visit2::<Stored<crate::Door3d>, Stored<crate::Transform3d>>(|_, _, door, _| {
        let door = door.map(|door| &door.0);
        let shut = door.and_then(|door| Some((*door.doorway()?, door.muffles())));
        doors.extend(shut.filter(|(_, takes)| *takes > 0.0));
    });
    doors
}

/// Give the speaker what this picture's world and frame functions sound like.
pub(super) fn finish_sound(
    presentation: &mut super::Presentation,
    [alpha, dt]: [f32; 2],
    hosted: bool,
) {
    use crate::sound::{Ear, Place, Surroundings};
    let (inputs, screens) = presentation.frame_inputs();
    let world = inputs.published().current();
    let page = &*world.page;
    let state = &*world.context;
    let index = inputs.published().slots();
    let events = inputs.events();
    let deep = screens[0].heard3d.is_some();
    #[cfg(not(thrum_flat))]
    let doors = if deep { shut_doors(page) } else { Vec::new() };
    #[cfg(not(thrum_flat))]
    let rooms: smallvec::SmallVec<[_; 4]> = screens
        .iter()
        .map(|screen| {
            screen.with_value::<crate::Acoustics, _>(|acoustics| {
                acoustics.cloned().unwrap_or_default()
            })
        })
        .collect();
    let mut places = smallvec::SmallVec::<[Place<'_>; 4]>::new();
    for screen in screens.iter() {
        let looks = screen.looks.borrow();
        let showing = screen.standing(state, index).showing(alpha, Some(&looks));
        let mut speaker = screen.speaker.borrow_mut();
        if deep {
            // What the player holds is nearer than any wall.
            let held: Vec<_> = looks.models.held().collect();
            let carried = showing.standing.carried_by(held.iter().copied());
            speaker.in_hand(held.into_iter().chain(carried));
        }
        speaker.find_spots(&|spot| {
            let spotted = showing.spot(spot, events)?;
            Some((spotted.at, spotted.held.is_some()))
        });
        let place = match screen.heard3d {
            #[cfg(not(thrum_flat))]
            Some(view) => Place {
                #[cfg(not(thrum_flat))]
                doors: &doors,
                ear: Ear::deep(view),
                level: Some((
                    state.environment.level3d.view(None, crate::Num::ZERO),
                    &rooms[places.len()],
                )),
            },
            _ => Place {
                #[cfg(not(thrum_flat))]
                doors: &doors,
                ear: Ear::flat(screen.value::<crate::Camera2d>().unwrap_or_default()),
                level: None,
            },
        };
        places.push(place);
    }
    let (screen, others) = screens.split_first_mut().expect("primary screen");
    screen
        .speaker
        .get_mut()
        .direct(others.iter_mut().map(|view| view.speaker.get_mut()));
    let volumes = screen.with_value::<crate::Mix, _>(|mix| {
        let mix = mix.cloned().unwrap_or_default();
        [mix.master, mix.music, mix.effects]
    });
    let music = screen.with_value::<crate::Music, _>(|music| music.cloned().unwrap_or_default());
    let looks = screen.looks.borrow();
    let standing = screen.standing(state, index);
    let showing = standing.dressed(alpha, &looks);
    // Where this picture shows each entity, and through that what it is heard from.
    let stands = |handle, entity| {
        if deep {
            let stood = showing.place::<crate::Transform3d>(handle, entity)?;
            return Some(stood.pose.position);
        }
        let [x, y] = showing
            .place::<crate::Transform2d>(handle, entity)?
            .pose
            .position;
        Some([x, y, 0.0])
    };
    let around = Surroundings {
        places: &places,
        volumes,
        seconds: screen.seconds_f64,
        dt,
        hosted,
    };
    let mut speaker = screen.speaker.borrow_mut();
    speaker.finish(state, page, &stands, &music, around);
    for line in speaker.take_notices() {
        if hosted {
            crate::notice::say(&line);
        }
        screen.diagnostics.push(line);
    }
}

#[expect(
    clippy::print_stderr,
    reason = "publish the game-maker diagnostic in the hosted game"
)]
fn report_sprite_limit(screen: &mut crate::frame::ViewerScreen, hosted: bool) {
    let looks = screen.looks.get_mut();
    let limit = looks.sprite_limit;
    let unfit = looks.particles.as_mut();
    let unfit = unfit.map_or_else(Vec::new, |particles| particles.unfit_notices());
    for message in [
        looks.limit_diagnostic(),
        looks.shapes.limit_diagnostic(limit),
        looks.shapes.invalid_diagnostic(),
        looks
            .particles
            .as_mut()
            .and_then(|particles| particles.repeated_diagnostic()),
    ]
    .into_iter()
    .flatten()
    .chain(unfit)
    {
        if hosted {
            eprintln!("{message}");
        }
        screen.diagnostics.push(message);
    }
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl<'a> super::PublishedView<'a> {
    pub(super) fn standing(self) -> Standing<'a> {
        self.presentation
            .eye()
            .standing(self.state(), self.presentation.published().slots())
    }
}

impl super::Presentation {
    pub(super) fn count_for(&self, definition: &super::GameDefinition) -> usize {
        let scene = self.published().current().context.stage.scene;
        let view = &definition.views[scene];
        self.screen_count(view.players && view.split.per_player)
    }

    fn arrange(&mut self, definition: &super::GameDefinition) {
        let scene = self.published().current().context.stage.scene;
        let view = &definition.views[scene];
        self.seat_viewers(
            view.players && view.split.per_player,
            view.context,
            |screen, events, tick| {
                #[cfg(not(thrum_flat))]
                screen.figures.know(&definition.assets, &definition.art);
                if let Some(events) = events {
                    let before = events.counts_through(tick.checked_sub(1));
                    for callback in &definition.frames[scene] {
                        callback.enter_scene(screen, tick, &before);
                    }
                }
            },
        );
    }
}
impl TestGame {
    fn draw_viewers(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        lend: impl FnOnce(&mut [crate::frame::ViewerScreen]),
    ) -> Result<f32> {
        self.presentation.advance_input(dt);
        self.presentation.arrange(&self.definition);
        lend(self.presentation.viewers_mut());
        let attached = self.session.world.present().is_some();
        if attached {
            for viewer in 0..self.presentation.viewers().len() {
                #[cfg(not(thrum_flat))]
                self.project_looks(viewer);
                self.presentation.viewers_mut()[viewer]
                    .submission
                    .asked_options
                    .get_mut()
                    .clone_from(&self.session.inputs.settings);
            }
        }
        let world_is_theirs = self.changes_the_world();
        let alpha = self
            .driver()
            .draw_all(dt, sample_alpha, viewport, world_is_theirs)?;
        if attached {
            self.gather_submissions();
        }
        Ok(alpha)
    }

    fn gather_submissions(&mut self) {
        for (player, pause) in self.presentation.gather_submissions() {
            self.request_pause_for(player, crate::runtime::PauseAsk::Switch(pause));
        }
    }
}

impl super::FrameDriver<'_> {
    /// Complete the viewer loop with only the installed definition and the
    /// sealed endpoints. This also runs when the world is with the worker.
    pub(super) fn draw_all(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        world_is_theirs: bool,
    ) -> Result<f32> {
        let definition = self.definition;
        let hosted = self.hosted;
        self.presentation
            .draw(viewport, |presentation, viewer, area| {
                let mut driver = super::FrameDriver {
                    viewer,
                    definition,
                    presentation,
                    hosted,
                };
                driver.render(dt, sample_alpha, area, world_is_theirs && viewer == 0)
            })
    }
}
