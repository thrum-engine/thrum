//! A development session watches its own calls. A tool reads a mapped
//! pulse. Otherwise a retained lane looks at its pulse until the owner
//! drops it, even when the game never returns from a rule.

use crate::fault::report::At;
use std::{
    io::Write as _,
    path::Path,
    sync::{Arc, Weak},
    thread,
    time::Duration,
};
use thrum_link::pulse::{Busy, Pulse};

const LOOK: Duration = Duration::from_millis(250);
const TOLD: u32 = 6;
const ENDS: u32 = 240;

/// A delayed report is valid only for the call the observer saw.
#[derive(Clone, Copy)]
pub(crate) struct Hang<'a> {
    pulse: &'a Pulse,
    turn: u64,
}

impl Hang<'_> {
    pub(crate) fn words(self) -> Option<String> {
        self.pulse
            .busy()
            .filter(|busy| busy.turn == self.turn)
            .map(|busy| busy.hangs(LOOK * TOLD))
    }
}

type Hangs = Box<dyn Fn(Hang<'_>) + Send + Sync>;

#[derive(Clone)]
pub(super) struct Watch(Arc<Monitor>);

struct Monitor {
    progress: Arc<Progress>,
    observer: Option<thread::Thread>,
}

struct Progress {
    pulse: Pulse,
    closing: std::sync::atomic::AtomicBool,
    file: Option<&'static Pulse>,
    hears: Option<Hangs>,
    #[cfg(unix)]
    owner: std::sync::atomic::AtomicUsize,
}

impl Progress {
    fn pulse(&self) -> &Pulse {
        self.file.unwrap_or(&self.pulse)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.progress
            .closing
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(observer) = &self.observer {
            observer.unpark();
        }
    }
}

impl Watch {
    pub(super) fn local() -> Self {
        Self::new(None, None)
    }

    pub(super) fn in_file(file: &Path) -> Option<Self> {
        Some(Self::new(Some(Pulse::in_file(file).ok()?), None))
    }

    pub(super) fn reported(hears: impl Fn(Hang<'_>) + Send + Sync + 'static) -> Self {
        Self::new(None, Some(Box::new(hears)))
    }

    fn new(file: Option<&'static Pulse>, hears: Option<Hangs>) -> Self {
        let progress = Arc::new(Progress {
            pulse: Pulse::default(),
            closing: std::sync::atomic::AtomicBool::new(false),
            file,
            hears,
            #[cfg(unix)]
            owner: std::sync::atomic::AtomicUsize::new(0),
        });
        let lane = Arc::downgrade(&progress);
        #[cfg(unix)]
        last_words::listen();
        // A program forbidden to start threads can still run its rules.
        let observer = thread::Builder::new()
            .name("thrum-watch".into())
            .spawn(move || watch(&lane))
            .ok()
            .map(|started| started.thread().clone());
        Self(Arc::new(Monitor { progress, observer }))
    }

    pub(super) fn begin(self, at: At, previous: Option<(Self, At)>) -> Running {
        if let Some((parent, _)) = &previous {
            parent.end();
        }
        self.resume(at);
        Running {
            watch: self,
            previous,
        }
    }

    fn resume(&self, at: At) {
        let progress = &self.0.progress;
        #[cfg(unix)]
        progress
            .owner
            .store(last_words::caller(), std::sync::atomic::Ordering::Release);
        progress.pulse().begin(at.name, at.tick, at.into());
    }

    fn end(&self) {
        let progress = &self.0.progress;
        progress.pulse().end();
        #[cfg(unix)]
        progress
            .owner
            .store(0, std::sync::atomic::Ordering::Release);
    }
}

/// A nested invocation suspends the outer one until it returns.
pub(super) struct Running {
    watch: Watch,
    previous: Option<(Watch, At)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.watch.end();
        if let Some((parent, at)) = self.previous.take() {
            parent.resume(at);
        }
    }
}

fn watch(lane: &Weak<Progress>) {
    let (mut turn, mut looks) = (0, 0);
    #[cfg(unix)]
    let tool = std::os::unix::process::parent_id();
    loop {
        thread::park_timeout(LOOK);
        let Some(progress) = lane.upgrade() else {
            return;
        };
        if progress.closing.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        #[cfg(unix)]
        last_words::report(&progress.owner, progress.pulse());
        let pulse = progress.pulse();
        let Some(active) = pulse.active_turn() else {
            looks = 0;
            continue;
        };
        looks = if active == turn { looks + 1 } else { 0 };
        turn = active;
        if progress.file.is_some() {
            // A tool that disappeared can no longer end its hung child.
            #[cfg(unix)]
            if looks >= 4 && std::os::unix::process::parent_id() != tool {
                std::process::exit(1);
            }
            continue;
        }
        if looks == TOLD {
            let report = Hang { pulse, turn };
            if let Some(hears) = &progress.hears {
                hears(report);
            } else if let Some(message) = report.words() {
                write(&message);
            }
        } else if looks == ENDS
            && progress.hears.is_none()
            && let Some(busy) = pulse.busy()
            && busy.turn == turn
        {
            end(&busy);
        }
    }
}

fn write(line: &str) {
    let _heard = writeln!(std::io::stderr().lock(), "{line}");
}

fn end(busy: &Busy) -> ! {
    write(&format!(
        "{}\nThe program ends here, because nothing else can end that rule.",
        busy.hangs(LOOK * ENDS)
    ));
    std::process::exit(101)
}

/// A signal handler cannot enter tracing, allocate or take a lock. Send
/// only the ID of the aborting thread. Its own observer writes the pulse.
#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "last words on an exhausted stack require signal-safe Unix operations"
)]
mod last_words {
    use std::sync::{
        Once,
        atomic::{AtomicUsize, Ordering},
    };

