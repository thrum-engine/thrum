//! The game is the sole authority on a slider's steps and its displayed value.
//! Reply after admission, including a guest's eventual turn or a paused recording.

use super::{Connection, Error, Owner, Reply, Result, TestGame, Value};
use thrum_link::{EditReceipt, EditRequest};

impl TestGame {
    fn live_connection(&mut self) -> Result<&mut Connection> {
        self.session
            .link_mut()
            .as_deref_mut()
            .ok_or_else(|| Error::invalid("settings", "no attached tool"))
    }

    pub(super) fn live_controls(&mut self) -> Result<Value> {
        let mut document = self.dev_settings_value()?;
        let edits = &mut self.live_connection()?.edits;
        for row in document["controls"].as_array_mut().expect("typed controls") {
            if let Some(key) = row["key"].as_str() {
                let rev = edits.revisions.observe(key, &row["value"], false);
                row["rev"] = rev.into();
            }
        }
        Ok(document)
    }

    fn displayed(&self, key: &str) -> Result<Value> {
        let panel = self.dev_settings_value()?;
        panel["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["key"] == key)
            .map(|row| row["value"].clone())
            .ok_or_else(|| Error::invalid(key, "no such setting on the running game"))
    }

    pub(super) fn live_edit(&mut self, id: u64, edit: EditRequest) -> Result<Reply> {
        let key = edit.id;
        let before = self.displayed(&key)?;
        let book = &mut self.live_connection()?.edits;
        let current = book.revisions.observe(&key, &before, false);
        if edit
            .base_rev
            .is_some_and(|seen| seen != current || book.pending(&key))
        {
            return Err(Error::invalid(
                &key,
                "setting changed or has an edit in flight. Read settings again",
            ));
        }
        #[cfg(feature = "multiplayer")]
        let owner = self.panel_edit_for_dev(&key, &edit.requested, id)?;
        #[cfg(not(feature = "multiplayer"))]
        let owner = self.panel_edit(&key, &edit.requested)?;
        if matches!(owner, Owner::Shared(_)) {
            #[cfg(feature = "multiplayer")]
            if !matches!(self.session.network().dev_access, super::Access::Solo) {
                return Ok(Reply::Defer);
            }
            if self.carry_waits() {
                self.live_connection()?.edits.wait(id, key, None);
                return Ok(Reply::Defer);
            }
            self.commit_change()?;
        }
        self.receipt(&key, None).map(Reply::Now)
    }

    fn receipt(&mut self, key: &str, admitted: Option<Value>) -> Result<Value> {
        let accepted = match admitted {
            Some(value) => value,
            None => self.displayed(key)?,
        };
        let new_rev = self
            .live_connection()?
            .edits
            .revisions
            .observe(key, &accepted, true);
        let receipt = EditReceipt {
            accepted,
            new_rev,
            applied_tick: self.session.world().tick(),
        };
        serde_json::to_value(receipt).map_err(|why| Error::invalid(key, why.to_string()))
    }

    pub(super) fn finish_setting(&mut self, id: u64, outcome: Result) {
        let Some((key, admitted)) = self
            .session
            .link_mut()
            .as_mut()
            .and_then(|link| link.edits.take(id))
        else {
            return;
        };
        let answer = outcome.and_then(|()| self.receipt(&key, admitted));
        self.dev_answer(id, answer);
    }

    pub(in crate::game) fn finish_carried_settings(&mut self, failure: Option<&Error>) {
        let Some(link) = self.session.link() else {
            return;
        };
        for id in link.edits.carried().collect::<Vec<_>>() {
            let result = failure.map_or(Ok(()), |why| {
                Err(Error::invalid("setting", why.to_string()))
            });
            self.finish_setting(id, result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev::{Envelope, Request};
    use crate::prelude::*;
    use serde_json::json;

    #[derive(Settings)]
    struct Dial {
        #[slider(0.0..=1.0,default=0.0,step=0.1)]
        glow: f32,
    }

    fn set(game: &mut TestGame, value: f64, rev: u64) -> Result<Value> {
        let envelope: Envelope = serde_json::from_value(
            json!({"id":8,"request":"set_setting","key":"dial.glow","value":value,"base_rev":rev}),
        )
        .unwrap();
        let Request::SetSetting { edit } = envelope.request else {
            panic!("expected a setting")
        };
        let Reply::Now(result) = game.live_edit(envelope.id, edit)? else {
            panic!("local edit deferred")
        };
        Ok(result)
    }

    #[test]
    fn decimal_steps_are_accepted_once_on_the_game_panel() -> Result {
        let mut game = Game::new("Lights")
            .local_options::<Dial>()
            .scene(|_: &mut Scene| {})
            .test()?;
        *game.session.link_mut() = Some(Box::new(Connection::new(thrum_link::Link::default())));
        let answer = set(&mut game, 0.15, 0)?;
        let receipt: EditReceipt = serde_json::from_value(answer).unwrap();
        assert_eq!(receipt.accepted, json!(0.2));
        assert_eq!((receipt.new_rev, receipt.applied_tick), (1, 0));
        assert!(set(&mut game, 0.5, 0).is_err());
        let shown = game.live_controls()?;
        let row = &shown["controls"][0];
        assert_eq!(row["value"], receipt.accepted);
        assert_eq!(row["rev"], 1);
        assert_eq!(set(&mut game, 0.7, 1)?["new_rev"], 2);
        game.panel_edit("dial.glow", &json!(0.9))?;
        assert!(
            set(&mut game, 0.5, 2).is_err(),
            "an independent game edit wins"
        );
        assert_eq!(game.live_controls()?["controls"][0]["rev"], 3);
        Ok(())
    }
}
