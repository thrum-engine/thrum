//! What a thread did that is worth telling somebody who wonders why a picture came late: the shaders it built,
//! the things it made ready to be drawn, and how long each took.
//!
//! Nothing is kept until somebody [listens](listen) on that thread, so an engine without tools pays for one look
//! at a thread's own cell. Another thread's work holds up no picture and is not told.

use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{borrow::Cow, cell::RefCell};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// What kind of work it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// The device built a pipeline of shaders.
    Shader,
    /// Something was read, decoded or made, so that a picture can have it.
    Load,
    /// A function of the game that runs for each picture.
    Frame,
    /// Something that a tool asked for.
    Tool,
}

/// One piece of work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted {
    /// Its kind.
    pub work: Work,
    /// What it was.
    pub name: Cow<'static, str>,
    /// How long the thread was at it.
    pub took: Duration,
}

/// The name of making the solid shapes of a level ready, which whoever tells of it looks for.
pub const LEVEL: &str = "the solid shapes of the level";

/// The most that is kept between two takings. What comes after is counted into the last.
const MOST: usize = 512;

thread_local! {
    static HERE: RefCell<Option<Vec<Noted>>> = const { RefCell::new(None) };
}

/// Keep what this thread does from now on, or stop.
pub fn listen(on: bool) {
    HERE.with_borrow_mut(|here| match (&here, on) {
        (None, true) => *here = Some(Vec::new()),
        (Some(_), false) => *here = None,
        _ => {}
    });
}

/// Whether anybody listens to this thread.
#[must_use]
pub fn listens() -> bool {
    HERE.with_borrow(Option::is_some)
}

/// Move what was kept since the last time into this list, which is emptied first.
pub fn take(into: &mut Vec<Noted>) {
    into.clear();
    HERE.with_borrow_mut(|here| {
        if let Some(here) = here {
            std::mem::swap(here, into);
        }
    });
}

/// Say that this was done, if anybody listens.
pub fn say(work: Work, name: impl Into<Cow<'static, str>>, took: Duration) {
    HERE.with_borrow_mut(|here| {
        let Some(here) = here else { return };
        if here.len() == MOST {
            let last = &mut here[MOST - 1];
            last.took += took;
        } else {
            here.push(Noted {
                work,
                name: name.into(),
                took,
            });
        }
    });
}

/// Do this, and say how long it took if anybody listens.
pub fn time<T>(work: Work, name: impl FnOnce() -> Cow<'static, str>, run: impl FnOnce() -> T) -> T {
    if !listens() {
        return run();
    }
    let start = Instant::now();
    let done = run();
    say(work, name(), start.elapsed());
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_kept_for_a_thread_that_is_listened_to() {
        let work = || time(Work::Load, || "a map".into(), || 7);
        let mut taken = Vec::new();
        assert_eq!(work(), 7);
        take(&mut taken);
        assert_eq!(taken, []);

        listen(true);
        work();
        std::thread::spawn(work).join().unwrap();
        take(&mut taken);
        assert_eq!(taken.len(), 1, "the work of another thread holds up nobody");
        assert_eq!((taken[0].work, &*taken[0].name), (Work::Load, "a map"));
        take(&mut taken);
        assert_eq!(taken, []);

        for _ in 0..MOST + 9 {
            say(Work::Frame, "hud", Duration::from_millis(1));
        }
        take(&mut taken);
        assert_eq!(taken.len(), MOST);
        assert_eq!(taken[MOST - 1].took, Duration::from_millis(10));
        listen(false);
        assert!(!listens());
    }
}
