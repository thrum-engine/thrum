use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::SocketAddr,
};

use serde::Deserialize;
use serde_json::Value;
#[cfg(any(target_arch = "wasm32", target_os = "ios"))]
use serde_json::json;
use thrum_link::Link;

use super::SeatAction;
use crate::game::observation::hands::{Hand, Hands};

pub(crate) use thrum_link::VERSION;

pub(crate) type Envelope = thrum_link::Envelope<Request>;

#[derive(Clone, Copy)]
pub(crate) struct Address(SocketAddr);

impl Address {
    pub(crate) fn loopback(address: SocketAddr) -> crate::Result<Self> {
        if address.ip().is_loopback() {
            Ok(Self(address))
        } else {
            Err(crate::Error::invalid(
                "dev link",
                "expected a loopback socket address",
            ))
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub(crate) enum Group {
    Prefab { name: String },
    Unassigned,
    Component { name: String },
}

#[derive(Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub(crate) enum Request {
    Status,
    Picture {
        /// Ticks to step in the host call whose submission the picture captures, so the
        /// picture serves them.
        #[serde(default)]
        step: u32,
        /// What to draw over the game in this picture.
        #[serde(default)]
        show: Vec<Layer>,
        /// Build a 3D picture up from nothing, so that it owes nothing to what was drawn before
        /// it and can be compared with another.
        #[serde(default)]
        fresh: bool,
        /// It is the first of a turn that is compared with the same one after a save.
        #[serde(default)]
        starts: bool,
        /// How many pixels across and down this picture has, and the next. Only a game without a
        /// window can change that.
        #[serde(default)]
        size: Option<[u32; 2]>,
    },
    /// Draw these over the running game from now on, for the player to see.
    Show {
        show: Vec<Layer>,
    },
    /// What one pixel of the picture is, and why it looks as it does. With no place, what the
    /// person points at.
    Pixel(Pointed),
    /// Have the person's pointer pick things until this subscription ends, and hear what it finds.
    WatchPointing,
    FrameCosts(CostsAsked),
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    ReloadContent,
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    ReloadShader {
        shaders: BTreeMap<String, String>,
    },
    /// Bring the running picture up to the engine's saved shader files.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    ReloadEngineShaders,
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    ReloadEffects {
        effects: BTreeMap<String, Value>,
    },
    #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
    TraceInspect {
        tick: u64,
        #[serde(default)]
        input: Option<String>,
        viewport: [u32; 2],
    },
    #[cfg(all(thrum_play, thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
    TraceRange {
        tick: u64,
        ticks: u64,
    },
    /// The world some seconds before a tick, to keep what was played from there.
    Moment {
        /// The tick it ends at. The last, if absent.
        #[serde(default)]
        tick: Option<u64>,
        /// How long before it, 30 if absent.
        #[serde(default)]
        seconds: Option<u32>,
    },
    /// Stand at a tick that was played already, before or after this one.
    Go {
        tick: u64,
    },
    /// Forget what was played after the tick the game was sent to.
    TakeOver,
    /// Tell the person at the screen something, over the picture for a few seconds.
    Say {
        text: String,
    },
    #[cfg(feature = "dev")]
    TraceRecording {
        tick: u64,
        offset: usize,
        /// The tick whose world the recording must also hold.
        #[serde(default)]
        from: Option<u64>,
    },
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    TracePrepare {
        tick: u64,
        #[serde(default)]
        input: Option<String>,
        viewport: [u32; 2],
        /// Report the digest this replay computed at each tick it reached.
        #[serde(default)]
        digests: bool,
    },
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    TraceCommit,
    Catalog,
    RuleOrder,
    Census,
    /// The digest with every resource and entity, which a tool compares with another.
    World,
    Entities {
        group: Group,
        #[serde(default)]
        has: Option<String>,
        #[serde(default)]
        components: Vec<String>,
        limit: usize,
    },
    Entity {
        entity: String,
        #[serde(default)]
        components: Vec<String>,
        #[serde(default)]
        field: Vec<String>,
    },
    Resource {
        name: String,
        #[serde(default)]
        field: Vec<String>,
    },
    WatchEntity {
        entity: String,
        #[serde(default)]
        components: Vec<String>,
        #[serde(default)]
        field: Vec<String>,
    },
    /// What one walker, or everybody who walks or has senses, has in mind, in words.
    Minds {
        #[serde(default)]
        entity: Option<String>,
    },
    /// How the last picture had one figure or every figure, and the worst steps of late.
    Figure {
        #[serde(default)]
        entity: Option<String>,
        #[serde(default)]
        worst: usize,
    },
    /// What a player would have heard in the last seconds, as a WAV file with the report in it.
    #[cfg(all(feature = "sound", thrum_play))]
    Listen {
        #[serde(default)]
        seconds: Option<f64>,
        /// The ticks that were stepped for it, which it tells of when no seconds are named.
        #[serde(default)]
        ticks: u32,
        /// Tell of the sound that `listen_to` named, by itself.
        #[serde(default)]
        only: bool,
    },
    /// Hear one sound by itself from now on, until the next `listen`.
    #[cfg(all(feature = "sound", thrum_play))]
    ListenTo {
        sound: String,
    },
    WatchProfile,
    /// Draw what they have in mind over the running game until this is stopped.
    WatchMinds,
    Stop {
        subscription: u64,
    },
    SetComponent {
        entity: String,
        name: String,
        field: Vec<String>,
        value: Value,
    },
    SetResource {
        name: String,
        field: Vec<String>,
        value: Value,
    },
    Spawn {
        prefab: String,
    },
    Despawn {
        entity: String,
    },
    Settings,
    SetSetting {
        #[serde(flatten)]
        edit: thrum_link::EditRequest,
    },
    /// The sky, the camera and the look of the running 3D scene, as controls.
    SceneValues,
    SetSceneValue(SceneValue),
    /// The line that made an entity, or those that say how the running scene is seen.
    Made {
        #[serde(default)]
        entity: Option<String>,
    },
    Input {
        #[serde(flatten)]
        action: SeatAction,
    },
    /// Work the screen as a player does, and read what it says.
    Screen {
        #[serde(flatten)]
        hand: Hand,
    },
    Pause,
    Resume,
    Mark,
    Rewind {
        #[serde(default)]
        mark: Option<String>,
    },
    Step {
        ticks: u32,
    },
    Network,
    SetNetwork {
        #[serde(default)]
        delay_ms: u64,
        #[serde(default)]
        jitter_ms: u64,
        #[serde(default)]
        loss_ppm: u32,
        #[serde(default)]
        seat: Option<usize>,
    },
    TakeReloadHandoff,
    CodeReload {
        library: String,
        pass: Value,
    },
}

/// A number of a scene's sky, camera or look that a tool sets.
#[derive(Deserialize)]
pub(crate) struct SceneValue {
    pub(crate) key: String,
    pub(crate) value: f32,
    /// The scene that it is of, where that may not be the running one.
    #[serde(default)]
    pub(crate) scene: Option<String>,
    /// Whether the scene has it again when it starts anew. The tool that wrote it into the source
    /// lets it go.
    #[serde(default = "yes")]
    pub(crate) hold: bool,
}

const fn yes() -> bool {
    true
}

/// Where a tool points.
#[derive(Default, Deserialize)]
#[cfg_attr(
    not(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )),
    expect(dead_code, reason = "only a game with a picture answers")
)]
pub(crate) struct Pointed {
    #[serde(default)]
    pub(crate) x: Option<u32>,
    #[serde(default)]
    pub(crate) y: Option<u32>,
    /// Name this entity, and not a pixel's.
    #[serde(default)]
    pub(crate) entity: Option<String>,
    /// Mark it for the person at the screen. With no place and no entity, take the mark away.
    #[serde(default)]
    pub(crate) show: bool,
    /// Explain its light as well, and with true draw the game without one part of its picture at a
    /// time.
    #[serde(default)]
    pub(crate) parts: Option<bool>,
}

