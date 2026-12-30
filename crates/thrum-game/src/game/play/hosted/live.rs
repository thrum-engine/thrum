//! The live shell. One launch owns one set of window controls and one
//! input sender. Scene construction consumes its launch exactly once.
//! Reload prepares a candidate on the existing device without replacing
//! the shell or the worker that owns a tick in flight.
#[cfg(target_arch = "wasm32")]
use std::cell::Cell;
#[cfg(any(feature = "dev", not(thrum_flat)))]
use std::sync::Arc;
#[cfg(thrum_ui)]
use std::time::Duration;

#[cfg(target_os = "macos")]
use thrum_app::InlineWorld;
use thrum_app::{Edits as _, Game, GameError, Gpu, PointerEvent, Prepared};
use thrum_controls::Controls;
use thrum_render::products::CookedSource;
#[cfg(feature = "dev")]
use thrum_render::runtime::FrameError;
#[cfg(target_os = "macos")]
use thrum_render::runtime::FrameWorld;
use thrum_render::runtime::RenderWorld;

#[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
use super::TicketClipboard;
#[cfg(all(thrum_ui, target_os = "macos"))]
use super::WindowInterface;
#[cfg(thrum_ui)]
use super::interface;
#[cfg(all(feature = "dev", target_os = "macos"))]
use super::reload;
#[cfg(not(target_arch = "wasm32"))]
use super::rules;
#[cfg(target_os = "macos")]
use super::watched;
use super::{
    Assets, DeviceEvent, PadRoute, RunningGame, ScreenEdits, SharedInput, Source, TestGame, World,
    bindings::Panel, key, prepare, rejected, shell, wants_pointer,
};
#[cfg(feature = "dev")]
use super::{DevFrames, frame_costs, late, picture, tools_keys};
#[cfg(all(feature = "sound", target_os = "macos"))]
use super::{SceneState, unseen};
#[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
use super::{content, moments, shaders};
#[cfg(target_os = "macos")]
use crate::Key;

#[cfg(all(feature = "dev", target_os = "macos"))]
struct FocusOnOpen;

#[cfg_attr(
    any(thrum_ui, target_os = "macos"),
    expect(
        clippy::struct_excessive_bools,
        reason = "the window's last readings are independent of one another"
    )
)]
/// One running platform shell. The app owns the device and calls back with
/// its generation, while the assembly and input stay local to this host.
/// No rule or published callback holds a window, command queue or device.
pub(in crate::game::play) struct LiveHost {
    #[cfg(all(feature = "dev", target_os = "macos"))]
    shader_trial: Option<thrum_render::live_shaders::LiveShaders>,
    assembly: Option<prepare::SceneAssembly>,
    /// Kept through scene replacement and loss of all GPU objects.
    #[cfg(not(thrum_flat))]
    products: Arc<thrum_animation::AssetCache>,
    /// Optional hardware a 3D game's look draws with, asked for when its device opens.
    app: thrum_app::HostApp,
    /// Draw at the picture's own size whatever it costs, where nobody plays to feel the rate.
    #[cfg(target_os = "macos")]
    offscreen: bool,
    /// Draw all of a picture before it is taken, with nothing that would come a moment later.
    #[cfg(target_os = "macos")]
    still: bool,
    input: SharedInput,
    panel: Panel,
    seen_reload_generation: u64,
    #[cfg(feature = "dev")]
    tools_keys: tools_keys::Keys,
    #[cfg(feature = "dev")]
    dev_frames: Option<Arc<DevFrames>>,
    #[cfg(all(feature = "dev", target_os = "macos"))]
    dev_front: Option<FocusOnOpen>,
    #[cfg(thrum_ui)]
    has_interface: bool,
    /// What the screen says in words, for the shell.
    #[cfg(thrum_ui)]
    reader: interface::reader::Reader,
    capture: bool,
    raw_pointer: bool,
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    window_ask: thrum_app::WindowAsk,
    queue_pointer: bool,
    scene_entry: Option<super::super::scene_entry::Report>,
    #[cfg(target_os = "macos")]
    proof_input: Option<std::path::PathBuf>,
    #[cfg(target_os = "macos")]
    window_witness: Option<watched::Watched>,
    #[cfg(all(thrum_ui, target_os = "macos"))]
    interface_script: Option<thrum_app::InterfaceScript>,
    #[cfg(all(thrum_ui, target_os = "macos"))]
    window_interface: WindowInterface,
    #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
    ticket_clipboard: TicketClipboard,
    pad: Option<Box<dyn PadRoute>>,
    /// The cost rows of completed pictures, while the page's `window.thrum.costs` records them.
    #[cfg(target_arch = "wasm32")]
    costs: Option<Vec<serde_json::Value>>,
    #[cfg(target_arch = "wasm32")]
    last_particles: std::rc::Rc<Cell<(u64, usize)>>,
}

