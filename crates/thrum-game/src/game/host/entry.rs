//! Open a tool session or recover a scene from an accepted world.
use crate::{
    Game, Result, TestGame,
    game::restart::{Entry, Restart},
};
impl Restart {
    pub(in crate::game) fn record_struct(game: &TestGame) -> Option<Self> {
        Self::at_current(game.session.world().state())
    }
    pub(in crate::game) fn record(game: &TestGame) -> Option<String> {
        let state = game.session.world().state();
        let data = Self::at_start(state, state.entry_counts?)?;
        serde_json::to_string(&data).ok()
    }
}

impl Game {
    pub(in crate::game) fn start_for_tool(
        self,
        scene: Option<&str>,
        restart: Option<Restart>,
    ) -> Result<TestGame> {
        let first = (self.first)();
        let value = if restart.is_none() {
            if let Some(scene) = scene {
                self.authored_value(scene)?
            } else {
                first
            }
        } else {
            first
        };
        self.start_with_entry(
            value,
            0,
            crate::game::DEFAULT_HISTORY,
            &restart.map_or(Entry::Fresh, Entry::Resume),
        )
    }
}
