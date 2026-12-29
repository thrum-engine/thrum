//! A pipeline whose shaders can be exchanged while its owner keeps it.

use std::{
    ops::Deref,
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// Frames a pipeline may go unused and still count as running every frame. A reload can fall
/// inside a frame, before the pass is recorded.
pub(super) const IDLE_FRAMES: u64 = 2;

/// A version records use against its own host's frame counter, without retaining its recipes.
#[derive(Clone, Debug)]
pub(super) struct Frames(Arc<AtomicU64>);

impl Default for Frames {
    fn default() -> Self {
        Self(Arc::new(AtomicU64::new(1)))
    }
}

impl Frames {
    pub(super) fn next(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn now(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// When a pipeline was last used, kept after the pipeline itself has gone.
#[derive(Debug, Default)]
pub(super) struct Usage {
    frames: Frames,
    last: AtomicU64,
    before: AtomicU64,
    /// A draw that holds this version was recorded to be run every frame.
    recorded: AtomicBool,
}

impl Usage {
    fn mark(&self) {
        let frame = self.frames.now();
        let last = self.last.load(Ordering::Relaxed);
        if last != frame {
            self.before.store(last, Ordering::Relaxed);
            self.last.store(frame, Ordering::Relaxed);
        }
    }

    pub(crate) fn ever(&self) -> bool {
        self.last.load(Ordering::Relaxed) != 0
    }

    /// Whether the pipeline ran some time ago and has stopped, as one does that made a table when
    /// the scene was prepared. A new version of it would never run by itself.
    pub(crate) fn finished(&self) -> bool {
        if self.recorded.load(Ordering::Relaxed) {
            return true;
        }
        let last = self.last.load(Ordering::Relaxed);
        let before = self.before.load(Ordering::Relaxed);
        let every = if before == 0 { 0 } else { last - before };
        self.ever() && self.frames.now() - last > IDLE_FRAMES.max(2 * every)
    }

    /// Whether it had [finished](Self::finished) by the end of `frame`.
    pub(crate) fn finished_by(&self, frame: u64) -> bool {
        self.last.load(Ordering::Relaxed) <= frame && self.finished()
    }
}

/// A pipeline as [`PipelineDevice`](crate::runtime::PipelineDevice) returns it in a build that reloads
/// shaders. It dereferences to its newest version, and its clones share every version.
pub struct Live<T>(Arc<Versions<T>>);

pub(crate) struct Versions<T> {
    first: Version<T>,
    usage: Arc<Usage>,
}

struct Version<T> {
    pipeline: T,
    next: OnceLock<Box<Self>>,
}

impl<T> Version<T> {
    fn new(pipeline: T) -> Self {
        Self {
            pipeline,
            next: OnceLock::new(),
        }
    }
}

impl<T> Live<T> {
    pub(super) fn new(pipeline: T, frames: &Frames) -> Self {
        Self(Arc::new(Versions {
            first: Version::new(pipeline),
            usage: Arc::new(Usage {
                frames: frames.clone(),
                last: AtomicU64::new(0),
                before: AtomicU64::new(0),
                recorded: AtomicBool::new(false),
            }),
        }))
    }

    pub(crate) fn downgrade(&self) -> Weak<Versions<T>> {
        Arc::downgrade(&self.0)
    }

    /// Say that a render bundle holds this version. Bundles are recorded again whenever a target is
    /// prepared, which would look like a pass that runs every so often.
    pub(crate) fn recorded_in_a_bundle(&self) {
        self.0.usage.recorded.store(true, Ordering::Relaxed);
    }

    pub(super) fn usage(&self) -> Arc<Usage> {
        Arc::clone(&self.0.usage)
    }
}

impl<T> Versions<T> {
    fn newest(&self) -> &Version<T> {
        let mut version = &self.first;
        while let Some(next) = version.next.get() {
            version = next;
        }
        version
    }

    /// Later uses take `pipeline`. Commands recorded with an older version keep it alive.
    pub(crate) fn publish(&self, pipeline: T) {
        let mut next = Box::new(Version::new(pipeline));
        while let Err(refused) = self.newest().next.set(next) {
            next = refused;
        }
    }
}

impl<T> Deref for Live<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.usage.mark();
        &self.0.newest().pipeline
    }
}

impl<T> Clone for Live<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: PartialEq> PartialEq for Live<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0.newest().pipeline == other.0.newest().pipeline
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Live<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.newest().pipeline.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::{Live, Usage};
    use std::sync::atomic::Ordering;

    #[test]
    fn only_a_pipeline_owners_frames_count_towards_idleness() {
        let own = super::Frames::default();
        let other = super::Frames::default();
        let handle = Live::new(1_u32, &own);
        assert_eq!(*handle, 1);
        for _ in 0..10 {
            other.next();
        }
        assert!(!handle.usage().finished());
        for _ in 0..10 {
            own.next();
        }
        assert!(handle.usage().finished());
    }

    #[test]
    fn clones_and_earlier_borrows_survive_a_replacement() {
        let owner = Live::new("first".to_owned(), &super::Frames::default());
        let clone = owner.clone();
        let borrowed: &String = &owner;
        let versions = owner.downgrade().upgrade().expect("a live pipeline");
        versions.publish("second".to_owned());
        versions.publish("third".to_owned());
        assert_eq!(borrowed, "first");
        assert_eq!(*owner, "third");
        assert_eq!(*clone, "third");
    }

    #[test]
    fn a_pass_that_runs_every_few_frames_has_not_finished() {
        let now = 1001;
        let usage = |before: u64, last: u64| {
            let usage = Usage::default();
            usage.frames.0.store(now, Ordering::Relaxed);
            usage.before.store(before, Ordering::Relaxed);
            usage.last.store(last, Ordering::Relaxed);
            usage
        };
        assert!(!Usage::default().finished(), "it never ran");
        assert!(!usage(now - 1, now).finished(), "it runs every frame");
        assert!(!usage(now - 600, now - 300).finished(), "it runs every 300");
        assert!(
            usage(now - 501, now - 500).finished(),
            "it ran at the start"
        );
        assert!(usage(0, now - 500).finished(), "it ran once");
        let bundled = Live::new("draw".to_owned(), &super::Frames::default());
        assert!(!bundled.usage().finished());
        bundled.recorded_in_a_bundle();
        assert!(bundled.usage().finished(), "the bundle keeps its version");
    }
}
