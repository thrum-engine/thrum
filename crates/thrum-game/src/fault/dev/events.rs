//! Scoped diagnostics for free game operations (log, sketch, panic hook).
//!
//! A session recycles subscribers after the dispatch guard has restored its
//! caller. The only state visible through tracing is the current diagnostic
//! record. No world, program, rules, inputs or control flow live here.

#[cfg(not(target_arch = "wasm32"))]
use super::watch::{Hang, Running, Watch};
use crate::{fault::report::At, observation::marks::Marks};
#[cfg(any(not(target_arch = "wasm32"), thrum_play))]
use std::sync::OnceLock;
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::Location,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
};
use thrum_core::StableId;
#[cfg(any(
    test,
    target_arch = "wasm32",
    target_os = "ios",
    all(thrum_ui, target_os = "macos")
))]
use thrum_link::said::Said;
use tracing_core::{
    Dispatch, Event, Metadata, Subscriber,
    dispatcher::{self, DefaultGuard},
    span,
    subscriber::Interest,
};

pub(in crate::fault) type Place = (&'static str, u32, u32);

#[derive(Clone, Default)]
pub(in crate::fault) enum Ear {
    #[default]
    Everyone,
    Nobody,
    #[cfg(any(
        test,
        all(
            thrum_ui,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    Kept(Arc<Mutex<Vec<Said>>>),
}

/// A single invocation shares its limit across all of its worker batches.
#[derive(Default)]
pub(in crate::fault) struct Counts {
    pub(in crate::fault) spoke: AtomicBool,
    pub(in crate::fault) places: Mutex<BTreeMap<Place, u32>>,
}

#[cfg(all(thrum_play, not(target_arch = "wasm32")))]
use std::time::Instant;
#[cfg(all(thrum_play, target_arch = "wasm32"))]
use web_time::Instant;

/// Per-session delivery, independent of the worker running a rule.
#[derive(Default)]
pub(in crate::fault) struct Journal {
    pub(in crate::fault) told: Mutex<BTreeSet<Place>>,
    #[cfg(thrum_play)]
    pub(in crate::fault) shown: OnceLock<(Instant, Mutex<thrum_link::said::Quiet>)>,
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    pub(in crate::fault) waiting: Mutex<Vec<Said>>,
}

#[derive(Clone, Default)]
pub(in crate::fault) struct Route {
    pub(in crate::fault) ear: Ear,
    pub(in crate::fault) seen: Option<Arc<Marks>>,
    #[cfg(not(target_arch = "wasm32"))]
    monitor: Option<Watch>,
    #[cfg(not(target_arch = "wasm32"))]
    busy: Option<(Watch, At)>,
}

pub(super) struct Panic {
    pub(super) words: String,
    pub(super) line: String,
}

#[derive(Default)]
pub(in crate::fault) struct Observations {
    pub(super) hands: [Option<StableId>; 3],
    pub(super) missed: Option<(StableId, &'static Location<'static>)>,
    pub(super) refused: bool,
    pub(super) panic: Option<Panic>,
}

impl Observations {
    pub(in crate::fault) fn take() -> Self {
        current(|event| std::mem::take(&mut event.observed))
    }

    pub(in crate::fault) fn restore(self) {
        current(|event| event.observed = self);
    }
}

/// Loop timing belongs to the guarded call even on a page where traps skip Drop.
#[cfg(all(thrum_play, target_arch = "wasm32"))]
#[derive(Default, Clone, Copy)]
pub(super) struct PageWatch {
    pub(super) taking: f64,
    pub(super) read: f64,
    pub(super) rounds: u32,
    pub(super) told: bool,
    pub(super) stopped: bool,
}

pub(in crate::fault) struct Record {
    thread: ThreadId,
    pub(in crate::fault) owner: Diagnostics,
    pub(in crate::fault) here: (Option<At>, u64),
    pub(in crate::fault) route: Route,
    pub(in crate::fault) counts: Arc<Counts>,
    pub(super) observed: Observations,
    pub(super) catching: bool,
    #[cfg(all(thrum_play, target_arch = "wasm32"))]
    pub(super) watch: PageWatch,
}

pub(crate) fn here() -> (Option<At>, u64) {
    current(|event| event.here)
}

/// Make a copy of the facts needed for an event before any formatting,
/// code of the game, OS operation or second diagnostic can run.
pub(in crate::fault) fn current<T: Default>(read: impl FnOnce(&mut Record) -> T) -> T {
    let dispatch = dispatcher::get_default(Clone::clone);
    let Some(sink) = dispatch.downcast_ref::<Sink>() else {
        return T::default();
    };
    let mut slot = sink.record.lock().unwrap_or_else(PoisonError::into_inner);
    match slot.as_mut() {
        Some(record) if record.thread == thread::current().id() => read(record),
        _ => T::default(),
    }
}

#[derive(Default)]
struct Pool {
    spares: Mutex<Vec<Dispatch>>,
    calls: AtomicU64,
    journal: Journal,
    #[cfg(not(target_arch = "wasm32"))]
    file: OnceLock<(ThreadId, Watch)>,
}

#[derive(Clone, Default)]
pub(crate) struct Diagnostics(Arc<Pool>);

impl Diagnostics {
    pub(crate) fn here() -> Self {
        current(|event| Some(event.owner.clone())).unwrap_or_default()
    }

    pub(in crate::fault) fn journal(&self) -> &Journal {
        &self.0.journal
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn beat(&self, file: &std::path::Path) {
        if let Some(watch) = Watch::in_file(file) {
            let _first = self.0.file.set((thread::current().id(), watch));
        }
    }

    /// Keep the host pulse alive while constructing a replacement. A failed
    /// build leaves the running game's file and diagnostic limits untouched.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) fn loading(&self) -> Scope {
        let mut route = current(|event| event.route.clone());
        if let Some((who, watch)) = self.0.file.get()
            && *who == thread::current().id()
        {
            route.monitor = Some(watch.clone());
        }
        self.enter(route, (None, 0), None, false)
    }

    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) fn follow(&self, previous: &Self) {
        if let Some(file) = previous.0.file.get() {
            let _first = self.0.file.set(file.clone());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reporting(&self, hang: impl Fn(Hang<'_>) + Send + Sync + 'static) -> Scope {
        let mut route = current(|event| event.route.clone());
        route.monitor = Some(Watch::reported(hang));
        self.enter(route, (None, 0), None, false)
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn silent(&self) -> Scope {
        self.hearing(Ear::Nobody)
    }

    pub(crate) fn scope(&self) -> Scope {
        self.enter(current(|event| event.route.clone()), (None, 0), None, false)
    }

    pub(in crate::fault) fn listen(&self, marks: Arc<Marks>) -> Scope {
        let mut route = current(|event| event.route.clone());
        route.seen = Some(marks);
        let owner = current(|event| Some(event.owner.clone())).unwrap_or_else(|| self.clone());
        owner.enter(route, (None, 0), None, false)
    }

    pub(in crate::fault) fn hearing(&self, ear: Ear) -> Scope {
        let mut route = current(|event| event.route.clone());
        route.ear = ear;
        self.enter(route, (None, 0), None, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn catching(&self, quiet: bool) -> Scope {
        let mut route = current(|event| event.route.clone());
        if quiet {
            route.ear = Ear::Nobody;
        }
        self.enter(route, (None, 0), None, true)
    }

    pub(super) fn invocation(&self, at: At) -> Scope {
        let call = self.0.calls.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        self.enter(
            current(|event| event.route.clone()),
            (Some(at), call),
            None,
            false,
        )
    }

    fn enter(
        &self,
        route: Route,
        here: (Option<At>, u64),
        counted: Option<Arc<Counts>>,
        catching: bool,
    ) -> Scope {
        let spare = self
            .0
            .spares
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let dispatch = spare.unwrap_or_else(|| Dispatch::new(Sink::default()));
        let sink = dispatch
            .downcast_ref::<Sink>()
            .expect("a session subscriber");
        let parent = dispatcher::get_default(|prior| {
            prior
                .downcast_ref::<Sink>()
                .map_or_else(|| prior.clone(), Sink::parent)
        });
        *sink.forward.lock().unwrap_or_else(PoisonError::into_inner) = Some(parent);
        let thread = thread::current().id();
        #[cfg(not(target_arch = "wasm32"))]
        let mut route = route;
        #[cfg(not(target_arch = "wasm32"))]
        let pulse = here.0.filter(|_| counted.is_none()).map(|at| {
            let watch = self
                .0
                .file
                .get()
                .filter(|(who, _)| *who == thread)
                .map(|(_, watch)| watch)
                .or(route.monitor.as_ref())
                .unwrap_or_else(|| sink.watch.get_or_init(Watch::local))
                .clone();
            let previous = route.busy.replace((watch.clone(), at));
            watch.begin(at, previous)
        });
        *sink.record.lock().unwrap_or_else(PoisonError::into_inner) = Some(Record {
            thread,
            owner: self.clone(),
            route,
            here,
            counts: counted.unwrap_or_else(|| Arc::clone(&sink.counts)),
            observed: Observations::default(),
            catching,
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            watch: PageWatch::default(),
        });
        let back = dispatcher::set_default(&dispatch);
        Scope {
            dispatch: Some(dispatch),
            back: Some(back),
            #[cfg(not(target_arch = "wasm32"))]
            pulse,
        }
    }
}

/// A worker gets the invocation's name, limits and audience. Its own
/// observations travel back with its selected panic payload.
pub(in crate::fault) struct Loan {
    owner: Diagnostics,
    here: (Option<At>, u64),
    route: Route,
    counts: Arc<Counts>,
}

impl Loan {
    pub(in crate::fault) fn here() -> Option<Self> {
        current(|event| {
            Some(Self {
                owner: event.owner.clone(),
                here: event.here,
                route: event.route.clone(),
                counts: Arc::clone(&event.counts),
            })
        })
    }

    pub(in crate::fault) fn take(&self) -> Option<Scope> {
        if current(|event| event.here == self.here && Arc::ptr_eq(&event.counts, &self.counts)) {
            return None;
        }
        let route = Route {
            ear: self.route.ear.clone(),
            seen: self.route.seen.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            monitor: None,
            #[cfg(not(target_arch = "wasm32"))]
            busy: None,
        };
        Some(
            self.owner
                .enter(route, self.here, Some(Arc::clone(&self.counts)), false),
        )
    }
}

/// The tracing guard restores the previous listener on normal return and unwind.
pub(crate) struct Scope {
    dispatch: Option<Dispatch>,
    back: Option<DefaultGuard>,
    #[cfg(not(target_arch = "wasm32"))]
    pulse: Option<Running>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        drop(self.back.take());
        #[cfg(not(target_arch = "wasm32"))]
        drop(self.pulse.take());
        let Some(dispatch) = self.dispatch.take() else {
            return;
        };
        let sink = dispatch.downcast_ref::<Sink>().expect("our subscriber");
        let record = sink
            .record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("active scope");
        let parent = sink
            .forward
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(parent);
        record
            .owner
            .0
            .spares
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(dispatch);
    }
}

/// Leave other tracing events with the subscriber selected by the caller.
#[derive(Default)]
struct Sink {
    record: Mutex<Option<Record>>,
    forward: Mutex<Option<Dispatch>>,
    counts: Arc<Counts>,
    #[cfg(not(target_arch = "wasm32"))]
    watch: OnceLock<Watch>,
}

impl Sink {
    fn parent(&self) -> Dispatch {
        self.forward
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(Dispatch::none)
    }
}

impl Subscriber for Sink {
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::sometimes()
    }
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        self.parent().enabled(m)
    }
    fn new_span(&self, s: &span::Attributes<'_>) -> span::Id {
        self.parent().new_span(s)
    }
    fn record(&self, id: &span::Id, r: &span::Record<'_>) {
        self.parent().record(id, r);
    }
    fn record_follows_from(&self, id: &span::Id, from: &span::Id) {
        self.parent().record_follows_from(id, from);
    }
    fn event(&self, event: &Event<'_>) {
        self.parent().event(event);
    }
    fn enter(&self, id: &span::Id) {
        self.parent().enter(id);
    }
    fn exit(&self, id: &span::Id) {
        self.parent().exit(id);
    }
    fn clone_span(&self, id: &span::Id) -> span::Id {
        self.parent().clone_span(id)
    }
    fn try_close(&self, id: span::Id) -> bool {
        self.parent().try_close(id)
    }
    fn current_span(&self) -> span::Current {
        self.parent().current_span()
    }
}