impl LiveHost {
    /// Only editing source needs a way to build another game.
    #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
    pub(in crate::game::play) fn install_entry(&mut self, entry: Option<fn() -> crate::Game>) {
        self.assembly
            .as_mut()
            .expect("the host has not been prepared")
            .dev_entry = entry;
    }

    #[cfg(all(thrum_ui, target_os = "ios"))]
    pub(in crate::game::play) fn reader(&self) -> interface::reader::Reader {
        self.reader.clone()
    }

    pub(in crate::game::play) fn input(&self) -> SharedInput {
        self.input.clone()
    }

    pub(in crate::game::play) fn new(
        game: TestGame,
        assets: Assets,
        cooked: Option<CookedSource>,
    ) -> crate::Result<Self> {
        #[cfg(feature = "dev")]
        game.session.diagnostics().often();
        #[cfg(feature = "multiplayer")]
        let game = RunningGame::Solo(Box::new(game));
        Self::with_game(game, assets, cooked)
    }

    /// Draw for a file or an agent rather than a window. A 3D game's picture then keeps its size:
    /// other work on the machine would otherwise shrink it, and nobody plays to feel the rate.
    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn offscreen(mut self) -> Self {
        self.offscreen = true;
        self
    }

    /// Draw for whoever looks at one picture at a time. Ground that would come up in the next
    /// moments of play is there in this one.
    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn still(mut self) -> Self {
        self.still = true;
        self.offscreen()
    }

    pub(in crate::game::play) fn with_game(
        mut game: RunningGame,
        assets: Assets,
        cooked: Option<CookedSource>,
    ) -> crate::Result<Self> {
        game.session.services_mut().hosted = true;
        game.session.inbox().clear();
        #[cfg(not(thrum_flat))]
        let art = game.definition.art();
        #[cfg(not(thrum_flat))]
        game.screens
            .active_mut()
            .primary_mut()
            .figures
            .know(&assets, art.figures, art.cloths);
        if !assets.effects.is_empty() {
            game.install_effects(assets.effects.clone());
        }
        #[cfg(feature = "sound")]
        let deep = game.is_3d();
        #[cfg(all(feature = "sound", feature = "dev"))]
        let keeps = game.tools.link().is_some();
        #[cfg(all(feature = "sound", not(feature = "dev")))]
        let keeps = false;
        #[cfg(feature = "sound")]
        let hears = [deep, game.definition.weather(), keeps];
        #[cfg(all(feature = "sound", any(target_os = "macos", target_os = "ios")))]
        {
            crate::sound::output::device::open(
                game.screens.active_mut().primary_mut().speaker.get_mut(),
                &assets.sounds,
                &assets.tracks,
                assets.store.as_deref(),
                hears,
            );
        }
        #[cfg(all(feature = "sound", target_arch = "wasm32"))]
        crate::sound::output::device::open(
            game.screens.active_mut().primary_mut().speaker.get_mut(),
            &assets.sounds,
            &assets.tracks,
            cooked.as_ref(),
            hears,
        );
        Self::assembling(game, assets, cooked)
    }

