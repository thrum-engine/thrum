//! The conditions for joining a match, checked before there is a transport.
use crate::{Error, Result, Seconds, seconds};
use std::ops::RangeInclusive;
/// Which players may ask to pause a match.
///
/// ```
/// use thrum::Pausing;
/// assert_eq!(Pausing::default(), Pausing::Nobody);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pausing {
    /// Play keeps running, including behind a player's own menu.
    ///
    /// ```
    /// let _ = thrum::Pausing::Nobody;
    /// ```
    #[default]
    Nobody,
    /// Only the host's player may pause.
    ///
    /// ```
    /// let _ = thrum::Pausing::Host;
    /// ```
    Host,
    /// Any player may pause.
    ///
    /// ```
    /// let _ = thrum::Pausing::Anyone;
    /// ```
    Anyone,
}

/// Match options declared beside the game's scenes and rules.
///
/// ```
/// use thrum::prelude::*;
/// let game = Game::new("Arena").multiplayer(Multiplayer::players(1..=4))
///     .scene(|_: &mut Scene| {});
/// let _solo = game.test().unwrap();
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct Multiplayer {
    players: RangeInclusive<usize>,
    pub(in crate::game) pausing: Pausing,
    grace: Seconds,
    service: Option<String>,
    page: Option<String>,
}

impl Multiplayer {
    pub(in crate::game) fn fewest(&self) -> usize {
        *self.players.start()
    }

    pub(in crate::game) fn grace_ticks(&self, rate: u32) -> u64 {
        self.grace.ticks(rate)
    }

    pub(in crate::game) fn seat_limit(&self) -> usize {
        *self.players.end()
    }

    /// Declare the range of players for a match, between one and sixteen.
    ///
    /// ```
    /// let _two_players = thrum::Multiplayer::players(2..=2);
    /// ```
    pub fn players(players: RangeInclusive<usize>) -> Self {
        Self {
            players,
            pausing: Pausing::Nobody,
            grace: seconds(30),
            service: None,
            page: None,
        }
    }

    /// Name the match service where this game's matches are found. Its lobby then
    /// hosts by asking the service and joins by invite code. The address is no part
    /// of the rule-set identity and no rule can see it.
    ///
    /// ```
    /// let _ = thrum::Multiplayer::players(2..=4).service("https://matches.example.org");
    /// ```
    pub fn service(mut self, address: impl Into<String>) -> Self {
        self.service = Some(address.into());
        self
    }

    /// Name the whole public address of this game's web build, path included. The
    /// invite link is this address with the invite code as its fragment.
    ///
    /// ```
    /// let _ = thrum::Multiplayer::players(2..=4)
    ///     .service("https://matches.example.org")
    ///     .page("https://play.example.org/games/swarm/");
    /// ```
    pub fn page(mut self, address: impl Into<String>) -> Self {
        self.page = Some(address.into());
        self
    }

    pub(in crate::game) fn service_line(&self) -> Option<Line> {
        self.service.as_ref().map(|service| Line {
            service: service.trim_end_matches('/').to_owned(),
            page: self.page.clone(),
        })
    }

    /// Choose which players can ask to pause the match. The default is nobody.
    ///
    /// ```
    /// use thrum::{Multiplayer, Pausing};
    /// let _ = Multiplayer::players(1..=4).pause(Pausing::Host);
    /// ```
    pub const fn pause(mut self, permission: Pausing) -> Self {
        self.pausing = permission;
        self
    }

    /// Choose how long a lost connection reserves its player's seat.
    ///
    /// ```
    /// use thrum::{Multiplayer, seconds};
    /// let _ = Multiplayer::players(1..=4).grace(seconds(10));
    /// ```
    pub const fn grace(mut self, duration: Seconds) -> Self {
        self.grace = duration;
        self
    }

    pub(in crate::game) fn validate(&self, title: &str, rate: u32) -> Result {
        if self.players.is_empty()
            || *self.players.start() == 0
            || *self.players.end() > thrum_network::session::SLOTS
        {
            return Err(Error::invalid(
                title,
                format!(
                    "match player range must be within 1..={}",
                    thrum_network::session::SLOTS
                ),
            ));
        }
        self.settings(rate)?;
        self.validate_addresses(title)
    }

    /// The settings a match of this game runs on, at its tick rate.
    pub(in crate::game) fn settings(&self, rate: u32) -> Result<thrum_network::session::Settings> {
        let rate = rate.max(1);
        let settings = thrum_network::session::Settings {
            // SESSION releases an away seat on a commit, with one tick the
            // shortest possible reservation.
            grace: u16::try_from(self.grace_ticks(rate).max(1)).map_err(|_| {
                Error::invalid(
                    "match grace period",
                    format!(
                        "Multiplayer::grace is longer than a match can keep a seat, {} seconds at {rate} ticks a second",
                        u32::from(u16::MAX) / rate
                    ),
                )
            })?,
            ..usual(rate)
        };
        if settings.valid() {
            Ok(settings)
        } else {
            Err(Error::invalid(
                "match tick rate",
                "a match runs at 10 to 1,000 ticks a second",
            ))
        }
    }

    pub(in crate::game) fn validate_addresses(&self, title: &str) -> Result {
        let address = |what: &str, address: &Option<String>, page: bool| {
            address.as_deref().map_or(Ok(()), |address| {
                check_address(what, address, page).map_err(|why| Error::invalid(title, why))
            })
        };
        address("match service", &self.service, false)?;
        address("game page", &self.page, true)?;
        Ok(())
    }
}

/// SESSION's usual bounds at `rate` ticks a second.
fn usual(rate: u32) -> thrum_network::session::Settings {
    let rate = rate.max(1);
    thrum_network::session::Settings::at((1_000_000 + rate / 2) / rate)
}

/// The longest a guest's screen runs ahead of the host, in ticks of a game at `rate`.
pub(crate) fn prediction_ticks(rate: u32) -> u64 {
    usual(rate).prediction_ticks() as u64
}
/// The game's line naming a match service and its web page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) service: String,
    pub(crate) page: Option<String>,
}

/// Check an address given to `Multiplayer::service` or `Multiplayer::page`.
pub(crate) fn check_address(
    what: &str,
    address: &str,
    page: bool,
) -> std::result::Result<(), String> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))
        .ok_or_else(|| {
            format!(
                "{what} address {address:?} must be absolute, starting with https:// or http://"
            )
        })?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(format!("{what} address {address:?} must name a host"));
    }
    if address.chars().any(char::is_whitespace) {
        return Err(format!(
            "{what} address {address:?} must not contain spaces"
        ));
    }
    if page && address.contains('#') {
        return Err(format!(
            "{what} address {address:?} must not carry a fragment; the invite code is added as one"
        ));
    }
    Ok(())
}
