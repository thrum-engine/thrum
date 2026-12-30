use std::cell::RefCell;

/// The connection state available to the local game screen.
///
/// ```
/// use thrum::SessionState;
/// assert!(matches!(SessionState::default(), SessionState::Alone));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    /// There is no match.
    #[default]
    Alone,
    /// The local screen is hosting in its lobby.
    Hosting {
        /// Ticket to share after the carrier is ready.
        ticket: Option<String>,
        /// The invite of a match the game's match service started for this screen.
        invite: Option<super::service::Invite>,
        /// Number of occupied seats.
        players: usize,
    },
    /// Admission or restoration is in progress.
    Joining {
        /// Current admission step.
        progress: &'static str,
    },
    /// The local screen is playing in a match.
    Playing,
    /// The carrier or match has ended.
    Closed {
        /// Explanation suitable for a player.
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::game) enum Intent {
    Host,
    Join(String),
    Leave,
}

/// The lobby fields a primary view is allowed to see. Service lookups,
/// saved tickets, sockets and reconnect state remain in the session.
#[derive(Default)]
pub(crate) struct SessionSnapshot {
    pub(in crate::game) state: SessionState,
    pub(super) enabled: bool,
    pub(super) service: bool,
    pub(super) retry_blocked: bool,
    pub(super) invite: Option<super::service::Invite>,
    pub(super) last_ask: Option<Intent>,
    pub(super) last_ticket: Option<String>,
    pub(super) ticket_copy_result: Option<bool>,
}
impl SessionSnapshot {
    pub(crate) fn is_closed(&self) -> bool {
        matches!(self.state, SessionState::Closed { .. })
    }
}

/// A callback only stages requests. The session accepts them after success.
#[derive(Default)]
pub(crate) struct SessionRequests {
    pub(in crate::game) intent: RefCell<Option<Intent>>,
    pub(in crate::game) dropped_ticket: RefCell<Option<String>>,
    pub(in crate::game) ticket_copy: RefCell<Option<String>>,
}

pub(crate) struct PendingRequests {
    intent: Option<Intent>,
    dropped: Option<String>,
    copy: Option<String>,
}

impl SessionRequests {
    pub(crate) fn discard_requests(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn begin_requests(&mut self) -> PendingRequests {
        PendingRequests {
            intent: self.intent.get_mut().clone(),
            dropped: self.dropped_ticket.get_mut().clone(),
            copy: self.ticket_copy.get_mut().clone(),
        }
    }

    pub(crate) fn reject_requests(&mut self, old: PendingRequests) {
        *self.intent.get_mut() = old.intent;
        *self.dropped_ticket.get_mut() = old.dropped;
        *self.ticket_copy.get_mut() = old.copy;
    }
}

/// Host or join a match from a frame function.
///
/// ```
/// fn lobby(mut session: thrum::Session<'_>) {
///     if session.can_host() { session.host(); }
/// }
/// ```
pub struct Session<'a>(&'a SessionSnapshot, &'a SessionRequests);

impl<'a> Session<'a> {
    pub(crate) const fn frame(view: &'a SessionSnapshot, requests: &'a SessionRequests) -> Self {
        Self(view, requests)
    }

    pub(in crate::game) fn copy_ticket(&self, ticket: &str) {
        self.1.ticket_copy.borrow_mut().replace(ticket.to_owned());
    }

    pub(in crate::game) const fn ticket_copy_result(&self) -> Option<bool> {
        self.0.ticket_copy_result
    }

    /// The invite of the match this screen hosted or joined through the game's match service.
    ///
    /// ```
    /// fn code(session: thrum::Session<'_>) -> Option<String> {
    ///     session.invite().map(|invite| invite.code().to_owned())
    /// }
    /// ```
    pub fn invite(&self) -> Option<&super::service::Invite> {
        match self.state() {
            SessionState::Hosting {
                invite: Some(invite),
                ..
            } => Some(invite),
            SessionState::Hosting { .. } | SessionState::Playing => self.0.invite.as_ref(),
            _ => None,
        }
    }

    pub(in crate::game) fn has_service(&self) -> bool {
        self.0.service
    }

    /// Read the local screen's current connection state.
    ///
    /// ```
    /// fn inspect(session: thrum::Session<'_>) { let _ = session.state(); }
    /// ```
    pub fn state(&self) -> &SessionState {
        &self.0.state
    }

    /// Whether this screen can host: a Mac opens a local listen host, and any
    /// target asks the game's match service when the game names one.
    ///
    /// ```
    /// fn check(session: thrum::Session<'_>) -> bool { session.can_host() }
    /// ```
    pub fn can_host(&self) -> bool {
        (cfg!(target_os = "macos") || self.0.service)
            && self.0.enabled
            && *self.state() == SessionState::Alone
    }

    /// Ask the platform to open the match.
    ///
    /// ```
    /// fn start(mut session: thrum::Session<'_>) { session.host(); }
    /// ```
    pub fn host(&mut self) {
        if self.can_host() {
            self.1.intent.borrow_mut().get_or_insert(Intent::Host);
        }
    }

    /// Ask to join using the complete ticket shared by a host, or an invite code or
    /// invite link when the game names a match service.
    ///
    /// ```
    /// fn connect(mut session: thrum::Session<'_>, ticket: &str) { session.join(ticket); }
    /// ```
    pub fn join(&mut self, ticket: impl Into<String>) {
        if self.can_join() {
            self.1
                .intent
                .borrow_mut()
                .get_or_insert_with(|| Intent::Join(ticket.into()));
        }
    }

    pub(in crate::game) fn can_join(&self) -> bool {
        self.0.enabled
            && matches!(
                self.state(),
                SessionState::Alone | SessionState::Closed { .. }
            )
    }

    /// Leave the current match and return to solo play.
    ///
    /// ```
    /// fn back(mut session: thrum::Session<'_>) { session.leave(); }
    /// ```
    pub fn leave(&mut self) {
        if self.0.enabled {
            self.1.intent.borrow_mut().get_or_insert(Intent::Leave);
        }
    }

    /// Take a ticket handed to this screen by the platform.
    ///
    /// ```
    /// fn receive(mut session: thrum::Session<'_>) {
    ///     if let Some(ticket) = session.dropped_ticket() { session.join(ticket); }
    /// }
    /// ```
    pub fn dropped_ticket(&mut self) -> Option<String> {
        self.1.dropped_ticket.borrow_mut().take()
    }

    pub(in crate::game) fn retry(&mut self) {
        match self.0.last_ask.clone() {
            Some(Intent::Host) if self.0.enabled => {
                self.1.intent.borrow_mut().get_or_insert(Intent::Host);
            }
            Some(Intent::Join(text)) => self.join(text),
            _ => {
                if let Some(ticket) = &self.0.last_ticket {
                    self.join(ticket.clone());
                }
            }
        }
    }

    /// The label of the lobby's button that asks again.
    pub(in crate::game) fn retry_label(&self) -> Option<&'static str> {
        if self.0.retry_blocked {
            return None;
        }
        match self.0.last_ask {
            Some(Intent::Host) => Some("Host again"),
            Some(Intent::Join(_)) => Some("Join again"),
            _ => self.0.last_ticket.is_some().then_some("Try again"),
        }
    }
}
