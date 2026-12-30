//! What the game's own code says with [`log!`](crate::log), and where it goes.
//!
//! It is no part of the world. A tool that started the game reads it line by line from its standard
//! output, which keeps what was said before a crash. A page has none and hands it to the tool that
//! opened it. Without a tool it goes to standard error.

#[cfg(any(
    test,
    all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
use std::sync::Arc;
use std::{
    fmt,
    panic::Location,
    sync::{PoisonError, atomic::Ordering},
};
use thrum_link::said::Said;

use super::dev::events::{self, Diagnostics, Ear};
use crate::{Entity, ids::location};

/// How many times one place is heard in one call of a rule. The rest are counted.
const MOST: u32 = 24;

/// The most lines that wait for a tool.
#[cfg(any(target_arch = "wasm32", target_os = "ios"))]
const WAITS: usize = 4096;

/// Say something from the game's own code. The macro calls it, and only in a build with `dev`.
///
/// ```
/// thrum::__derive::said(None, format_args!("hello"));
/// ```
#[doc(hidden)]
#[track_caller]
pub fn said(of: Option<Entity>, text: fmt::Arguments<'_>) {
    let place = Location::caller();
    let (at, ear, owner, over) = events::current(|event| {
        let (at, _) = event.here;
        let over = if at.is_some() && !matches!(event.route.ear, Ear::Nobody) {
            let key = (place.file(), place.line(), place.column());
            let mut counts = event
                .counts
                .places
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let count = counts.entry(key).or_default();
            *count = count.saturating_add(1);
            event.counts.spoke.store(true, Ordering::Release);
            *count > MOST
        } else {
            false
        };
        (at, event.route.ear.clone(), Some(event.owner.clone()), over)
    });
    if over || matches!(ear, Ear::Nobody) {
        return;
    }
    let line = location::is_the_games(place.file()).then(|| place.to_string());
    hear(&ear, owner.as_ref(), || Said {
        at: line,
        tick: at.map(|at| at.tick),
        rule: at.map(|at| crate::names::presented(at.name).into_owned()),
        entity: of.map(|of| of.to_string()),
        text: text.to_string(),
        more: 0,
    });
}

/// Say something about an entity from the engine, once for each line of the game that asks for it.
#[track_caller]
pub(crate) fn once(of: Entity, text: fmt::Arguments<'_>) {
    let place = Location::caller();
    let repeated = events::current(|event| {
        matches!(event.route.ear, Ear::Everyone)
            && !event
                .owner
                .journal()
                .told
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((place.file(), place.line(), place.column()))
    });
    if repeated {
        return;
    }
    said(Some(of), text);
}

/// A call ended. Say how much of what it said was left out.
pub(super) fn ended(at: super::report::At) {
    let counted = events::current(|event| {
        if !event.counts.spoke.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut places = event
            .counts
            .places
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Some((
            std::mem::take(&mut *places),
            event.route.ear.clone(),
            event.owner.clone(),
        ))
    });
    let Some((counts, ear, owner)) = counted else {
        return;
    };
    for ((file, line, column), count) in counts {
        if count > MOST {
            hear(&ear, Some(&owner), || Said {
                at: Some(format!("{file}:{line}:{column}")),
                tick: Some(at.tick),
                rule: Some(crate::names::presented(at.name).into_owned()),
                more: count - MOST,
                ..Said::default()
            });
        }
    }
}

/// Run what only repeats something that was heard before.
pub(crate) fn quietly<O>(run: impl FnOnce() -> O) -> O {
    let _scope = Diagnostics::here().hearing(Ear::Nobody);
    run()
}

/// Run something, and keep what the game says in it from everybody else.
#[cfg(any(
    test,
    all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
pub(crate) fn kept<O>(run: impl FnOnce() -> O) -> (O, Vec<Said>) {
    let kept = Arc::default();
    let _scope = Diagnostics::here().hearing(Ear::Kept(Arc::clone(&kept)));
    let ran = run();
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    (ran, std::mem::take(&mut *kept))
}

impl Diagnostics {
    /// A terminal hears each place of a hosted game only once a second.
    #[cfg(thrum_play)]
    pub(crate) fn often(&self) {
        self.journal()
            .shown
            .get_or_init(|| (Instant::now(), std::sync::Mutex::default()));
    }

    /// Any logs before scene entry or still waiting at a reload come first.
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    pub(crate) fn before(&self, mut earlier: Vec<Said>) {
        if earlier.is_empty() {
            return;
        }
        let mut waiting = self
            .journal()
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        earlier.append(&mut waiting);
        if earlier.len() > WAITS {
            let more = earlier[WAITS..].iter().fold(0u32, |n, said| {
                n.saturating_add(1).saturating_add(said.more)
            });
            earlier.truncate(WAITS);
            earlier[WAITS - 1].more = earlier[WAITS - 1].more.saturating_add(more);
        }
        *waiting = earlier;
    }

    /// What waits for this page or phone's linked tool.
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    pub(crate) fn waiting(&self) -> Vec<Said> {
        std::mem::take(
            &mut *self
                .journal()
                .waiting
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

#[cfg(all(thrum_play, not(target_arch = "wasm32")))]
use std::time::Instant;
#[cfg(all(thrum_play, target_arch = "wasm32"))]
use web_time::Instant;

fn hear(ear: &Ear, owner: Option<&Diagnostics>, said: impl FnOnce() -> Said) {
    match ear {
        Ear::Nobody => {}
        #[cfg(any(
            test,
            all(
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            )
        ))]
        Ear::Kept(kept) => {
            let value = said();
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(value);
        }
        Ear::Everyone => tell(owner, &said()),
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
fn tell(owner: Option<&Diagnostics>, said: &Said) {
    if let Ok(line) = serde_json::to_string(said)
        && !crate::notice::mark(thrum_link::said::MARK, &line)
    {
        show(owner, said);
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "ios"))]
fn tell(owner: Option<&Diagnostics>, said: &Said) {
    show(owner, said);
    let Some(owner) = owner else { return };
    let mut waiting = owner
        .journal()
        .waiting
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if waiting.len() < WAITS {
        waiting.push(said.clone());
    } else if let Some(last) = waiting.last_mut() {
        last.more = last.more.saturating_add(1);
    }
}

fn show(owner: Option<&Diagnostics>, said: &Said) {
    #[cfg(not(thrum_play))]
    let _ = owner;
    #[cfg(thrum_play)]
    if let Some((since, quiet)) = owner.and_then(|owner| owner.journal().shown.get()) {
        let mut quiet = quiet.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = quiet.hear(said, since.elapsed());
        drop(quiet);
        if let Some(line) = heard {
            crate::notice::say(&line);
        }
        return;
    }
    crate::notice::say(&said.to_string());
}
