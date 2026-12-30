//! What a build for making a game keeps while a rule runs: which one, the entity in hand, and where a
//! panic began. None of it is part of the world.

use std::{
    backtrace::{Backtrace, BacktraceStatus},
    panic::{self, Location, PanicHookInfo},
    sync::Once,
};

pub(super) mod events;
use events::{Diagnostics, Panic, Scope, current};

use thrum_link::pulse;

use super::report::{At, Kind, words};
use crate::ids::location;
use thrum_core::StableId;

#[cfg(all(thrum_play, target_arch = "wasm32"))]
pub(super) mod page;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod watch;
impl From<At> for pulse::Kind {
    fn from(at: At) -> Self {
        match at.kind {
            Kind::Rule => Self::Rule,
            Kind::Frame => Self::Frame,
            Kind::Game => Self::Game,
        }
    }
}

/// Install one hook. Its only persistent state is the hook it replaced.
fn hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(listen);
}

pub(super) fn invocation(owner: &Diagnostics, at: At) -> Scope {
    hook();
    owner.invocation(at)
}

pub(crate) fn here() -> (Option<At>, u64) {
    current(|event| event.here)
}

#[cfg(not(target_arch = "wasm32"))]
/// Catch a fault in a bot or a search task without stealing another play's panic.
pub(crate) fn attempt<T>(
    quiet: bool,
    work: impl FnOnce() -> T,
) -> Result<T, (String, Option<String>)> {
    hook();
    let _scope = Diagnostics::here().catching(quiet);
    panic::catch_unwind(panic::AssertUnwindSafe(work)).map_err(|payload| {
        let text = words(payload.as_ref());
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("a panic with no message");
        (message.to_owned(), line_of(text))
    })
}

/// Hear a panic in a rule, and leave every other one to whoever listened before.
fn listen() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // A page's guard has no other sign that a function of the game was running.
        if !current(|event| event.here.0.is_some() || event.catching) {
            before(info);
            return;
        }
        let heard = Panic::of(info);
        // Whoever asked for a backtrace gets the message that carries one as well.
        if Backtrace::capture().status() == BacktraceStatus::Captured {
            before(info);
        }
        current(|event| event.observed.panic = Some(heard));
    }));
}

impl Panic {
    fn of(info: &PanicHookInfo<'_>) -> Self {
        Self {
            words: words(info.payload()).to_owned(),
            line: info.location().map_or_else(String::new, |place| {
                if here().0.is_none() || location::is_the_games(place.file()) {
                    place.to_string()
                } else {
                    format!("in {place}")
                }
            }),
        }
    }
}

/// Where the panic with these words began.
pub(super) fn line_of(words: &str) -> Option<String> {
    let heard = current(|event| event.observed.panic.take())?;
    if heard.words != words {
        return None;
    }
    Some(heard.line).filter(|line| !line.is_empty())
}

/// The entities of the loops that a failure was in, as the tools write them.
pub(super) fn hands() -> impl Iterator<Item = StableId> {
    current(|event| std::mem::take(&mut event.observed.hands))
        .into_iter()
        .flatten()
}

/// The entity that this line of the game asked a query for, which does not hold it. What another line
/// asked has nothing to do with a failure here.
pub(super) fn missed(line: &str) -> Option<StableId> {
    let (entity, asked) = current(|event| event.observed.missed.take())?;
    let asked = format!("{}:{}:", asked.file(), asked.line());
    line.starts_with(&asked).then_some(entity)
}

/// An error was made. A loop that ends now ends because of it.
pub(crate) fn refused() {
    current(|event| event.observed.refused = true);
}

/// A query does not hold this entity.
#[cold]
#[track_caller]
pub(super) fn missing(entity: StableId) {
    let place = Location::caller();
    current(|event| event.observed.missed = Some((entity, place)));
}

/// The entity that a loop over a query is at.
///
/// It is noted when the loop is left by a panic or by an error, so that a loop which runs to its end
/// pays for nothing. A page has no such moment, because a panic stops it where it is, and there every
/// step is noted.
#[derive(Default)]
pub(crate) struct Hand(Option<StableId>);

pub(crate) const fn hand() -> Hand {
    Hand(None)
}

impl Hand {
    #[inline]
    pub(super) fn hold_id(&mut self, entity: Option<StableId>) {
        self.0 = entity;
        #[cfg(target_arch = "wasm32")]
        current(|event| event.observed.hands = [entity, None, None]);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Hand {
    #[inline]
    fn drop(&mut self) {
        if let Some(entity) = self.0 {
            left(entity);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn left(entity: StableId) {
    current(|event| {
        let observed = &mut event.observed;
        if !(observed.refused || std::thread::panicking()) || observed.hands.contains(&Some(entity))
        {
            return;
        }
        if let Some(free) = observed.hands.iter_mut().find(|hand| hand.is_none()) {
            *free = Some(entity);
        }
    });
}
