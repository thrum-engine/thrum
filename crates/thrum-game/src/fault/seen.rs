//! Install a tool's observer for a tick or a picture. Producing the mark
//! can itself invoke the game, so no subscription is borrowed across it.

use super::dev::events::{self, Diagnostics, Ear, Scope};
pub(crate) use crate::observation::marks::{Asked, From, Left, Met, Reach, Sketch};
use crate::observation::{
    Form, Place,
    marks::{Leaves, Marks},
};
use std::{panic::Location, sync::Arc};

#[derive(Default)]
pub(crate) struct Seen {
    marks: Arc<Marks>,
    listeners: Diagnostics,
}

pub(crate) struct Listens {
    _scope: Scope,
}

impl Seen {
    pub(crate) fn listen(&self) -> Listens {
        self.marks.begin_tick();
        self.stays()
    }

    pub(crate) fn listen_to_picture(&self) -> Listens {
        self.marks.begin_picture();
        self.stays()
    }

    fn stays(&self) -> Listens {
        Listens {
            _scope: self.listeners.listen(Arc::clone(&self.marks)),
        }
    }

    pub(crate) fn left(&self, tick: u64) -> [Left; 2] {
        self.marks.left(tick)
    }
}

#[inline]
#[track_caller]
fn keep<T: Leaves>(make: impl FnOnce() -> T) {
    let sink = events::current(|event| {
        if matches!(event.route.ear, Ear::Nobody) {
            return None;
        }
        let (at, _) = event.here;
        Some((at?, event.route.seen.clone()?))
    });
    if let Some((at, marks)) = sink {
        marks.keep(at, Location::caller(), make);
    }
}

/// Keep a question. Whoever asks tracks its caller, so that the line is the game's.
#[inline]
#[track_caller]
pub(crate) fn asked(make: impl FnOnce() -> Asked) {
    keep(make);
}

#[inline]
#[track_caller]
pub(crate) fn sketched(make: impl FnOnce() -> (Place, Form, String)) {
    keep(|| {
        let (at, form, name) = make();
        Sketch { at, form, name }
    });
}

#[inline]
pub(crate) fn listens() -> bool {
    events::current(|event| event.route.seen.is_some() && !matches!(event.route.ear, Ear::Nobody))
}