    fn assembling(
        game: RunningGame,
        assets: Assets,
        cooked: Option<CookedSource>,
    ) -> crate::Result<Self> {
        let (assembly, panel) =
            prepare::SceneAssembly::new(game, assets, cooked, prepare::Start::Launch)?;
        let game = &assembly.game;
        #[cfg(thrum_flat)]
        let look = thrum_render::look::Look::reference();
        #[cfg(not(thrum_flat))]
        let look = if game.is_3d() {
            game.screens.active().look().drawn()
        } else {
            thrum_render::look::Look::reference()
        };
        Ok(Self {
            #[cfg(all(feature = "dev", target_os = "macos"))]
            shader_trial: None,
            app: shell::application(game.is_3d(), &look),
            #[cfg(target_os = "macos")]
            offscreen: false,
            #[cfg(target_os = "macos")]
            still: false,
            #[cfg(thrum_ui)]
            has_interface: assembly.requirements.interface,
            #[cfg(thrum_ui)]
            reader: interface::reader::Reader::default(),
            #[cfg(feature = "dev")]
            tools_keys: tools_keys::Keys::of(
                game.session
                    .services()
                    .dev_key
                    .filter(|_| game.tools.link().is_some()),
                |name| game.session.world().state().players.input.binds(name),
            ),
            #[cfg(all(feature = "dev", target_os = "macos"))]
            dev_front: None,
            #[cfg(feature = "dev")]
            dev_frames: game.tools.link().is_some().then(Arc::default),
            #[cfg(not(thrum_flat))]
            products: Arc::clone(game.screens.active().asset_cache()),
            assembly: Some(assembly),
            input: SharedInput::default(),
            panel,
            seen_reload_generation: 0,
            capture: false,
            raw_pointer: false,
            #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
            window_ask: thrum_app::WindowAsk::default(),
            queue_pointer: true,
            scene_entry: None,
            #[cfg(target_os = "macos")]
            proof_input: None,
            #[cfg(target_os = "macos")]
            window_witness: None,
            #[cfg(all(thrum_ui, target_os = "macos"))]
            interface_script: None,
            #[cfg(all(thrum_ui, target_os = "macos"))]
            window_interface: Arc::default(),
            #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
            ticket_clipboard: Arc::default(),
            pad: None,
            #[cfg(target_arch = "wasm32")]
            costs: None,
            #[cfg(target_arch = "wasm32")]
            last_particles: std::rc::Rc::new(Cell::new((0, 0))),
        })
    }

    /// Start or stop recording cost rows, with GPU timing, and hand back the rows recorded since
    /// the last call.
    #[cfg(target_arch = "wasm32")]
    pub(in crate::game::play) fn record_costs(&mut self, on: bool) -> Vec<serde_json::Value> {
        let rows = self.costs.take().unwrap_or_default();
        if on {
            self.costs = Some(Vec::new());
        }
        rows
    }

