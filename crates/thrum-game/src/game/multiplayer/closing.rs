//! What a player is told when a match ends for them or does not take them. Each line says what happened and what
//! they can do about it.

use thrum_network::session::{Close, EndReason, Refusal};
use thrum_transport::{CloseReason as LinkClose, RULE_BROKEN, WENT_AWAY};

/// The words the lobby shows for a match of another build of the game.
pub(crate) const BUILD_MISMATCH: &str =
    "This match runs a different version of the game. Update to the host's version to join.";

/// The words the lobby shows for a match that speaks another network protocol.
pub(crate) const PROTOCOL_MISMATCH: &str =
    "This match uses a different network protocol. Update the game to join.";

const TOO_LARGE: &str =
    "This game asked too much of the match service at once. Update the game, or tell its makers.";
const NOT_UNDERSTOOD: &str =
    "The match service did not understand this game. Update the game, or tell its makers.";

/// The lobby's line for a request with no readable answer.
pub(crate) const UNREADABLE: &str = "The match service could not be reached. Try again shortly.";
pub(crate) const UNTRUSTED: &str =
    "This device does not trust the match service's certificate. Tell the game's makers.";

/// One of the nine words the match service refuses with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Full,
    TooManyRequests,
    HostDidNotStart,
    OtherBuild,
    NoSuchMatch,
    TooLarge,
    TooSlow,
    NotUnderstood,
    Busy,
}

impl Word {
    pub(crate) const ALL: [Self; 9] = [
        Self::Full,
        Self::TooManyRequests,
        Self::HostDidNotStart,
        Self::OtherBuild,
        Self::NoSuchMatch,
        Self::TooLarge,
        Self::TooSlow,
        Self::NotUnderstood,
        Self::Busy,
    ];

    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::TooManyRequests => "too_many_requests",
            Self::HostDidNotStart => "host_did_not_start",
            Self::OtherBuild => "other_build",
            Self::NoSuchMatch => "no_such_match",
            Self::TooLarge => "too_large",
            Self::TooSlow => "too_slow",
            Self::NotUnderstood => "not_understood",
            Self::Busy => "busy",
        }
    }

    pub(crate) fn read(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.word() == word)
    }

    /// The HTTP status the service sends with this word.
    pub(crate) const fn status(self) -> u16 {
        match self {
            Self::Full | Self::HostDidNotStart | Self::Busy => 503,
            Self::TooManyRequests => 429,
            Self::OtherBuild => 409,
            Self::NoSuchMatch => 404,
            Self::TooLarge => 413,
            Self::TooSlow => 408,
            Self::NotUnderstood => 400,
        }
    }

    /// The standard lobby's line for this refusal.
    pub(crate) const fn line(self) -> &'static str {
        match self {
            Self::Full => "The match service has no room for another match. Try again later.",
            Self::TooManyRequests => {
                "Too many requests reached the match service. Try again shortly."
            }
            Self::HostDidNotStart => {
                "The match service could not start a match. Try again shortly."
            }
            Self::OtherBuild => BUILD_MISMATCH,
            Self::NoSuchMatch => "No match has that code. Check the code and try again.",
            Self::TooLarge => TOO_LARGE,
            Self::NotUnderstood => NOT_UNDERSTOOD,
            Self::TooSlow => {
                "The request was too slow to reach the match service. Try again shortly."
            }
            Self::Busy => "The match service is busy. Try again shortly.",
        }
    }
}

const FULL: &str = "The match is full. Try again when a seat is free.";
pub(in crate::game) const OVER: &str = "This match has ended. Host a new one, or join another.";
pub(in crate::game) const HOST_ENDED: &str = "The host ended the match.";
pub(in crate::game) const REPLACED: &str =
    "You joined this match again from somewhere else, so it closed here.";
#[cfg(any(thrum_play, test))]
pub(in crate::game) const NOT_A_TICKET: &str =
    "That is not a whole join ticket. Copy it again from the host's lobby.";
#[cfg(any(thrum_play, test))]
pub(in crate::game) const NO_NETWORK: &str =
    "This machine could not open a network connection. Check its network, then try again.";
#[cfg(any(target_os = "macos", test))]
pub(in crate::game) const NO_SOCKET: &str =
    "This machine could not open the match to the network. Check its network, then host again.";
/// A lost player's screen while it asks for its seat again.
pub(in crate::game) const RETURNING: &str = "The connection was lost. Returning to the match";
/// What it says instead once more than one of those questions went unanswered.
pub(in crate::game) const UNANSWERED: &str =
    "The host does not answer. It may have ended the match. Still trying to return to it";

pub(in crate::game) const fn refused(reason: Refusal) -> &'static str {
    match reason {
        Refusal::Full => FULL,
        Refusal::Ended => OVER,
        Refusal::RuleSet => BUILD_MISMATCH,
        Refusal::Protocol => PROTOCOL_MISMATCH,
    }
}

pub(in crate::game) const fn ended(reason: EndReason) -> &'static str {
    match reason {
        EndReason::Stopped => HOST_ENDED,
        EndReason::AuthorityStep => {
            "The host's game stopped with an error, which ended the match. Ask the host to start it again."
        }
    }
}

