//! What the game's own code is at, and what to say when it fails there.
//!
//! A rule and a frame function run inside [`run`], which knows their name and their tick. Whatever goes
//! wrong in one becomes an [`Error`] that names both, the line of the game that failed and the entity in
//! hand, so that every place that shows an error says the same.
//!
//! Only a game built with `dev` keeps the line and the entity.

#[cfg(feature = "dev")]
use crate::{Entity, dev::seen};
use std::any::Any;
use std::panic;
pub(crate) mod report;
pub(crate) use report::At;
#[cfg(feature = "dev")]
pub(crate) use report::Kind;
use report::{Fault, Written, words};

use crate::{Error, error::Diagnostic, ids::location::Made};
#[cfg(feature = "dev")]
pub(crate) use dev::{Hand, hand, here, refused};

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(crate) use dev::{beat, tell_hangs};

#[cfg(feature = "dev")]
mod dev;
#[cfg(feature = "dev")]
pub(crate) mod said;
#[cfg(all(test, feature = "dev"))]
mod tests;

/// Run a rule or a frame function. A panic in it becomes the error that says where.
pub(crate) fn run<O>(at: At, function: impl FnOnce() -> O) -> Result<O, Error> {
    #[cfg(feature = "dev")]
    let _scope = dev::Scope::enter(at, said::ended);
    caught(function).map_err(|error| error.failed(at))
}

/// Run rules again that ran before, so that nobody hears twice what they say.
pub(crate) fn quietly<O>(run: impl FnOnce() -> O) -> O {
    #[cfg(feature = "dev")]
    return said::quietly(run);
    #[cfg(not(feature = "dev"))]
    run()
}

/// Call the game's own code, and turn a panic in it into an error.
pub(crate) fn caught<O>(function: impl FnOnce() -> O) -> Result<O, Error> {
    #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
    let ran = dev::page::guard(function);
    #[cfg(not(all(feature = "dev", thrum_play, target_arch = "wasm32")))]
    let ran = panic::catch_unwind(panic::AssertUnwindSafe(function));
    ran.map_err(|payload| panicked(payload.as_ref()))
}

fn panicked(payload: &(dyn Any + Send)) -> Error {
    let words = words(payload);
    #[cfg(feature = "dev")]
    let line = dev::line_of(words);
    #[cfg(not(feature = "dev"))]
    let line = None;
    #[cfg_attr(
        not(feature = "dev"),
        expect(unused_mut, reason = "only dev knows what it looked for")
    )]
    let mut cause = format!("panicked: {words}");
    #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
    if words == HUNG {
        return Error::refused(thrum_link::pulse::HANGS, "", words, thrum_link::pulse::LOOP);
    } else if words == STACK {
        return Error::refused("T0307", "", words, thrum_link::pulse::DEEP);
    }
    #[cfg(feature = "dev")]
    if words.contains(NOTHING)
        && let Some(entity) = line.as_deref().and_then(dev::missed).map(|id| Entity(id.0))
    {
        cause.push_str(
            &format_args!(" (the query it asked last does not hold entity {entity})").to_string(),
        );
    }
    let mut error = Error::refused("T0307", "", cause, remedy(words));
    if let Error::Refused(diagnostic) = &mut error {
        *diagnostic.made = Made::default();
        diagnostic.line = line.map(|line| Box::new(Written(line)));
    }
    error
}

/// What ended a rule that no panic did, which only a page finds out by itself.
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
const HUNG: &str = "it did not come back for 5 s, so it was stopped";
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
const STACK: &str = "it overflowed its stack";

/// What the standard library says of an `unwrap` or an `expect` of nothing.
const NOTHING: &str = "on a `None` value";

