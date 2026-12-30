//! One machine's connection to a match and its service.
use super::screen::{Intent, SessionSnapshot, SessionState};

#[derive(Default)]
pub(in crate::game) struct MatchConnection {
    pub(super) pending_lookup: Option<std::sync::Arc<()>>,
    pub(super) closed: Option<super::closing::CloseReason>,
    pub(in crate::game) enabled: bool,
    pub(in crate::game) state: SessionState,
    pub(in crate::game) last_ticket: Option<String>,
    /// The game's match service and the rule-set identity it is asked with.
    pub(in crate::game) service: Option<(super::service::Line, String)>,
    /// The invite of the match this screen found through the service.
    pub(in crate::game) invite: Option<super::Invite>,
    /// The service request a failed Host or Join asks again.
    pub(in crate::game) last_ask: Option<Intent>,
    /// Whether the service started this screen's match at its Host.
    pub(in crate::game) hosted: bool,
    /// The token of the stay last kept in this machine's storage.
    pub(in crate::game) kept_token: Option<[u8; 16]>,
    /// The request to the match service in flight for this screen.
    #[cfg(thrum_play)]
    pub(in crate::game) courier: Option<super::courier::Courier>,
    pub(in crate::game) ticket_copy_result: Option<bool>,
    #[cfg(thrum_play)]
    pub(in crate::game) home: Option<(u64, Vec<u8>)>,
}

impl MatchConnection {
    /// Publish only the fields a frame may observe, reusing its string storage.
    pub(in crate::game) fn publish(&self, view: &mut SessionSnapshot) {
        if view.state != self.state {
            view.state.clone_from(&self.state);
        }
        view.enabled = self.enabled;
        view.service = self.service.is_some();
        view.retry_blocked = self.closed.as_ref().is_some_and(|why| !why.retry_helps());
        if view.invite != self.invite {
            view.invite.clone_from(&self.invite);
        }
        if view.last_ask != self.last_ask {
            view.last_ask.clone_from(&self.last_ask);
        }
        view.last_ticket.clone_from(&self.last_ticket);
        view.ticket_copy_result = self.ticket_copy_result;
    }

    pub(in crate::game) fn cancel_lookup(&mut self) {
        self.pending_lookup = None;
    }

    pub(in crate::game) fn connected(&mut self, state: SessionState) {
        self.closed = None;
        self.state = state;
    }

    #[cfg(thrum_play)]
    pub(in crate::game) fn return_home(&mut self) {
        self.cancel_lookup();
        self.connected(SessionState::Alone);
        self.last_ticket = None;
        self.invite = None;
        self.hosted = false;
    }

    pub(in crate::game) fn close(&mut self, reason: super::closing::CloseReason) {
        self.state = SessionState::Closed {
            reason: reason.message().to_owned(),
        };
        self.closed = Some(reason);
        self.cancel_lookup();
    }
}

#[cfg(test)]
mod tests;