    /// Share the trial's shader session with the renderer for this launch.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(in crate::game::play) fn use_shader_trial(
        &mut self,
        shaders: &thrum_render::live_shaders::LiveShaders,
    ) {
        self.shader_trial = Some(shaders.clone());
    }

    /// Read the shell's gamepad route each frame and send it the game's rumble.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    pub(in crate::game::play) fn use_pad(&mut self, pad: Box<dyn PadRoute>) {
        self.pad = Some(pad);
    }

    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(in crate::game::play) fn request_window_focus(&mut self) {
        self.dev_front = Some(FocusOnOpen);
    }

    #[cfg(all(feature = "dev", target_arch = "wasm32"))]
    pub(in crate::game::play) fn tools_url(&mut self, url: Option<String>) {
        self.tools_keys.open_at(url);
    }

    #[cfg(feature = "dev")]
    pub(in crate::game::play) fn is_tools_key(&self, code: thrum_app::KeyCode) -> bool {
        self.tools_keys.is_key(code)
    }

    #[cfg(feature = "dev")]
    fn tools_key(&mut self, code: thrum_app::KeyCode, pressed: bool) -> bool {
        self.tools_keys.key(&self.input, code, pressed)
    }

    #[cfg(feature = "dev")]
    pub(in crate::game::play) fn tools_pointer(&mut self, button: usize, pressed: bool) -> bool {
        self.tools_keys.pointer(&self.input, button, pressed)
    }

    pub(in crate::game::play) fn report_entries(
        &mut self,
        entry: super::super::scene_entry::Report,
    ) {
        self.scene_entry = Some(entry);
    }

    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn proof_input(&mut self, path: std::path::PathBuf) {
        self.proof_input = Some(path);
    }

    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn rate(&self) -> u32 {
        self.assembly
            .as_ref()
            .expect("unprepared game")
            .game
            .definition
            .program()
            .rate()
    }
    /// Hand off one assembly. The shell keeps the input sender, controls
    /// and reading handles needed after the prepared world starts ticking.
    fn request(&mut self) -> Result<prepare::Request, GameError> {
        let assembly = self
            .assembly
            .take()
            .ok_or_else(|| GameError::Rejected("game was already prepared".into()))?;
        #[cfg(target_os = "macos")]
        let interactive =
            !self.offscreen && self.proof_input.is_none() && self.window_witness.is_none();
        #[cfg(all(thrum_ui, target_os = "macos"))]
        let interactive = interactive && self.interface_script.is_none();
        #[cfg(target_os = "ios")]
        let interactive = true;

        let mut frame = prepare::FrameStart::new(&self.input);
        #[cfg(not(target_arch = "wasm32"))]
        {
            frame.pace = rules::Pace::live(interactive);
        }
        #[cfg(target_os = "macos")]
        {
            frame.proof_input = self.proof_input.take();
            frame.window_record = self
                .window_witness
                .as_ref()
                .map(watched::Watched::record)
                .transpose()
                .map_err(rejected)?;
        }
        #[cfg(all(thrum_ui, target_os = "macos"))]
        {
            frame.window_interface = self
                .interface_script
                .as_ref()
                .map(|_| Arc::clone(&self.window_interface));
        }
        #[cfg(feature = "dev")]
        frame.dev_frames.clone_from(&self.dev_frames);
        frame.scene_entry = self.scene_entry.take();
        frame.pad = self.pad.take();

        Ok(prepare::Request {
            #[cfg(not(thrum_flat))]
            products: Arc::clone(&self.products),
            assembly,
            frame,
            #[cfg(target_os = "macos")]
            offscreen: self.offscreen,
            #[cfg(target_os = "macos")]
            still: self.still,
            #[cfg(thrum_ui)]
            reader: self.reader.clone(),
            #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
            ticket_clipboard: Arc::clone(&self.ticket_clipboard),
            #[cfg(all(thrum_ui, feature = "dev", target_os = "macos"))]
            output: None,
            #[cfg(target_arch = "wasm32")]
            last_particles: std::rc::Rc::clone(&self.last_particles),
        })
    }

    #[cfg(target_os = "ios")]
    pub(in crate::game::play) async fn prepare_ios(
        &mut self,
        gpu: Gpu<'_>,
    ) -> Result<RenderWorld<World, Source>, GameError> {
        Ok(Box::pin(self.request()?.prepare(gpu)).await?.host)
    }

    #[cfg(all(thrum_ui, target_os = "macos"))]
    pub(in crate::game::play) fn script_window(&mut self, input: std::path::PathBuf) {
        let output = input.with_extension("record.json");
        self.interface_script = Some(thrum_app::InterfaceScript { input, output });
    }

    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn watch_window(
        &mut self,
        path: &std::path::Path,
        prove_pointer: bool,
    ) -> std::io::Result<()> {
        self.window_witness = Some(watched::Watched::begin(path, prove_pointer)?);
        Ok(())
    }
}

#[cfg(all(feature = "sound", target_os = "macos"))]
impl LiveHost {
    /// Keep all that a player would have heard of this run, or of one sound in it, for whoever
    /// listens to it.
    pub(in crate::game::play) fn keep_heard(&mut self, only: Option<&str>) -> Result<(), String> {
        if let Some(assembly) = &mut self.assembly
            && let Some(output) = &mut assembly
                .game
                .screens
                .active_mut()
                .primary_mut()
                .speaker
                .get_mut()
                .output
        {
            output.keep_all();
            output.only(only)?;
        }
        Ok(())
    }

