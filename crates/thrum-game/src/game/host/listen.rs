//! Hearing a game without a loudspeaker: in a test, in a playtest and for the tools.

use crate::TestGame;
use crate::{
    Error, Heard, Result,
    sound::output::{Given, Mixer, Output, Products},
};

impl TestGame {
    /// Hear the game from now on, without a loudspeaker and faster than it lasts. Every tick is then
    /// followed by a picture, whose frame functions play their sounds, and [`TestGame::heard`] says
    /// what a player would have heard. Asked again, it forgets what was heard so far.
    ///
    /// The recordings are the game's own, as `thrum check --cook` or any run last cooked them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const VOICE: SoundAsset = SoundAsset::new("sounds/voice");
    /// # fn game() -> Game { Game::new("Night").scene(|_: &mut Scene| {}) }
    /// fn the_voice_is_heard_through_the_music() -> thrum::Result {
    ///     let mut game = game().test()?;
    ///     game.listen()?;
    ///     game.step_for(seconds(10))?;
    ///     let heard = game.heard();
    ///     assert!(heard.of(VOICE).came_through() > 0.6, "{heard}");
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    /// The game has no sounds, or they are not cooked.
    pub fn listen(&mut self) -> Result {
        let assets = std::sync::Arc::clone(self.definition.assets());
        let silent = assets.sounds.is_empty() && assets.tracks.is_empty();
        if silent && self.definition.weather() {
            // Its rain is heard with no recording.
            return self.listen_to(Box::new(Given::named(Vec::new())), &[], &[]);
        }
        if silent {
            return Err(Error::invalid(
                "listen",
                "this game has no cooked sounds or music. Put recordings in assets/sounds and run `thrum check --cook` in the game's folder",
            ));
        }
        #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
        if let Some(store) = assets.store.clone() {
            let products = crate::sound::output::store::Loader::ahead(store);
            return self.listen_to(Box::new(products), &assets.sounds, &assets.tracks);
        }
        Err(Error::invalid(
            "listen",
            "the game's sounds are not cooked. Run `thrum check --cook` in the game's folder",
        ))
    }

    /// [`TestGame::listen`] with these cooked products by catalog name, for the engine's tests.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.__listen_to(Vec::new()).unwrap();
    /// game.step_for(seconds(0.5)).unwrap();
    /// assert!(game.heard().to_string().contains("of silence"));
    /// ```
    #[doc(hidden)]
    pub fn __listen_to(&mut self, products: Vec<(String, Vec<u8>)>) -> Result {
        let given = Given::named(products);
        let sounds = given.0.iter().filter(|own| !own.music);
        let sounds: Vec<String> = sounds.map(|own| own.name.clone()).collect();
        self.listen_to(Box::new(given), &sounds, &[])
    }

    fn listen_to(
        &mut self,
        products: Box<dyn Products>,
        sounds: &[String],
        tracks: &[(String, Vec<String>)],
    ) -> Result {
        let mixer = Mixer::unheard(sounds.len().max(tracks.len()))
            .map_err(|why| Error::invalid("listen", why))?;
        let deep = self.is_3d();
        let mut output = Output::new(Box::new(mixer), products, sounds, tracks, deep);
        output.begins(self.screens.active().primary().seconds_f64);
        output.keep_all();
        self.screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .hear_through(output);
        self.screens.active_mut().listen(true);
        Ok(())
    }

    /// What a player would have heard since [`TestGame::listen`]. All of it is kept, some 25 MB for
    /// each minute.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn loud_enough(game: &thrum::TestGame) -> bool { game.heard().loudness() > -30.0 }
    /// ```
    ///
    /// # Panics
    /// The game was not listened to.
    #[must_use]
    pub fn heard(&self) -> Heard {
        self.hear_last(f64::INFINITY)
            .expect("call `listen` before the ticks that are to be heard")
    }

