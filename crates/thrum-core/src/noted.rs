//! Bounded observations for one run. The host supplies its monotonic clock when a tool
//! starts listening. The clock never participates in a rule result or a world image.

use std::{
    borrow::Cow,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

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

/// A run's observation channel. Clones refer to the same run, even across a thread handoff.
#[derive(Clone, Default)]
pub struct Notes(Arc<OnceLock<Listener>>);

struct Listener {
    now: Box<dyn Fn() -> Duration + Send + Sync>,
    kept: Mutex<Vec<Noted>>,
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Notes")
            .field("listening", &self.0.get().is_some())
            .finish()
    }
}

impl Notes {
    /// Start listening once. Previously handed-out handles see the same clock.
    pub fn listen(&self, now: impl Fn() -> Duration + Send + Sync + 'static) {
        self.0.get_or_init(|| Listener {
            now: Box::new(now),
            kept: Mutex::default(),
        });
    }

    /// Take all observations since the last call, recycling the caller's allocation.
    pub fn take(&self, into: &mut Vec<Noted>) {
        into.clear();
        if let Some(listener) = self.0.get() {
            let mut kept = listener
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::swap(&mut *kept, into);
        }
    }

    /// Record a completed operation on this run only.
    pub fn say(&self, work: Work, name: impl Into<Cow<'static, str>>, took: Duration) {
        if let Some(listener) = self.0.get() {
            let mut kept = listener
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if kept.len() == MOST {
                let last = &mut kept[MOST - 1];
                last.took = last.took.saturating_add(took);
            } else {
                kept.push(Noted {
                    work,
                    name: name.into(),
                    took,
                });
            }
        }
    }

    /// Measure only while the host listens. No lock is held across user work.
    pub fn time<T>(
        &self,
        work: Work,
        name: impl FnOnce() -> Cow<'static, str>,
        run: impl FnOnce() -> T,
    ) -> T {
        let Some(listener) = self.0.get() else {
            return run();
        };
        let start = (listener.now)();
        let done = run();
        self.say(work, name(), (listener.now)().saturating_sub(start));
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn listening_follows_one_run_across_threads_and_leaves_its_neighbour_alone() {
        let first = Notes::default();
        let neighbour = Notes::default();
        let sent = first.clone();
        let mut taken = Vec::new();
        first.time(Work::Load, || panic!("nobody listens"), || ());
        let clock = AtomicU64::default();
        first.listen(move || Duration::from_millis(clock.fetch_add(1, Ordering::Relaxed)));
        neighbour.listen(|| Duration::ZERO);
        neighbour.say(Work::Frame, "other game", Duration::from_millis(5));
        std::thread::spawn(move || {
            sent.time(Work::Load, || "a map".into(), || ());
        })
        .join()
        .unwrap();
        first.take(&mut taken);
        assert_eq!(taken.len(), 1);
        assert_eq!((taken[0].work, &*taken[0].name), (Work::Load, "a map"));
        assert_eq!(taken[0].took, Duration::from_millis(1));
        first.take(&mut taken);
        assert_eq!(taken, []);
        neighbour.take(&mut taken);
        assert_eq!(&*taken[0].name, "other game");
        for _ in 0..MOST + 9 {
            first.say(Work::Frame, "hud", Duration::from_millis(1));
        }
        first.take(&mut taken);
        assert_eq!(taken.len(), MOST);
        assert_eq!(taken[MOST - 1].took, Duration::from_millis(10));
    }
}