    /// Play this game without drawing it, for pictures of this size.
    pub(in crate::game::play) fn unseen(
        mut self,
        extent: [u32; 2],
    ) -> Result<unseen::Unseen, GameError> {
        let game = self
            .assembly
            .take()
            .map(|assembly| assembly.game)
            .ok_or_else(|| rejected("game was already prepared"))?;
        #[cfg(thrum_ui)]
        let interface = self
            .has_interface
            .then(|| interface::Display::new(&game.definition.theme()))
            .transpose()?
            .map(SceneState::new);
        let mut frame = prepare::FrameStart::new(&self.input);
        frame.scene_entry = self.scene_entry.take();
        frame.pad = self.pad.take();
        let world = frame.world(
            SceneState::new(game),
            #[cfg(thrum_ui)]
            interface,
        )?;
        Ok(unseen::Unseen::new(world, extent))
    }
}

impl Game for LiveHost {
    #[cfg(all(feature = "dev", target_os = "macos"))]
    fn shader_session(&self) -> Option<&thrum_render::live_shaders::LiveShaders> {
        self.shader_trial.as_ref()
    }

    fn host_app(&self) -> thrum_app::HostApp {
        self.app.clone()
    }

    type World = World;
    type Scene = Source;
    type Edits = ScreenEdits;
    type Readback = Readback;

    #[cfg(target_os = "macos")]
    fn inline_world(
        world: &mut World,
    ) -> Option<&mut dyn InlineWorld<Page = <World as FrameWorld>::Page>> {
        Some(world)
    }

