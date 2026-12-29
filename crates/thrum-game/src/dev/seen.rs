//! What the last tick asked of the world's solid things and what it met, and the marks that rules and frame
//! functions drew, kept for the picture that shows what is solid.
//!
//! It is kept while a tool is attached, whether or not anybody looks, so that the picture of a game that stands
//! still can show the tick that is over. A tick keeps so many questions and counts the rest.

use std::{
    cell::RefCell,
    panic::Location,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use smallvec::SmallVec;

use crate::{
    Entity, Layer,
    fault::{self, Kind},
    ids::location,
    sketch::{Form, Place},
};

/// The most questions of one tick that are kept, and the most marks.
pub(crate) const MOST: usize = 512;
/// The most things that one question keeps of those it met. The rest are counted.
const MET: usize = 4;

/// The rule or frame function and the line of the game that something is from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct From {
    pub(crate) name: &'static str,
    place: &'static Location<'static>,
}

impl From {
    /// The game's own line, or nothing for what the engine did by itself.
    pub(crate) fn line(self) -> Option<String> {
        let own = location::is_the_games(self.place.file());
        own.then(|| format!("{}:{}", self.place.file(), self.place.line()))
    }
}

/// What a question looks through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reach {
    /// A line, or everything there is.
    Thin,
    /// So far about a point, or about each point of the way.
    Ball(f32),
    /// Half the size of a box that stands square.
    Box([f32; 2]),
}

/// One thing that a question met.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Met {
    pub(crate) at: Place,
    pub(crate) entity: Option<Entity>,
    pub(crate) layer: Option<Layer>,
}

/// A question that a rule asked, and what it met.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    /// The call, as the game writes it.
    pub(crate) call: &'static str,
    pub(crate) from: Place,
    pub(crate) to: Option<Place>,
    pub(crate) reach: Reach,
    /// The first that were met.
    pub(crate) met: SmallVec<[Met; 1]>,
    /// How many were met.
    pub(crate) count: usize,
}

impl Asked {
    pub(crate) fn new(call: &'static str, from: impl Into<Place>, reach: Reach) -> Self {
        Self {
            call,
            from: from.into(),
            to: None,
            reach,
            met: SmallVec::new(),
            count: 0,
        }
    }

    pub(crate) fn to(mut self, to: impl Into<Place>) -> Self {
        self.to = Some(to.into());
        self
    }

    pub(crate) fn met(mut self, met: impl IntoIterator<Item = Met>) -> Self {
        for met in met {
            self.count += 1;
            if self.met.len() < MET {
                self.met.push(met);
            }
        }
        self
    }
}

/// A mark of the game's own.
#[derive(Clone, Debug)]
pub(crate) struct Sketch {
    pub(crate) at: Place,
    pub(crate) form: Form,
    pub(crate) name: String,
}

/// What one tick, or one picture, left behind.
#[derive(Clone, Debug, Default)]
pub(crate) struct Left {
    pub(crate) asked: Vec<(From, Asked)>,
    pub(crate) sketches: Vec<(From, Sketch)>,
    /// How many questions and marks there was no room for.
    pub(crate) more: [usize; 2],
}

/// Something that a tick or a picture leaves behind, in a list of its own.
trait Leaves: Sized {
    /// Which of [`Left::more`] counts it.
    const LIST: usize;
    fn list(left: &mut Left) -> &mut Vec<(From, Self)>;
}

impl Leaves for Asked {
    const LIST: usize = 0;
    fn list(left: &mut Left) -> &mut Vec<(From, Self)> {
        &mut left.asked
    }
}

impl Leaves for Sketch {
    const LIST: usize = 1;
    fn list(left: &mut Left) -> &mut Vec<(From, Self)> {
        &mut left.sketches
    }
}

/// Counts what a list has no more room for. It takes no lock, so that the threads of one rule do not wait for
/// each other to say so.
#[derive(Default)]
struct Full {
    /// One more than the tick whose list is full, or nothing. A picture's is always of the first.
    of: AtomicU64,
    more: AtomicUsize,
}

impl Full {
    fn counts(&self, of: u64) -> bool {
        let full = self.of.load(Ordering::Relaxed) == of;
        if full {
            self.more.fetch_add(1, Ordering::Relaxed);
        }
        full
    }

