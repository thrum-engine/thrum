//! The helpers of a program, which sleep between ticks.

use std::{
    any::Any,
    cell::UnsafeCell,
    hint,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    ptr::NonNull,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread,
};

use super::{Crew, Hands};

/// How many help with a tick if nobody says how many.
const USUAL_HELPERS: usize = 7;
/// A claim carries its own helper limit. A thread descheduled between calls may
/// resume after the next caller has requested a smaller crew.
const SHARE_BITS: u32 = 29;
const SHARE_MASK: u64 = (1 << SHARE_BITS) - 1;
const MAX_HELPERS: usize = 63;
/// The fewest rows of a query that are worth a share of their own.
const ROWS: usize = 64;
/// How often somebody who waits looks before others get the processor.
const LOOKS: u32 = 2_000;

type Panic = Box<dyn Any + Send>;

/// Work that is lent out in shares: what it is, and how to run a share of it.
#[derive(Clone, Copy)]
struct Work {
    lent: NonNull<()>,
    run: fn(NonNull<()>, usize),
}

/// Apart from what other threads write.
#[repr(align(128))]
struct Alone<T>(T);

pub(super) struct Pool {
    /// Held by the thread whose crew this is.
    taken: Mutex<()>,
    /// Eligible helpers (6 bits), shares offered (29) and shares taken (29).
    shares: Alone<AtomicU64>,
    /// How many shares helpers have done.
    done: Alone<AtomicU32>,
    /// Written by the thread whose crew this is while every share is done, and read by who has taken
    /// a share and not yet done it.
    work: UnsafeCell<Work>,
    /// Whether a share panicked, and the first such panic.
    failed: AtomicBool,
    panics: Mutex<Vec<Panic>>,
    /// The call that helpers are to stay for, or zero.
    open: Alone<AtomicU64>,
    calls: Mutex<Calls>,
    called: Condvar,
}

struct Calls {
    /// How many there have been.
    count: u64,
    /// How many helpers the last one was for.
    helpers: usize,
    /// How many there are.
    hired: usize,
}

// SAFETY: `work` is the one part that is not for sharing by itself. Its field says who touches it, and
// `shares` and `done` put the write before every read and every read before the next write.
#[expect(unsafe_code, reason = "lend work to threads that outlive it")]
unsafe impl Sync for Pool {}