    async fn prepare<'a>(
        &'a mut self,
        gpu: Gpu<'a>,
        _: Box<dyn Fn() + Send>,
    ) -> Result<Prepared<World, Source>, GameError> {
        Box::pin(self.request()?.prepare(gpu)).await
    }

    fn controls(&self) -> &Controls {
        self.panel.controls()
    }
    fn controls_mut(&mut self) -> &mut Controls {
        self.panel.controls_mut()
    }

    #[cfg(feature = "dev")]
    fn shortcut_key(&mut self, code: thrum_app::KeyCode, pressed: bool, repeat: bool) -> bool {
        if repeat {
            self.is_tools_key(code)
        } else {
            self.tools_key(code, pressed)
        }
    }

    fn key(
        &mut self,
        code: thrum_app::KeyCode,
        pressed: bool,
    ) -> Result<thrum_app::KeyResponse, GameError> {
        #[cfg(feature = "dev")]
        if self.tools_key(code, pressed) {
            return Ok(thrum_app::KeyResponse::Input);
        }
        #[cfg(thrum_ui)]
        if self.has_interface {
            self.interface_input(
                thrum_app::interface_key(code, pressed, false, false),
                Duration::ZERO,
            )?;
            return Ok(thrum_app::KeyResponse::Input);
        }
        if let Some(key) = key(code) {
            self.input.push(DeviceEvent::Key(key, pressed));
            Ok(thrum_app::KeyResponse::Input)
        } else {
            Ok(thrum_app::KeyResponse::Ignored)
        }
    }

    fn pointer_capture(&self) -> Option<bool> {
        self.queue_pointer.then_some(self.capture)
    }

    fn raw_pointer(&self) -> bool {
        self.raw_pointer
    }

    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    fn window_is(&mut self, state: thrum_app::WindowState) {
        self.input.push(DeviceEvent::Window(state));
    }

    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    fn window_ask(&self) -> thrum_app::WindowAsk {
        self.window_ask
    }

    fn pointer_event(&mut self, event: PointerEvent) {
        #[cfg(all(feature = "dev", target_os = "macos"))]
        if let PointerEvent::Button(button, pressed) = event
            && self.tools_pointer(button, pressed)
        {
            return;
        }
        #[cfg(target_os = "macos")]
        if let PointerEvent::Captured(captured) = event
            && let Some(witness) = &mut self.window_witness
            && witness.pointer(captured, self.capture)
        {
            self.input.extend([
                DeviceEvent::Pointer(event),
                DeviceEvent::Key(Key::Tab, true),
                DeviceEvent::Key(Key::Tab, false),
            ]);
            return;
        }
        self.input.push(DeviceEvent::Pointer(event));
    }

    fn focus_lost(&mut self) -> Result<(), GameError> {
        #[cfg(feature = "dev")]
        self.tools_keys.let_go();
        self.input.push(DeviceEvent::FocusLost);
        Ok(())
    }

    #[cfg(all(feature = "dev", target_os = "macos"))]
    fn wants_window_focus(&self) -> bool {
        self.dev_front.is_some()
    }

    #[cfg(any(feature = "dev", target_arch = "wasm32"))]
    fn frame_timing_demand(&self) -> Option<bool> {
        #[cfg(target_arch = "wasm32")]
        if self.costs.is_some() {
            return Some(true);
        }
        #[cfg(feature = "dev")]
        return self.dev_frames.as_deref().map(DevFrames::timing_demand);
        #[cfg(not(feature = "dev"))]
        None
    }

    #[cfg(any(feature = "dev", target_arch = "wasm32"))]
    fn observe_frame(&mut self, sample: &thrum_render::runtime::FrameSample) {
        #[cfg(target_arch = "wasm32")]
        if let Some(rows) = &mut self.costs {
            let mut row = super::super::costs::row(sample);
            let (ns, alive) = self.last_particles.get();
            if let Some(map) = row.as_object_mut() {
                map.insert("particles_cpu_ns".into(), serde_json::json!(ns));
                map.insert("particles_alive".into(), serde_json::json!(alive));
            }
            rows.push(row);
        }
        #[cfg(feature = "dev")]
        if let Some(frames) = &self.dev_frames {
            frames.observe(sample);
        }
    }

    #[cfg(feature = "dev")]
    fn picture_request(&self) -> Option<u64> {
        self.dev_frames.as_deref()?.picture_request()
    }

    #[cfg(feature = "dev")]
    fn observe_picture(
        &mut self,
        turn: u64,
        image: Result<thrum_render::runtime::SubmittedImage, FrameError>,
    ) {
        if let Some(frames) = &self.dev_frames {
            frames.receive(turn, image);
        }
    }

    fn take_edits(&mut self) -> (ScreenEdits, Option<bool>) {
        (self.frame_edits(), None)
    }

    fn frame_edits(&mut self) -> ScreenEdits {
        self.panel.edits()
    }

    fn replay(&self) -> ScreenEdits {
        ScreenEdits::default()
    }

    #[cfg(thrum_ui)]
    fn wants_interface_input(&self) -> bool {
        self.has_interface
    }

    #[cfg(thrum_ui)]
    fn wants_interface_output(&self) -> bool {
        // A live edit can introduce the first UI while the window stays put.
        #[cfg(all(feature = "dev", target_os = "macos"))]
        if self.dev_frames.is_some() {
            return true;
        }
        self.has_interface
    }

    #[cfg(thrum_ui)]
    fn interface_output(&mut self, output: thrum_app::OutputMetrics) -> ScreenEdits {
        ScreenEdits {
            output: Some(output),
            ..ScreenEdits::default()
        }
    }

    #[cfg(thrum_ui)]
    fn interface_input(
        &mut self,
        event: thrum_ui::Event<thrum_app::KeyCode>,
        _: Duration,
    ) -> Result<thrum_app::KeyResponse, GameError> {
        #[cfg(feature = "dev")]
        {
            use thrum_ui::{Contact, Event};
            let consumed = match &event {
                Event::Press {
                    contact: Contact::Key(code),
                    ..
                }
                | Event::Repeat(Contact::Key(code)) => self.tools_key(*code, true),
                Event::Release(Contact::Key(code), _) | Event::Cancel(Contact::Key(code)) => {
                    self.tools_key(*code, false)
                }
                Event::Press {
                    contact: Contact::Pointer(button),
                    ..
                } => self.tools_pointer(usize::from(*button), true),
                Event::Release(Contact::Pointer(button), _)
                | Event::Cancel(Contact::Pointer(button)) => {
                    self.tools_pointer(usize::from(*button), false)
                }
                Event::Interrupted => {
                    self.tools_keys.let_go();
                    false
                }
                _ => false,
            };
            if consumed {
                return Ok(thrum_app::KeyResponse::Input);
            }
        }
        self.input.push(DeviceEvent::Interface(event));
        Ok(thrum_app::KeyResponse::Input)
    }

    #[cfg(thrum_ui)]
    fn spoken(&mut self) -> Option<thrum_ui::Spoken> {
        self.reader.take()
    }

    #[cfg(thrum_ui)]
    fn reader_listens(&mut self, listens: bool) {
        self.reader.want(listens);
    }

    #[cfg(all(thrum_ui, target_os = "macos"))]
    fn interface_script(&self) -> Option<&thrum_app::InterfaceScript> {
        self.interface_script.as_ref()
    }

    #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
    fn take_clipboard_copy(&mut self) -> Option<String> {
        self.ticket_clipboard
            .lock()
            .expect("ticket clipboard")
            .copy
            .take()
    }

    #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
    fn clipboard_result(&mut self, access: thrum_app::ClipboardAccess, allowed: bool) {
        if matches!(access, thrum_app::ClipboardAccess::Write) {
            self.ticket_clipboard
                .lock()
                .expect("ticket clipboard")
                .written = Some(allowed);
        }
    }

    #[cfg(all(thrum_ui, target_os = "macos"))]
    fn interface_witness(&self) -> Option<String> {
        self.window_interface
            .lock()
            .expect("window interface witness")
            .as_ref()
            .map(serde_json::Value::to_string)
    }

    fn apply(host: &mut RenderWorld<World, Source>, edits: ScreenEdits) -> Result<(), GameError> {
        #[cfg(feature = "dev")]
        {
            let notes = late::arrives(&mut host.source().game.borrow_mut());
            host.device_capabilities().site().follow(&notes);
            #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
            late::for_a_tool(&notes, "go to a tick or a saved change", || {
                content::apply(host);
                moments::apply(host);
                shaders::apply(host);
                #[cfg(target_os = "macos")]
                reload::apply_pending(host);
            });
        }
        #[cfg(feature = "dev")]
        picture::report_look(host);
        if let Some(why) = host.device_capabilities().take_ray_failure() {
            crate::notice::say(&format!(
                "thrum: this picture goes on without rays, because they could not be made ready: {why}"
            ));
        }
        let prior = host.last_submission();
        let source = host.continuous_source_mut();
        source.begin_frame(prior);
        if !edits.is_empty() {
            source
                .game
                .borrow_mut()
                .screens
                .active_mut()
                .primary_mut()
                .activity
                .redraw = true;
        }
        if !edits.settings.is_empty() {
            let mut game = source.game.borrow_mut();
            for (key, value) in edits.settings {
                game.panel_edit_from_screen(&key, &value)
                    .map_err(rejected)?;
            }
        }
        #[cfg(thrum_ui)]
        if let Some(output) = edits.output {
            #[cfg(all(feature = "dev", target_os = "macos"))]
            {
                source.interface_output = Some(output);
            }
            if let Some(interface) = &source.interface {
                interface.borrow_mut().output(output);
            }
        }
        Ok(())
    }

    fn readback(host: &RenderWorld<World, Source>) -> Readback {
        let latest = host.last_submission();
        let source = host.source();
        let reload_generation = source.reload_generation;
        let mut game = source.game.borrow_mut();
        #[cfg(feature = "dev")]
        if let Some(frames) = &host.world().dev_frames {
            let mut mail = frames.costs();
            if let Some((session, submission)) = mail.captured(latest)
                && game.tools.link().is_some()
            {
                let bound = frame_costs::bound(
                    session,
                    submission,
                    game.digest(),
                    mail.call.take(),
                    thrum_app::frame_costs::declared(host),
                    mail.sheets(),
                    frame_costs::row_storage(&host.storage_report()),
                    game.seen_solid().or_else(|| {
                        let view = source.picture.as_ref()?.view;
                        Some(crate::dev::costs::Seen::Flat(
                            view.centre,
                            view.pixels_per_unit,
                        ))
                    }),
                    game.is_3d().then(|| {
                        thrum_app::frame_costs::scene(host, &game.screens.active().look().drawn())
                    }),
                );
                let link = game.tools.link_mut().as_mut().expect("attached tool");
                link.costs.bind(bound);
                mail.join(&mut link.costs);
            }
        }
        #[cfg_attr(
            not(target_os = "macos"),
            expect(unused_variables, reason = "only the Mac window records submissions")
        )]
        let submitted = source.commit_submission(&mut game, latest);
        #[cfg(feature = "dev")]
        if let Some(link) = game.tools.link_mut() {
            link.late.submitted(latest);
        }
        let wants_pointer = wants_pointer(&game);
        let raw_pointer = game.wants_raw_pointer();
        #[cfg(feature = "dev")]
        let settings = (game.session.local().is_some() && game.has_settings())
            .then(|| game.settings_panel_clamping(true).ok())
            .flatten()
            .map(|(panel, _)| panel.controls);
        #[cfg(not(feature = "dev"))]
        let settings = None;
        #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
        let window_ask = game.window_ask();
        drop(game);
        #[cfg(target_os = "macos")]
        if submitted && let Some(record) = &host.world().window_record {
            record.picture(&host.world().witness());
        }
        #[cfg(all(thrum_ui, target_os = "macos"))]
        if submitted && let Some(record) = &host.world().window_interface {
            let world = host.world().witness();
            let shown = &world["interface"];
            let boxes = shown["layout"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| serde_json::json!([row["node"], row["origin"], row["size"]]))
                .collect::<Vec<_>>();
            *record.lock().expect("window interface witness") = Some(serde_json::json!({
                "drawn": latest,
                "scale": shown["scale"],
                "boxes": boxes,
                "world": world,
                "wants_pointer": wants_pointer,
            }));
        }
        Readback {
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            has_interface: source.interface.is_some() && !source.bare,
            wants_pointer,
            raw_pointer,
            #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
            window_ask,
            settings,
            reload_generation,
        }
    }

    fn observe(&mut self, readback: Readback) {
        self.capture = readback.wants_pointer;
        self.raw_pointer = readback.raw_pointer;
        #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
        {
            self.window_ask = readback.window_ask;
        }
        // What follows is the maker's panel and a reload.
        if !cfg!(feature = "dev") {
            return;
        }
        if readback.reload_generation == self.seen_reload_generation {
            self.panel.publish(readback.settings);
        } else {
            self.seen_reload_generation = readback.reload_generation;
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            {
                self.has_interface = readback.has_interface;
            }
            self.panel.reload(readback.settings);
        }
    }
}