/// `seated` is whether the player had been given a seat.
pub(in crate::game) const fn closed(reason: &LinkClose, seated: bool) -> &'static str {
    const LOST: &str =
        "The connection to the match was lost. Check your network, then join it again.";
    const UNCLEAR: &str = "The host and this machine could not understand each other. Update both games, then join again.";
    match reason {
        LinkClose::Local(_) => "You left the match.",
        LinkClose::Full => FULL,
        LinkClose::Refused => {
            "The host did not let this machine in. The match may be full, or it may be over. Ask the host, then try again."
        }
        LinkClose::TimedOut if !seated => {
            "The host did not answer. Check that the match is still open and that you are on its network, then try again."
        }
        LinkClose::TimedOut | LinkClose::Transport => LOST,
        LinkClose::Protocol | LinkClose::Peer(RULE_BROKEN) => UNCLEAR,
        // A host that goes without a word closes with no reason at all.
        LinkClose::Peer(WENT_AWAY) => HOST_ENDED,
        LinkClose::Peer(code) => match Close::from_code(*code) {
            Some(Close::Protocol) => UNCLEAR,
            Some(Close::Silent) => LOST,
            Some(Close::Synchronization) => {
                "The match did not reach this machine in time. Check your network, then join again."
            }
            Some(Close::UnableToKeepUp) => {
                "This machine fell too far behind the match. Close other programs, then join again."
            }
            Some(Close::Absent) => {
                "The host stopped hearing from this machine. Check your network, then join again."
            }
            Some(Close::RepairLimit) => {
                "This machine's copy of the match kept differing from the host's. Join again, and tell the game's makers if it goes on."
            }
            Some(Close::Full) => FULL,
            Some(Close::Replaced) => REPLACED,
            Some(Close::Ended | Close::Complete | Close::Left) => HOST_ENDED,
            // A newer game may have reasons that this one does not know.
            None => {
                "The host closed the connection for a reason this game does not know. Update both games, then join again."
            }
        },
    }
}

/// Keep the protocol disposition until the lobby has chosen its action.
/// Localized text is an output and never determines whether to offer Retry.
#[derive(Clone, Debug)]
pub(in crate::game) enum CloseReason {
    Transport(LinkClose, bool),
    Refused(Refusal),
    Ended(EndReason),
    Service(Word),
    Untrusted,
    Unreadable,
    #[cfg(thrum_play)]
    InvalidTicket,
    #[cfg(thrum_play)]
    Startup(String),
}

impl CloseReason {
    pub(in crate::game) fn message(&self) -> &str {
        match self {
            Self::Transport(why, seated) => closed(why, *seated),
            Self::Refused(why) => refused(*why),
            Self::Ended(why) => ended(*why),
            Self::Service(word) => word.line(),
            Self::Untrusted => UNTRUSTED,
            Self::Unreadable => UNREADABLE,
            #[cfg(thrum_play)]
            Self::InvalidTicket => NOT_A_TICKET,
            #[cfg(thrum_play)]
            Self::Startup(message) => message,
        }
    }

    pub(in crate::game) fn retry_helps(&self) -> bool {
        match self {
            Self::Refused(reason) => matches!(reason, Refusal::Full),
            Self::Transport(LinkClose::Peer(code), _) => {
                *code != WENT_AWAY
                    && !matches!(
                        Close::from_code(*code),
                        Some(Close::Ended | Close::Complete | Close::Left | Close::Replaced)
                    )
            }
            Self::Transport(_, _) | Self::Unreadable => true,
            Self::Ended(_) | Self::Untrusted => false,
            Self::Service(word) => !matches!(
                word,
                Word::OtherBuild | Word::TooLarge | Word::NotUnderstood
            ),
            #[cfg(thrum_play)]
            Self::InvalidTicket => false,
            #[cfg(thrum_play)]
            Self::Startup(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_sentence_without_a_value_from_the_code() {
        let mut lines = vec![
            HOST_ENDED,
            NOT_A_TICKET,
            NO_NETWORK,
            NO_SOCKET,
            ended(EndReason::AuthorityStep),
        ];
        lines.extend(
            [
                Refusal::Full,
                Refusal::Ended,
                Refusal::RuleSet,
                Refusal::Protocol,
            ]
            .map(refused),
        );
        for seated in [false, true] {
            lines.extend(
                [
                    LinkClose::Local(0),
                    LinkClose::TimedOut,
                    LinkClose::Full,
                    LinkClose::Refused,
                    LinkClose::Protocol,
                    LinkClose::Transport,
                ]
                .map(|reason| closed(&reason, seated)),
            );
            lines.extend((0..=12).map(|code| closed(&LinkClose::Peer(code), seated)));
            // Only a host that ended the match, or went, is said to have ended it.
            for (code, says) in [
                (WENT_AWAY, HOST_ENDED),
                (Close::Ended as u32, HOST_ENDED),
                (RULE_BROKEN, closed(&LinkClose::Protocol, seated)),
            ] {
                assert_eq!(closed(&LinkClose::Peer(code), seated), says);
            }
            for code in [12, 0x1234, u32::MAX] {
                let unknown = closed(&LinkClose::Peer(code), seated);
                assert!(
                    unknown.contains("does not know")
                        && CloseReason::Transport(LinkClose::Peer(code), seated).retry_helps()
                );
                lines.push(unknown);
            }
        }
        lines.extend(Word::ALL.map(Word::line));
        for line in lines {
            assert!(
                line.ends_with('.') && !line.contains(['(', '_', '`', '{', ':']),
                "{line}"
            );
            assert!(
                line.starts_with(char::is_uppercase) && !line.contains(char::is_numeric),
                "{line}"
            );
        }
    }
}