/// Something that is drawn over a game for whoever makes it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Layer {
    /// The ground that walkers know, their ways, what each one sees and the places he remembers.
    Minds,
    /// The joints between bodies, how hard things press each other, and the wheels of cars.
    Physics,
    /// Every collider, sensor and piece of level, what the last tick asked of them and what it met.
    Solid,
}

/// Which layers are drawn.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Layers {
    pub(crate) minds: bool,
    pub(crate) physics: bool,
    pub(crate) solid: bool,
}

impl Layers {
    pub(crate) fn of(layers: &[Layer]) -> Self {
        Self {
            minds: layers.contains(&Layer::Minds),
            physics: layers.contains(&Layer::Physics),
            solid: layers.contains(&Layer::Solid),
        }
    }
}

/// A pixel an agent asked about, until the host has drawn the answer.
#[cfg(all(thrum_play, target_os = "macos"))]
#[derive(Clone, Debug)]
pub(crate) struct PixelAsk {
    pub(crate) id: u64,
    pub(crate) pixel: [u32; 2],
    pub(crate) parts: bool,
    /// What the pixel is, which was asked first.
    pub(crate) identity: Value,
}

/// What a tool asks of the costs of pictures.
#[derive(Clone, Copy, Deserialize)]
pub(crate) struct CostsAsked {
    #[serde(default)]
    pub(crate) operation: CostOperation,
    /// GPU timing for armed frames; absent means on.
    #[serde(default)]
    pub(crate) gpu: Option<bool>,
    #[serde(default)]
    pub(crate) session: Option<u64>,
    #[serde(default)]
    pub(crate) submission: Option<u64>,
    /// Every pass and rule, and every late picture. Otherwise the most expensive.
    #[serde(default)]
    pub(crate) all: bool,
    /// The late pictures and all others about this tick.
    #[serde(default)]
    pub(crate) tick: Option<u64>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CostOperation {
    Start,
    Stop,
    #[default]
    Read,
    /// The worst pictures of the last minutes, and what held each of them up.
    Late,
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[derive(Clone, Debug)]
pub(crate) struct PendingCodeReload {
    pub(crate) id: u64,
    pub(crate) library: String,
    pub(crate) pass: Value,
}

pub(crate) struct EntityWatch {
    pub(crate) entity: crate::Entity,
    pub(crate) components: Vec<String>,
    pub(crate) field: Vec<String>,
}

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
type EngineShaders =
    Option<Result<thrum_render::live_shaders::Reloaded, thrum_render::live_shaders::ReloadError>>;

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
#[derive(Default)]
enum EngineReload {
    #[default]
    Idle,
    Queued {
        id: u64,
    },
    Running {
        id: u64,
        reply: std::sync::mpsc::Receiver<EngineShaders>,
    },
}

/// A missing worker is a terminal reply. A completed check that read the
/// same shaders is a different, successful reply.
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
pub(crate) enum EngineReply {
    Unchanged,
    Reloaded(thrum_render::live_shaders::Reloaded),
    Refused(thrum_render::live_shaders::ReloadError),
    Interrupted,
}

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
impl Connection {
    pub(crate) fn queue_engine_reload(&mut self, id: u64) -> bool {
        if !matches!(self.engine_reload, EngineReload::Idle) {
            return false;
        }
        self.engine_reload = EngineReload::Queued { id };
        true
    }

    /// The frame with the device takes the job exactly once.
    pub(crate) fn start_engine_reload(&mut self) -> Option<std::sync::mpsc::Sender<EngineShaders>> {
        let EngineReload::Queued { id } = self.engine_reload else {
            return None;
        };
        let (worker, reply) = std::sync::mpsc::channel();
        self.engine_reload = EngineReload::Running { id, reply };
        Some(worker)
    }

    pub(crate) const fn engine_worker_busy(&self) -> bool {
        matches!(self.engine_reload, EngineReload::Running { .. })
    }

    pub(crate) fn take_engine_reply(&mut self) -> Option<(u64, EngineReply)> {
        use std::sync::mpsc::TryRecvError;
        let EngineReload::Running { id, ref reply } = self.engine_reload else {
            return None;
        };
        let outcome = match reply.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => EngineReply::Interrupted,
            Ok(None) => EngineReply::Unchanged,
            Ok(Some(Ok(reloaded))) => EngineReply::Reloaded(reloaded),
            Ok(Some(Err(refused))) => EngineReply::Refused(refused),
        };
        self.engine_reload = EngineReload::Idle;
        Some((id, outcome))
    }
}

/// A picture that a tool asked for.
#[derive(Clone, Copy)]
pub(crate) struct PictureAsk {
    pub(crate) id: u64,
    /// See [`Request::Picture`].
    pub(crate) step: u32,
    pub(crate) show: Layers,
    pub(crate) fresh: bool,
    pub(crate) starts: bool,
    pub(crate) size: Option<[u32; 2]>,
}

/// The framed link, and what the game still owes its tools.
pub(crate) struct Connection {
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    diagnostics: Option<crate::fault::Diagnostics>,
    pub(crate) edits: super::edits::Edits,
    link: Link,
    /// Pictures that wait for the one before them.
    pub(crate) pictures: VecDeque<PictureAsk>,
    pub(crate) picture: Option<u64>,
    /// Ticks to step once the outstanding picture's capture is armed.
    pub(crate) picture_steps: u32,
    /// The pictures of the last minutes, and why some came late.
    pub(crate) late: super::late::Late,
    /// What the last tick asked of the solid things, and the marks of the game's own.
    pub(crate) seen: std::sync::Arc<super::seen::Seen>,
    /// Who watches the minds, which draws them for as long.
    pub(crate) minds: BTreeSet<u64>,
    /// What the outstanding picture shows over the game.
    pub(crate) picture_shows: Layers,
    /// What every picture shows over it.
    pub(crate) always_shows: Layers,
    /// Solo sessions without a display sample the screen on each game tick.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) offscreen_extent: Option<[u32; 2]>,
    /// Screen time of the last tick that was stepped with no display, or by the tool in a pause,
    /// and that no picture has shown yet.
    #[cfg(thrum_play)]
    pub(crate) pending_screen_dt: f32,
    /// Ticks an off-screen 3D game has run since its last picture.
    #[cfg(thrum_play)]
    pub(crate) unseen_ticks: u32,
    /// Pictures still to draw before one that builds up over frames is whole again.
    #[cfg(thrum_play)]
    pub(crate) settling: u32,
    /// Whether the outstanding picture is to owe nothing to what was drawn before it.
    #[cfg(thrum_play)]
    pub(crate) fresh: bool,
    /// Whether the outstanding picture's ticks are drawn one by one.
    #[cfg(thrum_play)]
    pub(crate) walking: bool,
    /// The size of the last picture, in points of the output.
    #[cfg(thrum_play)]
    pub(crate) viewport: Option<[f32; 2]>,
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) pixel: Option<PixelAsk>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) pointing: super::pointing::Pointing,
    /// The tick of the last picture that was sent.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) pictured: Option<u64>,
    /// Frame costs of pictured submissions, while an agent asks for them.
    pub(crate) costs: super::costs::Recorder,
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    pub(crate) pending_content: Option<u64>,
    /// The request to stand at another tick, and the tick.
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    pub(crate) pending_go: Option<(u64, u64)>,
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    pub(crate) pending_shader: Option<(u64, BTreeMap<String, String>)>,
    /// The request that waits for the engine's shaders, and where a helper thread reports them.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    engine_reload: EngineReload,
    pub(crate) adapter: Option<Value>,
    /// What each part of a 3D game's look became on this device.
    pub(crate) look: Option<Value>,
    /// What a 3D picture has given up to hold the display's rate, and why.
    pub(crate) rate: Option<Value>,
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    pub(crate) cooked: Option<std::sync::Arc<std::sync::Mutex<thrum_asset_gpu::CookedStats>>>,
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) pending_code_reload: Option<PendingCodeReload>,
    pub(crate) watches: BTreeMap<u64, EntityWatch>,
    pub(crate) profiles: BTreeSet<u64>,
    pub(crate) actions: Vec<super::LinkedAction>,
    pub(crate) pending_actions: Vec<super::LinkedAction>,
    /// The screen request that is on its way through the pictures.
    pub(crate) hands: Option<Box<Hands>>,
    /// The pad a tool holds. It stays connected until a real one is.
    pub(crate) pad: Option<crate::__derive::PadReading>,
}