    const ABORT: i32 = 6;
    const ERRORS: i32 = 2;
    static ABORTED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" {
        fn signal(number: i32, handler: usize) -> usize;
        fn write(file: i32, bytes: *const std::ffi::c_void, length: usize) -> isize;
        fn pthread_self() -> std::os::unix::thread::RawPthread;
        fn sleep(seconds: u32) -> u32;
    }

    pub(super) fn caller() -> usize {
        // SAFETY: pthread_self takes no arguments and returns a live thread ID.
        let caller = unsafe { pthread_self() };
        #[cfg(target_vendor = "apple")]
        {
            caller
        }
        #[cfg(target_os = "linux")]
        {
            // Linux pthread_t is an unsigned long. Never compare a truncated ID.
            usize::try_from(caller).unwrap_or_default()
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            caller as usize
        }
    }

    pub(super) fn listen() {
        static LISTEN: Once = Once::new();
        LISTEN.call_once(|| {
            // SAFETY: The signal handler has C linkage and process lifetime.
            unsafe { signal(ABORT, aborts as *const () as usize) };
        });
    }

    extern "C" fn aborts(_signal: i32) {
        // SAFETY: Restore the default action before returning to the abort.
        unsafe { signal(ABORT, 0) };
        ABORTED.store(caller(), Ordering::Release);
        // SAFETY: sleep is async-signal-safe. Bound the wait even if a thread
        // is not running a game or the OS refused an observer.
        unsafe { sleep(1) };
    }

    pub(super) fn report(owner: &AtomicUsize, pulse: &thrum_link::pulse::Pulse) {
        let who = ABORTED.load(Ordering::Acquire);
        if who == 0 || owner.load(Ordering::Acquire) != who {
            return;
        }
        pulse.last_words(&mut |words| {
            // SAFETY: The slice lives across write. The dying thread may hold
            // stderr's Rust lock, so the observer writes to its descriptor.
            unsafe { write(ERRORS, words.as_ptr().cast(), words.len()) };
        });
        ABORTED.store(0, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::{Hang, Pulse};
    use thrum_link::pulse::Kind;

    #[test]
    fn a_delayed_notice_cannot_blame_the_same_rule_in_the_next_play() {
        let pulse = Pulse::default();
        pulse.begin("drive", 8, Kind::Rule);
        let report = Hang {
            pulse: &pulse,
            turn: pulse.active_turn().unwrap(),
        };
        assert!(report.words().unwrap().contains("drive"));
        pulse.end();
        assert_eq!(report.words(), None);
        pulse.begin("drive", 8, Kind::Rule);
        assert_eq!(report.words(), None);
    }
}