    /// Show the picture after a tick of a game that is listened to.
    pub(in crate::game) fn hear_tick(&mut self) -> Result {
        if self.screens.active().listening() {
            let tick = crate::Num::ratio(1, u64::from(self.definition.program().rate()));
            // Only a tool steps a game that a tool holds.
            #[cfg(all(feature = "dev", thrum_play))]
            {
                self.screens
                    .active_mut()
                    .primary_mut()
                    .speaker
                    .get_mut()
                    .stepped = self.screens.active().tool_hold().is_some();
            }
            self.draw_for(tick.float(), super::screen::NoticeOwner::Step)?;
            self.submit_screen_picture();
        }
        Ok(())
    }

    /// What a player would have heard in the last seconds, if it is kept.
    pub(in crate::game) fn hear_last(&self, seconds: f64) -> Option<Heard> {
        let mut speaker = self.screens.active().primary().speaker.borrow_mut();
        let (frames, mut report) = speaker.listen(seconds)?;
        drop(speaker);
        if let Some(sounded) = self
            .screens
            .active()
            .primary()
            .sounded
            .as_ref()
            .filter(|_| report.alone.is_none())
        {
            report.unsounded = sounded.unsounded();
        }
        #[cfg(feature = "dev")]
        let names = self.dev_names_now();
        #[cfg(not(feature = "dev"))]
        let names = std::collections::HashMap::<crate::Entity, String>::new();
        for play in report.sounds.iter_mut().flat_map(|own| &mut own.plays) {
            let entity = play.on.take().and_then(|on| on.parse().ok());
            play.on = entity.and_then(|entity| names.get(&crate::Entity(entity)).cloned());
        }
        Some(Heard { frames, report })
    }

    /// The answer to `thrum mcp`'s `listen`: the file that holds the sound and the report.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(in crate::game) fn dev_listen(
        &mut self,
        seconds: Option<f64>,
        ticks: u32,
        only: bool,
    ) -> Result<serde_json::Value> {
        let stepped = f64::from(ticks) / f64::from(self.definition.program().rate());
        let stepped = if ticks == 0 { 10.0 } else { stepped };
        let seconds = seconds.unwrap_or(stepped);
        if seconds.is_nan() || seconds <= 0.0 {
            return Err(Error::invalid("listen", "`seconds` has to be more than 0"));
        }
        if !only {
            self.hear_only(None)?;
        }
        // The last tick's sounds are played by the picture after it.
        self.finish_unseen_tick()?;
        let heard = self.hear_last(seconds).ok_or_else(|| {
            Error::invalid(
                "listen",
                "this game makes no sound: it has no cooked recordings, or no mix was kept",
            )
        })?;
        self.hear_only(None)?;
        if heard.frames.is_empty() {
            return Err(Error::invalid(
                "listen",
                "nothing has been played yet. `ticks` steps a paused game and tells of what it played",
            ));
        }
        let mut speaker = self.screens.active().primary().speaker.borrow_mut();
        let layers = speaker.layer_snapshot();
        let budget = speaker.output.as_mut().map(Output::loop_budget);
        drop(speaker);
        Ok(serde_json::json!({
            "wav": thrum_link::picture::base64(&heard.wav()),
            "layers": layers, "loop_budget": budget,
        }))
    }

    /// Hear one sound by itself from now on, or all of them again.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(in crate::game) fn hear_only(&mut self, sound: Option<&str>) -> Result {
        let output = self
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .output
            .as_mut();
        let heard = output.map_or(Ok(()), |output| output.only(sound));
        heard.map_err(|why| Error::invalid("listen", why))
    }

    /// The answer to `thrum mcp`'s `listen_to`, which its `listen` with `only` sends before the ticks.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(in crate::game) fn dev_listen_to(&mut self, sound: &str) -> Result<serde_json::Value> {
        // What the last tick played is not of the ticks that come.
        self.finish_unseen_tick()?;
        self.hear_only(Some(sound))?;
        Ok(serde_json::json!({}))
    }
}
