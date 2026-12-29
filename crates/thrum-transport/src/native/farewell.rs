//! Process exit wakes the I/O workers even when no destructor runs. Each worker
//! closes its own endpoint on its runtime. Only the signal and count are shared.

use std::{
    sync::{
        Condvar, Mutex, Once, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

/// Bound the entire goodbye, including any packet sent again to a peer that missed the close.
const LONGEST: Duration = Duration::from_millis(300);
static QUITTING: AtomicBool = AtomicBool::new(false);
static QUIT: Notify = Notify::const_new();
static WORKERS: AtomicUsize = AtomicUsize::new(0);
static GATE: Mutex<()> = Mutex::new(());
static DONE: Condvar = Condvar::new();

/// Count this worker from before spawn through the last close, including startup failure.
pub(super) struct Worker(());

pub(super) fn starting() -> Option<Worker> {
    static WAIT: Once = Once::new();
    WAIT.call_once(wait_at_exit);
    let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
    if QUITTING.load(Ordering::Acquire) {
        return None;
    }
    WORKERS.fetch_add(1, Ordering::Relaxed);
    Some(Worker(()))
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
        if WORKERS.fetch_sub(1, Ordering::Relaxed) == 1 {
            DONE.notify_all();
        }
    }
}

/// Keep the close operation in the worker's own future. Subscribe before checking
/// the flag so an exit racing runtime startup cannot be missed.
pub(super) async fn on_exit<T>(work: impl Future<Output = T>, close: impl FnOnce()) -> T {
    let signal = QUIT.notified();
    tokio::pin!(signal, work);
    signal.as_mut().enable();
    if !QUITTING.load(Ordering::Acquire) {
        tokio::select! {
            result = &mut work => return result,
            () = &mut signal => {}
        }
    }
    close();
    work.await
}

#[expect(
    unsafe_code,
    reason = "C's exit is the one hook every way of quitting runs"
)]
fn wait_at_exit() {
    unsafe extern "C" {
        fn atexit(callback: extern "C" fn()) -> i32;
    }
    // SAFETY: `finish_all` is a plain function with C's calling convention that unwinds nowhere: a poisoned lock
    // is taken as it is. If C has no room for it, peers find out at their idle timeout.
    let _refused = unsafe { atexit(finish_all) };
}

extern "C" fn finish_all() {
    let gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
    QUITTING.store(true, Ordering::Release);
    QUIT.notify_waiters();
    drop(DONE.wait_timeout_while(gate, LONGEST, |()| WORKERS.load(Ordering::Relaxed) != 0));
}