impl Connection {
    /// Take the size that the pictures have from now on, unless a window or a page has it.
    #[cfg_attr(
        not(all(thrum_play, target_os = "macos")),
        expect(clippy::unused_self, reason = "only a Mac plays without a window")
    )]
    pub(crate) fn take_size(&mut self, size: [u32; 2]) -> bool {
        #[cfg(all(thrum_play, target_os = "macos"))]
        if let Some(extent) = &mut self.offscreen_extent {
            *extent = size;
            return true;
        }
        let _ = size;
        false
    }

    /// Whether the screen's time comes from ticks alone, because no display gives it any.
    #[cfg(thrum_play)]
    #[cfg_attr(
        not(target_os = "macos"),
        expect(clippy::unused_self, reason = "a page always has a display")
    )]
    pub(crate) fn has_no_display(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.offscreen_extent.is_some();
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// What the next picture shows over the game.
    #[cfg(thrum_play)]
    pub(crate) fn shows(&self) -> Layers {
        let asked = self.picture.map_or_default(|_| self.picture_shows);
        Layers {
            minds: self.always_shows.minds || asked.minds || !self.minds.is_empty(),
            physics: self.always_shows.physics || asked.physics,
            solid: self.always_shows.solid || asked.solid,
        }
    }

    pub(crate) fn open(address: Address) -> std::io::Result<Self> {
        Ok(Self::new(Link::open(address.0)?))
    }

    #[cfg(all(thrum_play, target_arch = "wasm32"))]
    pub(crate) fn browser() -> Self {
        Self::new(Link::in_page())
    }

    pub(crate) fn new(link: Link) -> Self {
        Self {
            #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
            diagnostics: None,
            edits: super::edits::Edits::default(),
            link,
            pictures: VecDeque::new(),
            picture: None,
            picture_steps: 0,
            late: super::late::Late::default(),
            seen: std::sync::Arc::default(),
            minds: BTreeSet::new(),
            picture_shows: Layers::default(),
            always_shows: Layers::default(),
            #[cfg(all(thrum_play, target_os = "macos"))]
            offscreen_extent: None,
            #[cfg(thrum_play)]
            pending_screen_dt: 0.0,
            #[cfg(thrum_play)]
            viewport: None,
            #[cfg(thrum_play)]
            unseen_ticks: 0,
            #[cfg(thrum_play)]
            settling: 0,
            #[cfg(thrum_play)]
            fresh: false,
            #[cfg(thrum_play)]
            walking: false,
            #[cfg(all(thrum_play, target_os = "macos"))]
            pixel: None,
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            pointing: super::pointing::Pointing::default(),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            pictured: None,
            costs: super::costs::Recorder::default(),
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            pending_content: None,
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            pending_go: None,
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            pending_shader: None,
            #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
            engine_reload: EngineReload::default(),
            adapter: None,
            look: None,
            rate: None,
            #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
            cooked: None,
            #[cfg(all(thrum_play, target_os = "macos"))]
            pending_code_reload: None,
            watches: BTreeMap::new(),
            profiles: BTreeSet::new(),
            actions: Vec::new(),
            pending_actions: Vec::new(),
            hands: None,
            pad: None,
        }
    }

    pub(crate) fn closed(&self) -> bool {
        self.link.closed()
    }

    /// Only the paused offscreen loop waits here. Returns whether there is something to receive.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) fn wait_for_input(&self, interval: std::time::Duration) -> std::io::Result<bool> {
        self.link.wait_for_input(interval)
    }

    pub(crate) fn receive(&mut self) -> Vec<Envelope> {
        self.link.receive()
    }

    pub(crate) fn send(&mut self, message: &Value) {
        self.link.send(message);
    }

    #[cfg(all(thrum_play, target_arch = "wasm32"))]
    pub(crate) fn browser_receive(&mut self, input: &str) {
        self.link.push_input(input);
    }

    #[cfg(all(thrum_play, target_arch = "wasm32"))]
    pub(crate) fn browser_send(&mut self) -> String {
        self.send_said();
        self.link.take_output()
    }

    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    pub(crate) fn observe(&mut self, diagnostics: &crate::fault::Diagnostics) {
        if let Some(previous) = self.diagnostics.replace(diagnostics.clone()) {
            diagnostics.before(previous.waiting());
        }
    }

    /// Pass on what the game said, from a page or a phone, whose output no tool reads.
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    fn send_said(&mut self) {
        let Some(diagnostics) = &self.diagnostics else {
            return;
        };
        let said = diagnostics.waiting();
        if !said.is_empty() {
            self.link.send(&json!({"event": "said", "rows": said}));
        }
    }

    /// Write what is queued. A window has its own rate to keep, and leaves to its next frame what the
    /// socket has no room for. With no display there is nothing better to do than to finish.
    pub(crate) fn flush(&mut self) {
        #[cfg(target_os = "ios")]
        self.send_said();
        #[cfg(all(thrum_play, target_os = "macos"))]
        if self.has_no_display() {
            return self.link.flush_all(std::time::Duration::from_secs(2));
        }
        self.link.flush();
    }

    /// Whether the outstanding picture needs more than one frame more, so that the next one only
    /// builds it up.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) fn still_builds_up(&self) -> bool {
        let left = if self.walking {
            self.picture_steps
        } else {
            self.settling
        };
        self.picture.is_some() && left > 1
    }

    /// Whether a request can be answered only after another frame.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) const fn waits_for_a_frame(&self) -> bool {
        self.picture.is_some()
            || self.hands.is_some()
            || self.pixel.is_some()
            || self.pending_content.is_some()
            || self.pending_go.is_some()
            || self.pending_shader.is_some()
            || matches!(self.engine_reload, EngineReload::Queued { .. })
            || self.pending_code_reload.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::Request;
    use serde_json::Value;
    use thrum_link::Link;

    #[cfg(all(thrum_play, target_os = "macos"))]
    impl super::Connection {
        pub(crate) fn take_test_reply(&mut self) -> String {
            self.link.take_output()
        }
    }

    #[test]
    fn a_request_that_misses_a_part_is_told_which() {
        let mut link = Link::in_page();
        for (request, reason) in [
            (r#"{"id":3,"request":"entities"}"#, "missing field `group`"),
            (
                r#"{"id":4,"request":"entities","group":{},"limit":1}"#,
                "`by`",
            ),
            (
                r#"{"id":6,"request":"input","seat":0,"map":"M","field":"f","edit":{}}"#,
                "`kind`",
            ),
        ] {
            link.push_input(&format!("{request}\n"));
            assert!(link.receive::<Request>().is_empty(), "{request}");
            let reply: Value = serde_json::from_str(&link.take_output()).unwrap();
            assert_eq!(reply["error_code"], "invalid-request");
            assert!(reply["error"].as_str().unwrap().contains(reason), "{reply}");
        }
    }
}
