//! Match service requests and saved stays belong to one run.
use super::super::screen::{Intent, SessionState};
use super::{Answer, Ask, Asking, Unanswered, code_in};
use crate::game::multiplayer::connection::MatchConnection;

impl MatchConnection {
    /// The service request a screen's Host or Join needs. `None` leaves the intent
    /// to the platform: a game with no service, a ticket, or text that is no code.
    pub(in crate::game) fn request(&mut self, intent: &Intent) -> Option<Asking> {
        let (line, rule_set) = self.service.as_ref()?;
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
        let session = self;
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
    pub(in crate::game) fn accept(
        &mut self,
        asking: &Asking,
        reply: Result<(u16, &[u8]), Unanswered>,
    ) -> Option<(String, String, bool)> {
        let session = self;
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
        Some((code, ticket, hosted))
    }
}