pub(in crate::game::play) struct Readback {
    #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
    has_interface: bool,
    wants_pointer: bool,
    raw_pointer: bool,
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    window_ask: thrum_app::WindowAsk,
    settings: Option<Controls>,
    reload_generation: u64,
}

#[cfg(test)]
mod tests {
    use super::super::SceneState;
    use super::{Assets, DeviceEvent, GameError, LiveHost};
    use crate::{Game as Definition, Scene};

    fn launched() -> crate::Result<LiveHost> {
        LiveHost::new(
            Definition::new("One host")
                .scene(|_: &mut Scene| {})
                .test()?,
            Assets::default(),
            None,
        )
    }

    #[test]
    fn only_the_first_request_can_take_the_scene_and_its_queue() -> crate::Result {
        let mut first = launched()?;
        let mut other = launched()?;
        let request = first.request().unwrap();
        #[cfg(not(thrum_flat))]
        {
            use std::sync::Arc;
            assert!(Arc::ptr_eq(&first.products, &request.products));
            assert!(Arc::ptr_eq(
                &first.products,
                request.assembly.game.screens.active().asset_cache()
            ));
            assert!(!Arc::ptr_eq(&first.products, &other.products));
        }
        assert!(
            matches!(first.request(), Err(GameError::Rejected(message)) if message == "game was already prepared")
        );
        first.input().push(DeviceEvent::FocusLost);
        let mut world = request
            .frame
            .world(
                SceneState::new(request.assembly.game),
                #[cfg(thrum_ui)]
                None,
            )
            .unwrap();
        let other = other.request().unwrap();
        let mut second = other
            .frame
            .world(
                SceneState::new(other.assembly.game),
                #[cfg(thrum_ui)]
                None,
            )
            .unwrap();
        assert!(second.input.drain().next().is_none());
        let mut events = world.input.drain();
        assert!(matches!(events.next(), Some(DeviceEvent::FocusLost)));
        assert!(events.next().is_none());
        Ok(())
    }
}
