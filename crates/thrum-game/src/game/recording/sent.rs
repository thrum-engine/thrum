//! A play that one person sends another: a recording that says which game it is of and which moment
//! it was sent for, packed into one small file. Everything that reads a recording reads it.
use super::{Recording, envelope::Sent};
use crate::game::reload::ReloadHandoff;
use crate::{Error, Result};

impl Recording {
    /// This recording up to `tick`, as the bytes of a play to send. `moment` is JSON for whoever
    /// opens it.
    ///
    /// ```
    /// fn send(run: thrum::Recording) -> thrum::Result<Vec<u8>> { run.__send(60, "bricks", "{}") }
    /// ```
    ///
    /// # Errors
    /// The recording does not hold the tick, or `moment` is no JSON.
    #[doc(hidden)]
    pub fn __send(mut self, tick: u64, game: &str, moment: &str) -> Result<Vec<u8>> {
        let said = |why: serde_json::Error| Error::invalid("sent play", why.to_string());
        self.truncate(tick);
        if self.digests().last().is_none_or(|(last, _)| last != tick) {
            let why = format!("the recording does not hold tick {tick}");
            return Err(Error::invalid("sent play", why));
        }
        self.0.sent = Some(Sent {
            game: game.to_owned(),
            moment: serde_json::from_str(moment).map_err(said)?,
        });
        serde_json::to_vec(&self.0).map_err(said)
    }

    /// What a play that was sent says of itself: its game's package and, as JSON, its moment.
    ///
    /// ```
    /// fn sent(run: &thrum::Recording) -> bool { run.__sent().is_some() }
    /// ```
    #[doc(hidden)]
    pub fn __sent(&self) -> Option<(&str, String)> {
        let sent = self.0.sent.as_ref()?;
        Some((&sent.game, sent.moment.to_string()))
    }

    /// A sent play as an ordinary recording's bytes, and the world it starts from as
    /// `__take_reload_handoff` writes one, whose screen had been up for `seconds`.
    ///
    /// ```
    /// type Received = (Vec<u8>, String);
    /// fn receive(run: thrum::Recording) -> thrum::Result<Received> { run.__receive(0.0) }
    /// ```
    ///
    /// # Errors
    /// It starts with a scene and holds no world.
    #[doc(hidden)]
    pub fn __receive(mut self, seconds: f64) -> Result<(Vec<u8>, String)> {
        let said = |why: serde_json::Error| Error::invalid("sent play", why.to_string());
        self.0.sent = None;
        let image = self.0.image.clone().ok_or_else(|| {
            Error::invalid("sent play", "it starts with a scene, and holds no world")
        })?;
        let start = ReloadHandoff::at(image, self.0.restart.clone(), seconds);
        let start = serde_json::to_string(&start).map_err(said)?;
        Ok((serde_json::to_vec(&self.0).map_err(said)?, start))
    }

    /// The first tick whose input was made with the tools, which an exported game does not take.
    ///
    /// ```
    /// fn anywhere(run: &thrum::Recording) -> bool { run.__made_with_tools().is_none() }
    /// ```
    #[doc(hidden)]
    pub fn __made_with_tools(&self) -> Option<u64> {
        let mut ticks = self.0.ticks.iter();
        let first = ticks.find(|entry| entry.input.time_step || entry.input.edit.is_some());
        first.map(|entry| entry.tick)
    }
}

impl Recording {
    pub(in crate::game) fn sent_by(&self) -> Option<&str> {
        self.0.sent.as_ref().map(|sent| sent.game.as_str())
    }
}
#[cfg(test)]
mod tests;
