//! What a build for making a game keeps while a rule runs: which one, the entity in hand, and where a
//! panic began. None of it is part of the world.

use std::{
    backtrace::{Backtrace, BacktraceStatus},
    cell::{Cell, RefCell},
    panic::{self, Location, PanicHookInfo},
    sync::{
        Once,
        atomic::{AtomicU64, Ordering},
    },
};

use thrum_link::pulse;

use super::{At, Kind, words};
use crate::{Entity, ids::location};

#[cfg(all(thrum_play, target_arch = "wasm32"))]
pub(super) mod page;
#[cfg(not(target_arch = "wasm32"))]
mod watch;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use watch::{beat, tell_hangs};

impl From<At> for pulse::Kind {
    fn from(at: At) -> Self {
        match at.kind {
            Kind::Rule => Self::Rule,
            Kind::Frame => Self::Frame,
            Kind::Game => Self::Game,
        }
    }
}

/// The most entities a failure names, which are those of the loops it was in.
const HANDS: usize = 3;

thread_local! {
    static AT: Cell<Option<At>> = const { Cell::new(None) };
    /// The number of this call of a rule or a frame function, or zero.
    static CALL: Cell<u64> = const { Cell::new(0) };
    static IN_HAND: Cell<[Option<Entity>; HANDS]> = const { Cell::new([None; HANDS]) };
    /// The entity that a query was asked for last and does not hold, and where it was asked.
    static MISSED: Cell<Option<(Entity, &'static Location<'static>)>> = const { Cell::new(None) };
    /// Whether an error was made in this call, so that a loop which ends early ends because of it.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
    static PANIC: RefCell<Option<Panic>> = const { RefCell::new(None) };
}

/// What a panic said, and where.
struct Panic {
    words: String,
    line: String,
}

/// The rule or frame function that this thread is in, and the number of this call of it.
pub(crate) fn here() -> (Option<At>, u64) {
    (AT.get(), CALL.get())
}

/// Names what runs until it is dropped.
pub(super) struct Scope(Option<At>, u64);

impl Scope {
    pub(super) fn enter(at: At) -> Self {
        static HOOK: Once = Once::new();
        static CALLS: AtomicU64 = AtomicU64::new(1);
        HOOK.call_once(listen);
        IN_HAND.set([None; HANDS]);
        MISSED.set(None);
        REFUSED.set(false);
        #[cfg(not(target_arch = "wasm32"))]
        watch::pulse().begin(at.name, at.tick, at.into());
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        Self(AT.replace(Some(at)), CALL.replace(call))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        watch::pulse().end();
        if let (Some(at), call) = here() {
            super::said::ended(at, call);
        }
        CALL.set(self.1);
        AT.set(self.0);
    }
}

/// Hear a panic in a rule, and leave every other one to whoever listened before.
fn listen() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // A page's guard has no other sign that a function of the game was running.
        if AT.get().is_none() {
            before(info);
            return;
        }
        let heard = Panic::of(info);
        // Whoever asked for a backtrace gets the message that carries one as well.
        if Backtrace::capture().status() == BacktraceStatus::Captured {
            before(info);
        }
        PANIC.replace(Some(heard));
    }));
}

