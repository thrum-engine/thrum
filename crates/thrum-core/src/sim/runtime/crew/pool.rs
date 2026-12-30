//! The helpers of a program, which sleep between ticks.

use std::{
    any::Any,
    cell::{Cell, UnsafeCell},
    hint,
    marker::PhantomData,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    ptr::NonNull,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread,
};

// A delayed worker may have woken for another world. A claim carries
// its exact range of eligible hands, even when both worlds change width.
const SHARE_BITS: u32 = 26;
const SHARE_MASK: u64 = (1 << SHARE_BITS) - 1;
const HAND_BITS: u32 = 6;
const HAND_MASK: u64 = (1 << HAND_BITS) - 1;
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

/// A loan of disjoint work by one world. Both loans use the same helpers.
struct Loan {
    /// First reserved hand (6 bits), end (6), shares offered (26) and taken (26).
    shares: Alone<AtomicU64>,
    /// How many shares helpers have done.
    done: Alone<AtomicU32>,
    /// Written by the thread whose crew this is while every share is done, and read by who has taken
    /// a share and not yet done it.
    work: UnsafeCell<Option<Work>>,
    /// Whether a share panicked, and the first such panic.
    failed: AtomicBool,
    panics: Mutex<Vec<Panic>>,
    /// The call that helpers are to stay for, or zero.
    open: Alone<AtomicU64>,
}

struct Pool {
    loans: [Loan; 2],
    calls: Mutex<Calls>,
    called: Condvar,
}

#[derive(Clone, Copy)]
struct Call {
    number: u64,
    first: usize,
    end: usize,
}

struct Calls {
    count: u64,
    active: [Option<Call>; 2],
    hired: u64,
}

// SAFETY: `work` is the one part that is not for sharing by itself. Its field says who touches it, and
// `shares` and `done` put the write before every read and every read before the next write.
#[expect(unsafe_code, reason = "lend work to threads that outlive it")]
unsafe impl Sync for Loan {}

