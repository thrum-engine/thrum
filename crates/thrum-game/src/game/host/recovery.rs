//! Resume only the durable prefix and leave out the frame function that failed.
use crate::{
    Error, Game, Result, TestGame,
    game::recording::kept::{Resume, reopen},
    observation::stopped::Stopped,
};
use std::path::Path;

impl Game {
    /// Go on where the program before this one ended, if the tool says that one did.
    pub(in crate::game) fn go_on(
        self,
        recovery: Option<&Path>,
    ) -> Result<std::result::Result<TestGame, Self>> {
        let Some(Resume { run, why, held }) = reopen(recovery)? else {
            return Ok(Err(self));
        };
        let entry = self
            .description
            .rules_module
            .and_then(|module| module.entry);
        let entry = entry.ok_or_else(|| Error::invalid("session", "the game names no entry"))?;
        let again = crate::library::with_set(self.description.library_set, entry);
        let mut played = crate::fault::quietly(|| again.play_run(run))?;
        let handoff = played.take_code_handoff()?;
        let (mut game, _) = self.start_for_reload(handoff)?;
        game.screens.active_mut().primary_mut().tool_hold = held;
        // One that drew when the program ended would end this one too.
        let drew = why["fault"]["frame_function"].as_str();
        let names = game
            .definition
            .frames()
            .iter()
            .flatten()
            .map(|function| function.name);
        game.screens.active_mut().primary_mut().left_out =
            Some(names.filter(|name| drew == Some(name)).collect());
        game.screens.active_mut().primary_mut().stopped = Some(Box::new(Stopped::before(why)));
        Ok(Ok(game))
    }
}