impl Panic {
    fn of(info: &PanicHookInfo<'_>) -> Self {
        Self {
            words: words(info.payload()).to_owned(),
            line: info.location().map_or_else(String::new, |place| {
                if location::is_the_games(place.file()) {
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
    let heard = PANIC.take()?;
    if heard.words != words {
        return None;
    }
    Some(heard.line).filter(|line| !line.is_empty())
}

/// The entities of the loops that a failure was in, as the tools write them.
pub(super) fn hands() -> Vec<String> {
    let hands = IN_HAND.replace([None; HANDS]);
    hands
        .into_iter()
        .flatten()
        .map(|hand| hand.to_string())
        .collect()
}

/// The entity that this line of the game asked a query for, which does not hold it. What another line
/// asked has nothing to do with a failure here.
pub(super) fn missed(line: &str) -> Option<Entity> {
    let (entity, asked) = MISSED.take()?;
    let asked = format!("{}:{}:", asked.file(), asked.line());
    line.starts_with(&asked).then_some(entity)
}

/// An error was made. A loop that ends now ends because of it.
pub(crate) fn refused() {
    REFUSED.set(true);
}

/// A query does not hold this entity.
#[cold]
#[track_caller]
pub(crate) fn missing(entity: Entity) {
    MISSED.set(Some((entity, Location::caller())));
}

/// The entity that a loop over a query is at.
///
/// It is noted when the loop is left by a panic or by an error, so that a loop which runs to its end
/// pays for nothing. A page has no such moment, because a panic stops it where it is, and there every
/// step is noted.
#[derive(Default)]
pub(crate) struct Hand(Option<Entity>);

pub(crate) const fn hand() -> Hand {
    Hand(None)
}

impl Hand {
    #[inline]
    pub(crate) fn hold(&mut self, entity: Option<Entity>) {
        self.0 = entity;
        #[cfg(target_arch = "wasm32")]
        IN_HAND.set([entity, None, None]);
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
fn left(entity: Entity) {
    if !(REFUSED.get() || std::thread::panicking()) {
        return;
    }
    let mut hands = IN_HAND.get();
    if hands.contains(&Some(entity)) {
        return;
    }
    if let Some(free) = hands.iter_mut().find(|hand| hand.is_none()) {
        *free = Some(entity);
        IN_HAND.set(hands);
    }
}

/// The context of the invocation that owns a batch of query rows.
pub(crate) struct Lent {
    at: Option<At>,
    call: u64,
    ear: super::said::Lent,
    seen: Option<std::sync::Arc<crate::dev::seen::Seen>>,
}

/// A worker can retire from one game and run another. Its temporary
/// observations belong to the invocation, including on unwind.
struct Observations {
    hands: [Option<Entity>; HANDS],
    missed: Option<(Entity, &'static Location<'static>)>,
    refused: bool,
    panic: Option<Panic>,
}

impl Observations {
    fn take() -> Self {
        Self {
            hands: IN_HAND.take(),
            missed: MISSED.take(),
            refused: REFUSED.take(),
            panic: PANIC.take(),
        }
    }

    fn restore(self) {
        IN_HAND.set(self.hands);
        MISSED.set(self.missed);
        REFUSED.set(self.refused);
        PANIC.set(self.panic);
    }
}

/// The executor chooses one failure after joining the workers. Keep the
/// exact observations with that payload, even when two panic texts match.
struct WorkerFailure {
    original: Box<dyn std::any::Any + Send>,
    observed: Observations,
}

/// Deliver the selected failure on the rule's thread with its original
/// payload, so even a caller catching a typed panic receives the same value.
pub(crate) fn lend(run: impl FnOnce(&Lent)) {
    let lent = Lent::here();
    if let Err(payload) = panic::catch_unwind(panic::AssertUnwindSafe(|| run(&lent))) {
        match payload.downcast::<WorkerFailure>() {
            Ok(failure) => {
                failure.observed.restore();
                panic::resume_unwind(failure.original);
            }
            Err(original) => panic::resume_unwind(original),
        }
    }
}

impl Lent {
    fn here() -> Self {
        let (at, call) = here();
        Self {
            at,
            call,
            ear: super::said::Lent::here(),
            seen: crate::dev::seen::here(),
        }
    }

    fn install(&self) {
        AT.set(self.at);
        CALL.set(self.call);
        self.ear.take();
        crate::dev::seen::stay(self.seen.clone());
    }

    /// A serial share already has the rule's context. A worker borrows it
    /// only for this batch and returns to the context it had on entry.
    pub(crate) fn batch(&self, run: impl FnOnce()) {
        if CALL.get() == self.call {
            return run();
        }
        let before = Self::here();
        let saved = Observations::take();
        self.install();
        let result = panic::catch_unwind(panic::AssertUnwindSafe(run));
        let observed = Observations::take();
        before.install();
        saved.restore();
        if let Err(original) = result {
            panic::resume_unwind(Box::new(WorkerFailure { original, observed }));
        }
    }
}