static POOL: Pool = Pool {
    loans: [const { Loan::idle() }; 2],
    calls: Mutex::new(Calls {
        count: 0,
        active: [None; 2],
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
pub(super) struct Reservation {
    // Loan::share has one lender. A helper cannot capture this reservation
    // in the Sync callback or start a second offer while the first is live.
    lender: PhantomData<Cell<()>>,
    slot: usize,
    first: usize,
    helpers: usize,
}

impl Reservation {
    pub(super) fn claim(first: usize, helpers: usize) -> Option<Self> {
        if helpers == 0 {
            return None;
        }
        POOL.call(first, helpers)
    }

    pub(super) fn hands(&self) -> usize {
        self.helpers + 1
    }

    pub(super) fn share<F: Fn(usize) + Sync>(&self, shares: usize, run: &F) {
        POOL.loans[self.slot].share(shares, self.first, self.helpers, run);
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut calls = lock(&POOL.calls);
        POOL.loans[self.slot].open.0.store(0, Ordering::Release);
        calls.active[self.slot] = None;
    }
}

impl Pool {
    fn call(&'static self, first: usize, helpers: usize) -> Option<Reservation> {
        let end = first + helpers;
        debug_assert!(end <= 63);
        let mut calls = lock(&self.calls);
        if calls
            .active
            .iter()
            .flatten()
            .any(|call| call.first < end && first < call.end)
        {
            return None;
        }
        let slot = calls.active.iter().position(Option::is_none)?;
        // A second process may only ever run the second side. Start
        // exactly its own hands, even if the earlier indices are idle.
        for place in first..end {
            if calls.hired & (1 << place) != 0 {
                continue;
            }
            let helper = thread::Builder::new().name(format!("thrum helper {place}"));
            if helper.spawn(move || self.help(place)).is_err() {
                break;
            }
            calls.hired |= 1 << place;
        }
        calls.count += 1;
        let number = calls.count;
        calls.active[slot] = Some(Call { number, first, end });
        self.loans[slot].open.0.store(number, Ordering::Release);
        self.called.notify_all();
        Some(Reservation {
            lender: PhantomData,
            slot,
            first,
            helpers,
        })
    }

    fn help(&self, place: usize) {
        let mut policy = crate::sim::frame_threads::FrameThread::default();
        let mut answered = 0;
        loop {
            let mut calls = lock(&self.calls);
            let loan = loop {
                if let Some((loan, number)) =
                    calls
                        .active
                        .iter()
                        .zip(&self.loans)
                        .find_map(|(call, loan)| {
                            let call = call.as_ref()?;
                            (call.number != answered && (call.first..call.end).contains(&place))
                                .then_some((loan, call.number))
                        })
                {
                    answered = number;
                    break loan;
                }
                calls = self
                    .called
                    .wait(calls)
                    .unwrap_or_else(PoisonError::into_inner);
            };
            drop(calls);
            policy.starting();
            let mut looks = 0;
            while loan.open.0.load(Ordering::Acquire) == answered {
                if let Some(share) = loan.take(place + 1) {
                    loan.run(share);
                    loan.done.0.fetch_add(1, Ordering::Release);
                    looks = 0;
                } else {
                    wait(&mut looks);
                }
            }
        }
    }
}

impl Loan {
    const fn idle() -> Self {
        Self {
            shares: Alone(AtomicU64::new(0)),
            done: Alone(AtomicU32::new(0)),
            work: UnsafeCell::new(None),
            failed: AtomicBool::new(false),
            panics: Mutex::new(Vec::new()),
            open: Alone(AtomicU64::new(0)),
        }
    }

    /// Take a share that nobody has taken.
    fn take(&self, hand: usize) -> Option<usize> {
        let mut shares = self.shares.0.load(Ordering::Relaxed);
        loop {
            let first = shares >> (2 * SHARE_BITS + HAND_BITS);
            let end = (shares >> (2 * SHARE_BITS)) & HAND_MASK;
            let count = (shares >> SHARE_BITS) & SHARE_MASK;
            let taken = shares & SHARE_MASK;
            if (hand != 0 && !(first < hand as u64 && hand as u64 <= end)) || taken >= count {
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
        let work = unsafe { *self.work.get() }.expect("a taken share has work");
        let ran = catch_unwind(AssertUnwindSafe(|| (work.run)(work.lent, share)));
        if let Err(panic) = ran {
            // Even dropping a second panic payload may unwind. Keep every
            // payload until nobody can still be using the caller's stack.
            lock(&self.panics).push(panic);
            self.failed.store(true, Ordering::Relaxed);
        }
    }

    /// Lend out some work, and return when all of it is done. Only for the thread that has taken this
    /// pool, which holds the one [`Reservation`] that leads here.
    fn share<F: Fn(usize) + Sync>(&self, shares: usize, first: usize, helpers: usize, run: &F) {
        fn run_share<F: Fn(usize)>(lent: NonNull<()>, share: usize) {
            // SAFETY: `lent` is the `run` of `Loan::share`, which returns after the last share.
            #[expect(unsafe_code, reason = "find the lent work again")]
            let run = unsafe { lent.cast::<F>().as_ref() };
            run(share);
        }
        if shares as u64 > SHARE_MASK {
            (0..shares).for_each(run);
            return;
        }
        let count = u32::try_from(shares).expect("26 bits fit u32");
        let offer = ((first as u64) << (2 * SHARE_BITS + HAND_BITS))
            | (((first + helpers) as u64) << (2 * SHARE_BITS))
            | (u64::from(count) << SHARE_BITS);
        let work = Work {
            lent: NonNull::from(run).cast(),
            run: run_share::<F>,
        };
        // SAFETY: only this thread lends work, and all it lent before is done, so nobody reads.
        #[expect(unsafe_code, reason = "lend work to the helpers")]
        unsafe {
            *self.work.get() = Some(work);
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
        // SAFETY: every share was taken. The caller has returned from its shares and
        // the acquire above joined each helper. Only the caller can offer the next work.
        // Release the borrow before handing a possible panic back to the caller.
        #[expect(unsafe_code, reason = "clear the joined loan before unwinding")]
        unsafe {
            *self.work.get() = None;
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

#[cfg(test)]
mod tests;
