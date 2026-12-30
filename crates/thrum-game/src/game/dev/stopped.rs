//! A game whose own code failed. A session goes on: the game stays at the last tick that worked, says
//! what went wrong, and tries again when its maker does.

use crate::observation::stopped::Stopped;
pub(in crate::game) use crate::observation::stopped::refusal;
use serde_json::json;

use super::super::TestGame;
use crate::{Error, Result};
impl TestGame {
    /// Whether the game waits at a failure of its own code.
    pub(in crate::game) fn is_stopped(&self) -> bool {
        self.stopped().is_some()
    }

    /// The failure that the game waits at. One that was tried again and has not come back is over.
    pub(super) fn stopped(&self) -> Option<&Stopped> {
        let stopped = self.screens.active().primary().stopped.as_deref();
        stopped.filter(|stopped| stopped.waits())
    }

    /// Stay at the last tick that worked, because of this error.
    pub(in crate::game) fn stop_at(&mut self, error: &Error) {
        self.screens.active_mut().primary_mut().stopped = Some(Box::new(Stopped::by(error)));
        self.say_stopped();
    }

    /// Tell the maker and every tool, once.
    pub(in crate::game) fn say_stopped(&mut self) {
        let tick = self.session.world().tick();
        let Some(stopped) = self.screens.active_mut().primary_mut().stopped.as_mut() else {
            return;
        };
        if !stopped.announce() {
            return;
        }
        let message = stopped.told["error"].as_str().unwrap_or_default();
        crate::notice::say(&format!(
            "{message}\nThe game waits after tick {tick}. Save a correction, and it goes on from there."
        ));
        let event = json!({"event": "fault", "tick": tick, "result": stopped.told});
        if let Some(link) = self.tools.link_mut() {
            link.send(&event);
        }
    }

    /// Run again what failed, as a tool that steps the game or a changed file asks.
    pub(in crate::game) fn try_again(&mut self) {
        if let Some(stopped) = &mut self.screens.active_mut().primary_mut().stopped {
            stopped.resume();
            if let Some(left_out) = &mut self.screens.active_mut().primary_mut().left_out {
                left_out.clear();
            }
        }
    }

    /// Do what a tool asks of the game's time, which tries again what failed.
    pub(super) fn again<T>(&mut self, act: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.try_again();
        act(self).inspect_err(|error| {
            if error.fault().is_some() {
                self.screens.active_mut().primary_mut().stopped =
                    Some(Box::new(Stopped::by(error)));
            }
        })
    }

    /// A tick of the game's rules worked, so what failed before is over. A tool may have stepped it.
    pub(in crate::game) fn worked(&mut self) {
        self.screens.active_mut().primary_mut().stopped = None;
    }
}

#[cfg(test)]
mod tests {
    use crate::{Error, Game, Res, Resource, Result, Scene, Tick, seconds};

    #[test]
    fn a_failure_that_is_over_is_told_no_more_although_a_tool_stepped_past_it() -> Result {
        #[expect(
            clippy::needless_pass_by_value,
            reason = "a rule takes its parameters by value"
        )]
        fn sink(tick: Tick, left: Res<'_, Left>) -> Result {
            if tick.in_scene() > seconds(0.05) && left.0 > 0 {
                return Err(Error::invalid("hero", "sank"));
            }
            Ok(())
        }
        #[derive(Resource)]
        struct Left(u32);
        let mut game = Game::new("Marsh")
            .scene(|scene: &mut Scene| {
                scene.resource(Left(1));
                scene.rules(sink);
            })
            .test()?;
        game.dev_pause()?;
        assert!(game.again(|game| game.dev_step(9)).is_err());
        let told = game.dev_status_value();
        assert_eq!(told["stopped"]["fault"]["tick"], 5, "{told}");
        // It is tried again, and fails again.
        assert!(game.again(|game| game.dev_step(1)).is_err());
        assert!(game.is_stopped());
        game.set_resource(Left(0))?;
        game.again(|game| game.dev_step(1))?;
        assert!(game.dev_status_value().get("stopped").is_none());
        assert!(game.session.world().authority().state.paused());
        Ok(())
    }
}
