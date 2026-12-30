//! What the launcher needs after the command line has been read.
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Mode {
    #[default]
    Mac,
    Web,
    Ios,
    Check,
    Shot,
    Offscreen,
    Serve,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct GameCommand {
    pub(crate) mode: Mode,
    pub(crate) mcp: bool,
    pub(crate) saves: Saves,
    pub(crate) web_debug_names: bool,
    pub(crate) trace_size: Option<[u32; 2]>,
    pub(crate) json: bool,
    pub(crate) game_args: Vec<String>,
    pub(crate) bind: Option<String>,
    pub(crate) join: Option<String>,
    pub(crate) scene: Option<String>,
    /// What the engine prints of what it logs, such as `wgpu=warn`.
    pub(crate) log: Option<String>,
    pub(crate) record: Option<PathBuf>,
    pub(crate) replay: Option<PathBuf>,
    pub(crate) page: Page,
    /// Bring the cooked assets and their generated names up to date before a check.
    pub(crate) cook: Cook,
    /// Where `thrum shot` writes its picture.
    pub(crate) shot: Option<PathBuf>,
    /// The folder of its own that a game keeps its files in, while another runs from the same place.
    pub(crate) apart: Option<&'static str>,
}

/// Whose saves, settings and controls an agent's game plays with.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Saves {
    #[default]
    Own,
    Player,
}

/// What a check does about assets that changed since they were cooked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cook {
    /// Refuse them.
    #[default]
    Refuse,
    /// Name them in `src/art.rs`. The running game cooks them into the store it holds.
    Names,
    /// Name and cook them.
    All,
}

/// Who opens a Web game's page.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    /// The launcher, or the player from the printed address. An agent's page starts paused.
    #[default]
    Launcher,
    /// The caller, in a browser it drives. The page runs on the game's clock.
    Caller,
}

impl GameCommand {
    /// Select a player or the offscreen development session.
    pub(crate) fn select_target(&mut self, mode: Mode) {
        self.mode = mode;
        if mode == Mode::Offscreen {
            self.game_args
                .extend(["--thrum-dev-session".into(), "offscreen".into()]);
        }
    }
}
