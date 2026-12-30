//! Requests admitted in order, shared by local play, recordings and matches.
//! Applying a request belongs to the runtime, recorder or save owner.

/// What one admitted pause request says: its sender's own part of the pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseAsk {
    /// The switch `Pause`, `TestGame::pause` and the dev link work.
    Switch(bool),
    /// The sender's pausing modal holds, or has let go.
    Hold(bool),
}

/// One pause request with the player it is admitted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PauseRequest {
    pub(crate) player: crate::Player,
    pub(crate) ask: PauseAsk,
}

impl PauseRequest {
    /// How a trace names this request.
    #[cfg_attr(
        not(all(
            feature = "dev",
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only input traces name requests")
    )]
    pub(crate) fn describe(self) -> String {
        let ask = match self.ask {
            PauseAsk::Switch(true) => "switch on",
            PauseAsk::Switch(false) => "switch off",
            PauseAsk::Hold(true) => "modal holds",
            PauseAsk::Hold(false) => "modal lets go",
        };
        format!("{ask} by player {}", self.player.index())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum DevEdit {
    Component {
        entity: String,
        name: String,
        field: Vec<String>,
        value: serde_json::Value,
    },
    Resource {
        name: String,
        field: Vec<String>,
        value: serde_json::Value,
    },
    Spawn {
        prefab: String,
    },
    Despawn {
        entity: String,
    },
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
/// One part of a save restoration, with its offset in the complete slot.
#[serde(rename = "Piece")]
pub(crate) struct RestorePiece {
    pub(crate) name: String,
    pub(crate) slot: String,
    pub(crate) total: usize,
    pub(crate) offset: usize,
    pub(crate) bytes: Vec<u8>,
}
