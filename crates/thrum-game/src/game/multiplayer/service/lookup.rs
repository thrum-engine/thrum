//! Match service requests and saved stays belong to one run.
use super::super::screen::{Intent, SessionState};
use super::{Answer, Ask, Asking, Found, PlayerToken, STAY_SLOT, Stay, Unanswered, code_in};

impl crate::TestGame {
    /// The service request a screen's Host or Join needs. `None` leaves the intent
    /// to the platform: a game with no service, a ticket, or text that is no code.
    pub(in crate::game) fn service_asking(&mut self, intent: &Intent) -> Option<Asking> {
        let (line, rule_set) = self.session.network().connection.service.as_ref()?;
        let ask = match intent {
            Intent::Host => Ask::Create,
            Intent::Join(text) => Ask::Resolve(code_in(text)?),
            Intent::Leave => return None,
        };
        let asking = Asking {
            attempt: std::sync::Arc::new(()),
            url: format!("{}{}", line.service, ask.path()),
            body: ask.body(rule_set),
            ask,
        };
        let session = &mut self.session.network_mut().connection;
        session.pending_lookup = Some(std::sync::Arc::clone(&asking.attempt));
        session.closed = None;
        session.last_ask = Some(intent.clone());
        session.last_ticket = None;
        session.invite = None;
        session.hosted = false;
        session.state = SessionState::Joining {
            progress: "Asking the match service…",
        };
        Some(asking)
    }

    /// Read the service's reply. A match found is returned to join; anything else
    /// leaves the lobby showing its line, with the press that asks again.
    pub(in crate::game) fn service_answered(
        &mut self,
        asking: &Asking,
        reply: Result<(u16, &[u8]), Unanswered>,
    ) -> Option<Found> {
        let session = &mut self.session.network_mut().connection;
        if !session
            .pending_lookup
            .as_ref()
            .is_some_and(|id| std::sync::Arc::ptr_eq(id, &asking.attempt))
        {
            return None;
        }
        session.pending_lookup = None;
        let answer = Answer::read(&asking.ask, reply);
        let (code, ticket, hosted) = match (answer, &asking.ask) {
            (Answer::Created { code, ticket }, Ask::Create) => (code, ticket, true),
            (Answer::Resolved { ticket }, Ask::Resolve(code)) => (code.clone(), ticket, false),
            (answer, _) => {
                session.close(answer.failure());
                return None;
            }
        };
        let (line, _) = self.session.network().connection.service.as_ref()?;
        let invite = line.invite(&code);
        let token = self
            .kept_stay()
            .filter(|stay| stay.code == code)
            .map(|stay| stay.token);
        let session = &mut self.session.network_mut().connection;
        session.invite = Some(invite);
        session.hosted = hosted;
        session.last_ask = None;
        Some(Found {
            ticket: format!("serve/{ticket}"),
            token,
        })
    }

    /// The stay this machine last kept in its storage.
    pub(in crate::game) fn kept_stay(&self) -> Option<Stay> {
        self.session
            .saves()
            .storage
            .slot_bytes(STAY_SLOT)
            .ok()?
            // Older builds used a public name. Only read it as a migration source.
            .or_else(|| {
                self.session
                    .saves()
                    .storage
                    .slot_bytes(crate::Slot::new("thrum-match-stay"))
                    .ok()
                    .flatten()
            })
            .and_then(|bytes| Stay::decode(&bytes.0))
    }

    /// Keep the token of a stay in a match found by code, once it is issued.
    pub(in crate::game) fn keep_stay(&mut self, token: Option<PlayerToken>) {
        let session = &self.session.network().connection;
        let (Some(token), Some(invite), Some(ticket)) =
            (token, &session.invite, &session.last_ticket)
        else {
            return;
        };
        if session.kept_token == Some(token.to_bytes()) {
            return;
        }
        let stay = Stay {
            code: invite.code().to_owned(),
            ticket: ticket.clone(),
            token,
        };
        self.session
            .saves_mut()
            .storage
            .keep_bytes(STAY_SLOT, stay.encode());
        self.session.network_mut().connection.kept_token = Some(token.to_bytes());
    }
}
