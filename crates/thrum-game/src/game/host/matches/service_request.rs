//! Use the stay kept by this session only after its lookup succeeds.
use crate::game::multiplayer::{
    screen::Intent,
    service::{Asking, Found, STAY_SLOT, Stay, Unanswered},
};
use thrum_network::session::PlayerToken;
impl crate::TestGame {
    pub(in crate::game) fn service_asking(&mut self, intent: &Intent) -> Option<Asking> {
        self.session.network_mut().connection.request(intent)
    }

    pub(in crate::game) fn service_answered(
        &mut self,
        asking: &Asking,
        reply: Result<(u16, &[u8]), Unanswered>,
    ) -> Option<Found> {
        let (code, ticket, hosted) = self
            .session
            .network_mut()
            .connection
            .accept(asking, reply)?;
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