/// The way on from a panic, by what the standard library says of it.
fn remedy(words: &str) -> &'static str {
    let has = |part: &str| words.contains(part);
    if has("index out of bounds") || has("out of range for slice") {
        "Take it with `.get(..)`, which gives an Option, or correct what the index is made from."
    } else if has(NOTHING) {
        "What this line expects is not there. Say what then happens, with `let Some(..) = .. else` or `if let`."
    } else if has("on an `Err` value") {
        "Pass the error on with `?`, from a function that returns `Result`, or say what then happens."
    } else if has("attempt to divide by zero") || has("remainder with a divisor of zero") {
        "Ask whether the divisor is zero first, or use `checked_div` or `checked_rem`."
    } else if has("with overflow") {
        "The result does not fit its type. `saturating_`, `wrapping_` and `checked_` operations say what then happens."
    } else if has("already borrowed") || has("already mutably borrowed") {
        "Let go of the first borrow before the second begins."
    } else if has("assertion ") {
        "A check of the game's own failed. Correct what it checks, or the check."
    } else {
        "Correct that line. The tick was not kept, so it can run again."
    }
}

impl Error {
    /// The same error, of the rule or the frame function that it ended.
    pub(crate) fn failed(self, at: At) -> Self {
        let mut diagnostic = match self {
            Self::Refused(known) if known.fault.is_some() => return Self::Refused(known),
            Self::Refused(diagnostic) => diagnostic,
            Self::Invalid {
                object,
                cause,
                made,
            } => Diagnostic {
                code: "T0401",
                object,
                cause,
                remedy: "Correct the value and retry.".into(),
                made,
                line: None,
                fault: None,
            },
        };
        #[cfg(feature = "dev")]
        let hands = dev::hands().map(|id| Entity(id.0).to_string()).collect();
        #[cfg(not(feature = "dev"))]
        let hands = Vec::new();
        // A rule that is named already says nothing by naming itself again.
        if let Some(rest) = diagnostic
            .object
            .strip_prefix(crate::names::presented(at.name).as_ref())
            && let Some(rest) = rest.strip_prefix(", ").or(rest.is_empty().then_some(""))
        {
            diagnostic.object = rest.to_owned();
        }
        let line = diagnostic.line.take().map(|line| line.0);
        #[cfg(feature = "dev")]
        let line = line.or_else(|| diagnostic.made.written());
        diagnostic.fault = Some(Box::new(Fault { at, line, hands }));
        Self::Refused(diagnostic)
    }

    /// The rule or the frame function that this ended, if it did.
    #[cfg(feature = "dev")]
    pub(crate) fn fault(&self) -> Option<&Fault> {
        match self {
            Self::Refused(diagnostic) => diagnostic.fault.as_deref(),
            Self::Invalid { .. } => None,
        }
    }
}

#[cfg(feature = "dev")]
impl Hand {
    #[inline]
    pub(crate) fn hold(&mut self, entity: Option<Entity>) {
        self.hold_id(entity.map(Entity::stable));
    }
}

#[cfg(feature = "dev")]
#[cold]
#[track_caller]
pub(crate) fn missing(entity: Entity) {
    dev::missing(entity.stable());
}

#[cfg(feature = "dev")]
/// The context of the invocation that owns a batch of query rows.
pub(crate) struct Lent {
    at: Option<At>,
    call: u64,
    ear: said::Lent,
    seen: Option<std::sync::Arc<seen::Seen>>,
}

#[cfg(feature = "dev")]
/// The executor chooses one failure after joining the workers. Keep the
/// exact observations with that payload, even when two panic texts match.
struct WorkerFailure {
    original: Box<dyn Any + Send>,
    observed: dev::Observations,
}

#[cfg(feature = "dev")]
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

#[cfg(feature = "dev")]
impl Lent {
    fn here() -> Self {
        let (at, call) = here();
        Self {
            at,
            call,
            ear: said::Lent::here(),
            seen: seen::here(),
        }
    }

    fn install(&self) {
        dev::install(self.at, self.call);
        self.ear.take();
        seen::stay(self.seen.clone());
    }

    /// A serial share already has the rule's context. A worker borrows it
    /// only for this batch and returns to the context it had on entry.
    pub(crate) fn batch(&self, run: impl FnOnce()) {
        if here().1 == self.call {
            return run();
        }
        let before = Self::here();
        let saved = dev::Observations::take();
        self.install();
        let result = panic::catch_unwind(panic::AssertUnwindSafe(run));
        let observed = dev::Observations::take();
        before.install();
        saved.restore();
        if let Err(original) = result {
            panic::resume_unwind(Box::new(WorkerFailure { original, observed }));
        }
    }
}