    fn empty(&self) {
        self.of.store(0, Ordering::Relaxed);
        self.more.store(0, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Kept {
    tick: Option<u64>,
    /// That tick is over. One of its number that comes now is another, after a jump back in time.
    over: bool,
    of_tick: Left,
    of_picture: Left,
}

/// What a game keeps for the tools that are attached to it.
#[derive(Default)]
pub(crate) struct Seen {
    kept: Mutex<Kept>,
    /// Of the tick's two lists, and of the picture's.
    full: [[Full; 2]; 2],
}

thread_local! {
    /// Where the game that runs on this thread keeps it, or nothing without a tool.
    static HERE: RefCell<Option<Arc<Seen>>> = const { RefCell::new(None) };
}

/// Keeps what runs on this thread until it is dropped.
pub(crate) struct Listens(Option<Arc<Seen>>);

impl Drop for Listens {
    fn drop(&mut self) {
        HERE.set(self.0.take());
    }
}

impl Seen {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep what the rules of the next ticks ask and draw.
    pub(crate) fn listen(self: &Arc<Self>) -> Listens {
        self.lock().over = true;
        // What there was no room for stays counted until the next tick asks something.
        for full in &self.full[0] {
            full.of.store(0, Ordering::Relaxed);
        }
        self.stays()
    }

    fn stays(self: &Arc<Self>) -> Listens {
        Listens(HERE.replace(Some(Arc::clone(self))))
    }

    /// Keep what the frame functions of the next picture draw.
    pub(crate) fn listen_to_picture(self: &Arc<Self>) -> Listens {
        self.lock().of_picture = Left::default();
        self.full[1].iter().for_each(Full::empty);
        self.stays()
    }

    /// What this tick left, if it was the last that ran here, and what the last picture did.
    pub(crate) fn left(&self, tick: u64) -> [Left; 2] {
        let kept = self.lock();
        let with_more = |left: &Left, full: &[Full; 2]| Left {
            more: std::array::from_fn(|list| full[list].more.load(Ordering::Relaxed)),
            ..left.clone()
        };
        let of_tick = (kept.tick == Some(tick)).then(|| with_more(&kept.of_tick, &self.full[0]));
        [
            of_tick.unwrap_or_default(),
            with_more(&kept.of_picture, &self.full[1]),
        ]
    }

    fn keep<T: Leaves>(&self, place: &'static Location<'static>, make: impl FnOnce() -> T) {
        let (at, _) = fault::here();
        let Some(at) = at else { return };
        let of_picture = usize::from(at.kind != Kind::Rule);
        let of = if of_picture == 0 { at.tick + 1 } else { 1 };
        let full = &self.full[of_picture][T::LIST];
        if full.counts(of) {
            return;
        }
        let from = From {
            name: at.name,
            place,
        };
        // Before the lock, because the name of a mark is worked out by the game, which may ask something for it.
        let made = make();
        let kept = &mut *self.lock();
        if of_picture == 0 && (kept.over || kept.tick != Some(at.tick)) {
            kept.tick = Some(at.tick);
            kept.over = false;
            kept.of_tick = Left::default();
            self.full[0].iter().for_each(Full::empty);
        }
        let left = if of_picture == 0 {
            &mut kept.of_tick
        } else {
            &mut kept.of_picture
        };
        let list = T::list(left);
        if list.len() < MOST {
            list.push((from, made));
        } else {
            full.of.store(of, Ordering::Relaxed);
            full.counts(of);
        }
    }
}

/// What a thread that works for a rule keeps it in.
pub(crate) fn here() -> Option<Arc<Seen>> {
    HERE.with_borrow(Clone::clone)
}

/// Work for a rule of the game that keeps it there.
pub(crate) fn stay(seen: Option<Arc<Seen>>) {
    HERE.set(seen);
}

#[inline]
#[track_caller]
fn keep<T: Leaves>(make: impl FnOnce() -> T) {
    let place = Location::caller();
    HERE.with_borrow(|here| {
        if let Some(seen) = here
            && !fault::said::is_quiet()
        {
            seen.keep(place, make);
        }
    });
}

/// Keep a question. Whoever asks tracks its caller, so that the line is the game's.
#[inline]
#[track_caller]
pub(crate) fn asked(make: impl FnOnce() -> Asked) {
    keep(make);
}

/// Keep a mark of the game's own.
#[inline]
#[track_caller]
pub(crate) fn sketched(make: impl FnOnce() -> (Place, Form, String)) {
    keep(|| {
        let (at, form, name) = make();
        Sketch { at, form, name }
    });
}

/// Whether anybody keeps what is asked here, for an answer that would have to be worked out twice.
#[inline]
pub(crate) fn listens() -> bool {
    HERE.with_borrow(Option::is_some)
}