static POOL: Pool = Pool {
    taken: Mutex::new(()),
    shares: Alone(AtomicU64::new(0)),
    done: Alone(AtomicU32::new(0)),
    work: UnsafeCell::new(Work {
        lent: NonNull::dangling(),
        run: |_, _| {},
    }),
    failed: AtomicBool::new(false),
    panics: Mutex::new(Vec::new()),
    open: Alone(AtomicU64::new(0)),
    calls: Mutex::new(Calls {
        count: 0,
        helpers: 0,
        hired: 0,
    }),
    called: Condvar::new(),
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Look again soon, and after a while let others have the processor meanwhile.
fn wait(looks: &mut u32) {
    *looks += 1;
    if *looks < LOOKS {
        hint::spin_loop();
    } else {
        thread::yield_now();
    }
}

/// Lets the helpers go, whichever way the work ends.
struct Close;

impl Drop for Close {
    fn drop(&mut self) {
        POOL.open.0.store(0, Ordering::Release);
    }
}

/// Have helpers at hand while `work` runs. It runs alone if another crew is at work, such as the one
/// whose share this is.
pub(in crate::sim) fn gather<R>(helpers: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let helpers = helpers.min(MAX_HELPERS);
    let taken = match POOL.taken.try_lock() {
        Ok(taken) => taken,
        Err(TryLockError::Poisoned(taken)) => taken.into_inner(),
        Err(TryLockError::WouldBlock) => return work(&Crew::alone()),
    };
    if helpers == 0 {
        return work(&Crew::alone());
    }
    POOL.call(helpers);
    let close = Close;
    let made = work(&Crew(Hands::Pool(&POOL, helpers)));
    drop(close);
    drop(taken);
    made
}

/// Run each row of a query once.
pub(in crate::sim) fn each_row<T: Send>(rows: &mut [T], run: impl Fn(&mut T) + Send + Sync) {
    let helpers = (rows.len() / ROWS).saturating_sub(1).min(usual_helpers());
    if helpers == 0 {
        rows.iter_mut().for_each(run);
        return;
    }
    // A few shares each, so that a helper that comes late or has slow rows holds nobody up.
    let most = rows.len().div_ceil(4 * (helpers + 1)).max(ROWS);
    gather(helpers, |crew| {
        crew.each_mut(rows, most, |_, rows| rows.iter_mut().for_each(&run));
    });
}

/// As many as are worth calling on this computer.
pub(in crate::sim) fn usual_helpers() -> usize {
    thread::available_parallelism().map_or(0, |count| USUAL_HELPERS.min(count.get() - 1))
}

impl Pool {
    fn call(&'static self, helpers: usize) {
        let mut calls = lock(&self.calls);
        while calls.hired < helpers {
            let place = calls.hired;
            let helper = thread::Builder::new().name(format!("thrum helper {place}"));
            // Without it the others do its shares.
            if helper.spawn(move || self.help(place)).is_err() {
                break;
            }
            calls.hired += 1;
        }
        calls.count += 1;
        calls.helpers = helpers;
        self.open.0.store(calls.count, Ordering::Release);
        self.called.notify_all();
    }

    /// Come at each call that is for this many helpers, and take shares until it is over.
    fn help(&self, place: usize) {
        let mut answered = 0;
        loop {
            let mut calls = lock(&self.calls);
            while calls.count == answered || calls.helpers <= place {
                answered = calls.count;
                calls = self
                    .called
                    .wait(calls)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            answered = calls.count;
            drop(calls);
            crate::sim::frame_threads::starting();
            let mut looks = 0;
            while self.open.0.load(Ordering::Acquire) == answered {
                if let Some(share) = self.take(place + 1) {
                    self.run(share);
                    self.done.0.fetch_add(1, Ordering::Release);
                    looks = 0;
                } else {
                    wait(&mut looks);
                }
            }
        }
    }

    /// Take a share that nobody has taken.
    fn take(&self, hand: usize) -> Option<usize> {
        let mut shares = self.shares.0.load(Ordering::Relaxed);
        loop {
            let helpers = shares >> (2 * SHARE_BITS);
            let count = (shares >> SHARE_BITS) & SHARE_MASK;
            let taken = shares & SHARE_MASK;
            if hand as u64 > helpers || taken >= count {
                return None;
            }
            // Whatever the work was when this thread looked, it takes a share of the work there is.
            match self.shares.0.compare_exchange_weak(
                shares,
                shares + 1,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return usize::try_from(taken).ok(),
                Err(now) => shares = now,
            }
        }
    }

    /// Run a share that this thread has taken.
    fn run(&self, share: usize) {
        // SAFETY: the thread that lent the work writes it only when every share is done, and this one
        // is not. Taking it came after the write.
        #[expect(unsafe_code, reason = "read the work a taken share is of")]
        let work = unsafe { *self.work.get() };
        let ran = catch_unwind(AssertUnwindSafe(|| (work.run)(work.lent, share)));
        if let Err(panic) = ran {
            // Even dropping a second panic payload may unwind. Keep every
            // payload until nobody can still be using the caller's stack.
            lock(&self.panics).push(panic);
            self.failed.store(true, Ordering::Relaxed);
        }
    }

    /// Lend out some work, and return when all of it is done. Only for the thread that has taken this
    /// pool, which holds the one [`Crew`] that leads here.
    pub(super) fn share<F: Fn(usize) + Sync>(&self, shares: usize, helpers: usize, run: &F) {
        fn run_share<F: Fn(usize)>(lent: NonNull<()>, share: usize) {
            // SAFETY: `lent` is the `run` of `Pool::share`, which returns after the last share.
            #[expect(unsafe_code, reason = "find the lent work again")]
            let run = unsafe { lent.cast::<F>().as_ref() };
            run(share);
        }
        if shares as u64 > SHARE_MASK {
            (0..shares).for_each(run);
            return;
        }
        let count = u32::try_from(shares).expect("29 bits fit u32");
        let offer = ((helpers as u64) << (2 * SHARE_BITS)) | (u64::from(count) << SHARE_BITS);
        let work = Work {
            lent: NonNull::from(run).cast(),
            run: run_share::<F>,
        };
        // SAFETY: only this thread lends work, and all it lent before is done, so nobody reads.
        #[expect(unsafe_code, reason = "lend work to the helpers")]
        unsafe {
            *self.work.get() = work;
        }
        self.done.0.store(0, Ordering::Relaxed);
        self.shares.0.store(offer, Ordering::Release);
        let mut own = 0;
        while let Some(share) = self.take(0) {
            self.run(share);
            own += 1;
        }
        let mut looks = 0;
        while self.done.0.load(Ordering::Acquire) < count - own {
            wait(&mut looks);
        }
        if self.failed.swap(false, Ordering::Relaxed) {
            let mut panics = std::mem::take(&mut *lock(&self.panics)).into_iter();
            let first = panics.next().expect("a failed share left its panic");
            for other in panics {
                if let Err(nested) = catch_unwind(AssertUnwindSafe(|| drop(other))) {
                    // A destructor that panics can return another such payload.
                    // Preserve the original fault without recursive unwinding.
                    #[expect(
                        clippy::mem_forget,
                        reason = "a secondary destructor already panicked and must never run recursively"
                    )]
                    std::mem::forget(nested);
                }
            }
            resume_unwind(first);
        }
    }
}
