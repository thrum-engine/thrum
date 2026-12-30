//! Attach a named scenario while the game is being described.

use super::Playtest;
#[cfg(feature = "dev")]
use super::Scenario;
#[cfg(feature = "dev")]
use crate::Error;
use crate::game::Game;

impl Game {
    /// Register a scenario for `thrum playtest`, which plays it over many seeds and says what
    /// happened. It is known by its function's name. A shipped game contains none of it.
    ///
    /// ```
    /// use thrum::{Playtest, prelude::*};
    /// fn rooftops(test: &mut Playtest) { test.lasts(seconds(30)); }
    /// let _game = Game::new("Skylark").scene(|_: &mut Scene| {}).playtest(rooftops);
    /// ```
    pub fn playtest<F>(mut self, scenario: F) -> Self
    where
        F: Fn(&mut Playtest) + Send + Sync + 'static,
    {
        #[cfg(feature = "dev")]
        {
            let path = crate::names::registered::<F>();
            let name = path.rsplit("::").next().unwrap_or(path);
            let name = if name.starts_with('{') || name.contains(['(', '<']) {
                Err(Error::invalid(
                    "playtest",
                    "a scenario is known by its function's name, and this one has none. Pass a named function",
                ))
            } else if self
                .description
                .playtests
                .iter()
                .any(|known| known.name.as_ref().is_ok_and(|known| *known == name))
            {
                Err(Error::invalid(
                    format!("playtest {name}"),
                    "two scenarios have this name. Rename one",
                ))
            } else {
                Ok(name)
            };
            self.description.playtests.push(Scenario {
                name,
                describe: Box::new(scenario),
            });
        }
        #[cfg(not(feature = "dev"))]
        let _unused = (&mut self, scenario);
        self
    }
}
