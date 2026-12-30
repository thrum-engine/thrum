//! Decide whether to admit the recording here and when to give control to its recipient.
use crate::{Error, Recording, Result};
#[cfg(any(
    test,
    all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
impl crate::TestGame {
    /// Whether it plays what somebody sent.
    pub(in crate::game) fn watches(&self) -> bool {
        self.session.record().audience == crate::game::recording::Audience::Receiver
    }

    /// Whether a play that was sent has come to its end, and waits for whoever watches it.
    pub(in crate::game) fn watched_to_the_end(&self) -> bool {
        self.watches() && self.session.replay_finished()
    }

    /// Hand the game to whoever watched, from where the play ended.
    #[cfg_attr(
        not(feature = "dev"),
        expect(
            clippy::unnecessary_wraps,
            reason = "only a tool's game remembers what it plays"
        )
    )]
    pub(in crate::game) fn play_on(&mut self) -> Result {
        self.session.record_mut().audience = crate::game::recording::Audience::Maker;
        self.session.resume_after_replay();
        self.screens.active_mut().primary_mut().tool_hold = None;
        if self.session.world().state().paused() {
            self.unpause();
        }
        #[cfg(feature = "dev")]
        if self.tools.link().is_some() {
            self.retain_inputs()?;
        }
        Ok(())
    }
}

#[cfg_attr(
    not(any(
        test,
        all(thrum_play, any(target_os = "macos", target_arch = "wasm32"))
    )),
    expect(dead_code, reason = "only a game on a screen opens one")
)]
impl crate::Game {
    /// What whoever opens a play that was sent should know before it is shown, or nothing when it
    /// will go here as it went there.
    ///
    /// # Errors
    /// It is a play of another game.
    pub(in crate::game) fn doubt(&self, run: &Recording) -> Result<Option<String>> {
        let Some(sender) = run.sent_by() else {
            return Ok(None);
        };
        let package = self
            .description
            .rules_module
            .map(crate::RulesModule::package);
        if let Some(package) = package.filter(|package| *package != sender) {
            let why = format!("this is a play of `{sender}`, and this game is `{package}`");
            return Err(Error::invalid("sent play", why));
        }
        let same = self.__rules_digest() == Some(run.__rules());
        Ok((!same).then(|| {
            "This play was made with other rules than this copy of the game has. The same input can go another way here.".to_owned()
        }))
    }
}
