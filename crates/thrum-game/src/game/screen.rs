//! Submit local input and completed pictures to a running session.

mod harness;
pub(super) mod presenter;

use super::{TestGame, TestScreen, observation::ScreenEvent as Raw};
use crate::{
    Key, PointerCapture, Result,
    frame::{
        standing::{Source, Standing},
        ui::Interface,
    },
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
    pub(super) fn start(
        &self,
        screen: &mut crate::frame::ViewerScreen,
        viewport: Option<[f32; 2]>,
    ) {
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
        if self.screens.active().effects().is_empty()
            && !self.definition.views().iter().any(|v| v.has_max_particles)
        {
            return 0;
        }
        let max = self
            .definition
            .views()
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
                .views()
                .iter()
                .any(|view| view.camera3d.is_some())
    }

    /// The 3D camera the last picture was drawn through, in a scene that has one.
    #[cfg(all(thrum_play, feature = "dev"))]
    pub(super) fn seen_solid(&self) -> Option<crate::dev::costs::Seen> {
        let state = self.session.world().state();
        self.definition.views()[state.stage.scene].camera3d?;
        let view = self.screens.active().primary().view3d.filter(|_| {
            self.screens.active().primary().shown_scene == Some(state.stage.scene_entry)
        })?;
        Some(crate::dev::costs::Seen::Solid {
            eye: view.eye,
            forward: view.forward(),
            up: view.up(),
            fov: view.fov,
        })
    }

    pub(super) fn sync_input_state(&mut self) {
        self.screens.active_mut().discard_test_picture(false);
        let state = self.session.world().state();
        self.screens
            .active_mut()
            .primary_mut()
            .input
            .paused(state.paused());
        let entry = state.stage.scene_entry;
        if self.session.controls().input_scene != Some(entry) {
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .take();
            *self.screens.active_mut().primary_mut().interface.get_mut() = Interface::default();
            let view = &self.definition.views()[state.stage.scene];
            let context = view.context;
            self.screens.active_mut().primary_mut().set_value(context);
            self.screens
                .active_mut()
                .primary_mut()
                .input
                .context(context);
            // A recording has every look its player had.
            let camera = view.camera3d.filter(|_| !self.is_playing_back());
            self.screens
                .active_mut()
                .primary_mut()
                .input
                .begin_scene(camera.and_then(crate::Camera3d::begins));
            self.session.controls_mut().input_scene = Some(entry);
            self.screens
                .active_mut()
                .primary_mut()
                .seats
                .seating
                .enter_scene();
        }
        self.sync_touch_bindings();
    }

    /// Keep this screen's aims for every map a rule or a frame function reads, and the maps
    /// themselves for the menu that lists them.
    pub(super) fn watch_actions(&mut self) {
        let shared = self.definition.program().input.actions();
        let local = self
            .definition
            .frames()
            .iter()
            .flatten()
            .flat_map(|frame| &frame.actions);
        let input = &mut self.screens.active_mut().primary_mut().input;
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
        self.screens
            .active_mut()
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
        let mut frames = self.definition.frames().iter().flatten();
        let window = self.screens.active_mut().primary_mut().window.get_mut();
        window.shakes = frames.any(|frame| cameras.iter().any(|kind| frame.takes_screen(*kind)));
        window.lit = self
            .definition
            .views()
            .iter()
            .any(|view| view.camera3d.is_some());
    }

    /// Whether an aim holds the pointer, and so reads the mouse's raw movement.
    pub(super) fn wants_raw_pointer(&self) -> bool {
        self.wants_pointer() && self.screens.active().primary().input.aim_holds_mouse()
    }

    pub(super) fn sync_touch_bindings(&mut self) {
        let scene = self.published_view().state().stage.scene;
        self.screens.active_mut().primary_mut().sync_touch_bindings(
            &self.definition.frames()[scene],
            self.definition.program().input.touch_bindings(),
        );
    }

    #[cfg(thrum_ui)]
    pub(super) fn has_touch_bindings(&self) -> bool {
        self.definition
            .program()
            .input
            .touch_bindings()
            .any(|(_, list)| !list.is_empty())
            || self
                .definition
                .frames()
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
        self.screens
            .active()
            .primary()
            .input
            .request(self.wants_pointer())
    }

    pub(super) fn wants_pointer(&self) -> bool {
        let scene = self.published_view().state().stage.scene;
        if self.screens.active().primary().interface.borrow().modal() {
            return false;
        }
        self.screens.active().primary().wants_capture(
            &self.definition.frames()[scene],
            self.definition.program().input.capture_bindings(),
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
        let viewer = if place < self.screens.active().viewers().len() {
            place
        } else {
            0
        };
        #[cfg(all(
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        if let Some(to) = self.way(viewer, key) {
            self.screens.active_mut().viewers_mut()[viewer]
                .interface
                .get_mut()
                .focus = Some(to);
            return;
        }
        self.screens.active_mut().viewers_mut()[viewer]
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
        let interface = self.screens.active_mut().viewers_mut()[viewer]
            .interface
            .get_mut();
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
        let interface = self.screens.active().viewers()[viewer].interface.borrow();
        let extent = crate::frame::ViewRect::pixels(interface.submitted_viewport);
        Display::ways(
            &self.definition.theme(),
            (extent, 1.0),
            &interface.submitted,
        )
        .ok()
    }

    /// Take a reading of this screen's pad, and work a modal with its new presses.
    pub(crate) fn screen_pad(&mut self, reading: crate::__derive::PadReading) {
        self.observe_pad(0, reading);
        for (intent, down) in self.screens.active_mut().primary_mut().input.pad(reading) {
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
        let held = self.screens.active().primary().tool_hold.is_some()
            && self.published_view().state().paused();
        let Some(link) = self.session.link_mut() else {
            return display;
        };
        link.viewport = Some(viewport);
        let ticked = std::mem::take(&mut link.pending_screen_dt);
        self.screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .stepped = ticked > 0.0;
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
        let Some(link) = self.session.link_mut() else {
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
        self.screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .stepped = dt > 0.0;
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
            if let Some(link) = self.session.link_mut() {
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
            .link_mut()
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
        let builds_up = self.screens.active().look().drawn().builds_up_over_frames();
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
        let link = self.session.link_mut().as_mut().expect("attached tool");
        if fresh || link.unseen_ticks >= MOST_UNSEEN {
            self.screens.active_mut().primary_mut().view3d_cuts += 1;
            link.settling = if builds_up { BUILT_UP } else { 0 };
        }
        link.unseen_ticks = 0;
        Ok(())
    }

    pub(super) fn submit_screen_picture(&mut self) {
        self.commit_camera();
        for screen in self.screens.active_mut().viewers_mut() {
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
        for viewer in 0..self.screens.active().viewers().len() {
            self.submit_interface(viewer);
        }
    }

    fn submit_interface(&mut self, viewer: usize) {
        self.screens.active_mut().viewers_mut()[viewer]
            .interface
            .get_mut()
            .submit();
        // A window's own layout says what of a menu stands beyond the picture. Without one, this does.
        #[cfg(all(
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        if !self.session.services().hosted
            && self.screens.active_mut().viewers_mut()[viewer]
                .interface
                .get_mut()
                .strays()
            && let Some(ways) = self.ways(viewer)
        {
            let interface = self.screens.active_mut().viewers_mut()[viewer]
                .interface
                .get_mut();
            interface.laid_out(|id| ways.iter().any(|(own, _)| *own == id));
        }
        let screen = &mut self.screens.active_mut().viewers_mut()[viewer];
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
        let hands = &mut self.screens.active_mut().primary_mut().input;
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
        if self.screens.active().viewers().len() == 1 {
            let input = &mut self.screens.active_mut().primary_mut().input;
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
        if self.session.network().match_screen.is_some() {
            use super::multiplayer::Pausing;
            let player = self.my_player().ok()?;
            let pausing = self
                .definition
                .multiplayer()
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
        if self.session.local().is_none() {
            self.screens.active_mut().viewers_mut()[viewer]
                .submission
                .pending_hold = Some(wish);
            return false;
        }
        let Some(player) = (if viewer == 0 {
            self.hold_player()
        } else {
            self.screens.active().viewers()[viewer].player
        }) else {
            return false;
        };
        let held = self.session.world().state().holds_pause(player);
        let tick = self.committed_tick();
        let ask = crate::runtime::PauseAsk::Hold(wish);
        let queued = self
            .session
            .controls()
            .inputs
            .pause
            .iter()
            .any(|request| request.player == player && request.ask == ask);
        let interface = self.screens.active_mut().viewers_mut()[viewer]
            .interface
            .get_mut();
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
        let state = self.session.world().state();
        let screen = self.screens.active_mut().primary_mut();
        if !state.paused() {
            screen.warned_commands.clear();
            return;
        }
        for command in &state.commands {
            if self.definition.program().paused_command_reader(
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
                if self.session.services().hosted {
                    eprintln!("{message}");
                }
                screen.diagnostics.push(message);
            }
        }
    }

    /// Tell the maker once that a blow which stops the world stops a match for everybody.
    #[cfg(feature = "multiplayer")]
    fn tell_of_hit_stop(&mut self) {
        let pause = self.session.world().state().pause.as_ref();
        if self.session.network().match_screen.is_none()
            || self.screens.active().primary().prediction.whole.on()
            || !pause.is_some_and(|pause| pause.still > 0 || pause.stood)
            || !self
                .screens
                .active_mut()
                .primary_mut()
                .told
                .insert("hit stop")
        {
            return;
        }
        let message = "stop.hold(..) holds the world for everybody in this match, and the others see it a round trip late, as a jerk. In a match, use a kick and a flash on the screens of the two who fight.";
        if self.session.services().hosted {
            crate::notice::say(message);
        }
        self.screens
            .active_mut()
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
        let hosted = self.session.services().hosted;
        for notice in self.session.world_mut().drain_offer_notices() {
            let Some(view) = self.screens.get_mut() else {
                continue;
            };
            let message = match notice {
                OfferNotice::Waiting(name) => format!(
                    "{name}: the answer is waiting for the game to resume. To read it during the pause, call accept on admission in an eligible rule marked .even_when_paused()."
                ),
                OfferNotice::LostUnread(name) => format!(
                    "{name}: the choice was lost unread. Call accept in an unfiltered scene rule on resume or in an eligible rule marked .even_when_paused() on admission. Phase blocks, during, every and when still apply with .even_when_paused()."
                ),
            };
            if hosted {
                eprintln!("{message}");
            }
            view.primary_mut().diagnostics.push(message);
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
        self.screens
            .active()
            .primary()
            .submission
            .requested_scene
            .borrow()
            .is_some()
            || self.session.saves().restore.is_some()
            || !self
                .screens
                .active()
                .primary()
                .submission
                .outbox
                .borrow()
                .is_empty()
            || !self
                .screens
                .active()
                .primary()
                .submission
                .replies
                .borrow()
                .is_empty()
            || !self.session.controls().inputs.roster.is_empty()
            || !self.session.controls().inputs.settings.is_empty()
    }

    pub(super) fn publish_screen_page(&mut self) -> bool {
        if !self.session.world_mut().publish_current() {
            return false;
        }
        self.observe_publication();
        true
    }

    pub(super) fn observe_publication(&mut self) {
        let Some(page) = self.session.world().latest() else {
            return;
        };
        if !std::sync::Arc::ptr_eq(&page, &self.screens.active().published().current().page) {
            let world = self.session.seal(page);
            self.screens.active_mut().accept_publication(world);
        }
    }

    fn seal_picture(&mut self) {
        self.observe_publication();
        #[cfg(feature = "multiplayer")]
        {
            self.screens
                .active_mut()
                .confirm(self.session.confirmed_picture());
        }
    }

    /// Pass on what the frame functions asked of the pause switch, unless a tool has the switch.
    fn ask_for_pause(&mut self) -> Option<bool> {
        let pause = self
            .screens
            .active()
            .primary()
            .submission
            .requested_pause
            .take()?;
        if let Some(own) = &mut self.screens.active_mut().primary_mut().tool_hold {
            *own = pause;
            return None;
        }
        self.screens.active_mut().primary_mut().input.paused(pause);
        self.request_pause(crate::runtime::PauseAsk::Switch(pause));
        Some(pause)
    }

    /// Write what the frame functions saved, and what the player chose.
    fn keep_what_was_asked(&mut self) -> Result {
        let saves = std::mem::take(
            self.screens
                .active_mut()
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
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .match_saves
            .refused
            .get_mut()
            .drain(..)
        {
            self.session.saves_mut().storage.fail(slot.name(), reason);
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
        for screen in self.screens.active_mut().viewers_mut() {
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
            self.screens
                .active_mut()
                .primary_mut()
                .session
                .observe(&self.session.network().connection);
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
            self.screens.active_mut().arrange(&self.definition);
            for viewer in 0..self.screens.active().viewers().len() {
                self.project_looks(viewer);
            }
        }
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(super) fn settle_lent_display(&mut self) -> Result {
        if self.screens.active_mut().take_lent_picture() {
            for viewer in 0..self.screens.active().viewers().len() {
                if let Some(wish) = self.screens.active_mut().viewers_mut()[viewer]
                    .submission
                    .pending_hold
                    .take()
                {
                    self.ask_hold(viewer, wish, false);
                }
            }
            self.gather_submissions();
            self.session.controls_mut().inputs.settings.append(
                self.screens
                    .active_mut()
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
        if self.session.local().is_none() {
            self.screens.active_mut().note_lent_picture();
            let alpha = self.draw_viewers(dt, sample_alpha, viewport, lend)?;
            self.move_camera_on(dt);
            return Ok(alpha);
        }
        let queues = self.queues_before_frame();
        self.prepare_session_picture();
        self.seal_picture();
        let alpha = self.draw_viewers(dt, sample_alpha, viewport, lend)?;
        // What the menu changed about the world goes to its next tick.
        self.session.controls_mut().inputs.settings = std::mem::take(
            self.screens
                .active_mut()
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
            presentation: self.screens.active_mut(),
            hosted: self.session.services().hosted,
        }
    }
}

impl TestGame {
    /// Where the world's entities stand in a picture of `page`, on this screen.
    pub(super) fn standing<'a>(
        &'a self,
        page: &'a thrum_core::sim::PublicationPage,
    ) -> Standing<'a> {
        let published = self.screens.active().published();
        debug_assert!(std::ptr::eq(published.slots().page(), page));
        self.screens
            .active()
            .primary()
            .standing(&published.current().context, published.slots())
    }

    /// The committed tool view is allowed to be ahead of the displayed page.
    pub(super) fn committed(&self) -> Standing<'_> {
        let world = self.session.world();
        let state = world.state();
        let source = Source::Committed(world.authority().bindings(), world.read(), world.tick());
        self.screens.active().primary().places_from(
            crate::frame::standing::Placement {
                hierarchy: &state.hierarchy,
                environment: &state.environment,
                pause: state.pause.as_ref(),
            },
            source,
        )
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
        let view = &definition.views()[scene];
        self.screen_count(view.players && view.split.per_player)
    }

    fn arrange(&mut self, definition: &super::GameDefinition) {
        let scene = self.published().current().context.stage.scene;
        let view = &definition.views()[scene];
        self.seat_viewers(
            view.players && view.split.per_player,
            view.context,
            |screen, events, tick| {
                #[cfg(not(thrum_flat))]
                screen.figures.know(definition.assets(), &definition.art());
                if let Some(events) = events {
                    let before = events.counts_through(tick.checked_sub(1));
                    for callback in &definition.frames()[scene] {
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
        self.screens.active_mut().advance_input(dt);
        self.screens.active_mut().arrange(&self.definition);
        lend(self.screens.active_mut().viewers_mut());
        let attached = self.session.local().is_some();
        if attached {
            for viewer in 0..self.screens.active().viewers().len() {
                #[cfg(not(thrum_flat))]
                self.project_looks(viewer);
                self.screens.active_mut().viewers_mut()[viewer]
                    .submission
                    .asked_options
                    .get_mut()
                    .clone_from(&self.session.controls().inputs.settings);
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
        for (player, pause) in self.screens.active_mut().gather_submissions() {
            self.request_pause_for(player, crate::runtime::PauseAsk::Switch(pause));
        }
    }
}
