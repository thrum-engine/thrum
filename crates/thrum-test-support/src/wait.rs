//! Wait for a condition a test cannot block on, with a deadline.

use std::time::{Duration, Instant};

/// How long [`until`] sleeps between attempts.
pub const INTERVAL: Duration = Duration::from_millis(1);

/// Call `attempt` until it returns a value, sleeping [`INTERVAL`] between calls, and fail the test once `limit`
/// has passed. `what` names the awaited event in the failure.
///
/// The last attempt runs after the deadline, so a value that arrived while the thread slept is still taken.
///
/// # Panics
/// Fails with `what` when no attempt returned a value within `limit`.
pub fn until<T>(what: &str, limit: Duration, mut attempt: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + limit;
    loop {
        let expired = Instant::now() >= deadline;
        if let Some(value) = attempt() {
            return value;
        }
        assert!(!expired, "{what}: not reached within {limit:?}");
        std::thread::sleep(INTERVAL);
    }
}

/// Wait on an absolute deadline, running `retry` between unsuccessful attempts.
/// Use this for a budget shared by multiple waits, or when retrying must drive
/// the producer, yield a thread or retain a specific polling interval.
///
/// An available result always wins. The clock is checked after a miss and
/// before each retry, so an expired deadline never starts another retry.
///
/// # Panics
/// Fails with `what` if a miss reaches the deadline.
pub fn until_at<T>(
    what: impl std::fmt::Display,
    deadline: Instant,
    retry: impl FnMut(),
    mut attempt: impl FnMut() -> Option<T>,
) -> T {
    observe(deadline, retry, || attempt().ok_or(())).unwrap_or_else(|()| panic!("{what}"))
}

/// Like [`until_at`], but a miss carries a diagnostic, such as the last frame
/// report. A miss is dropped before retrying so a sample cannot keep a lock.
///
/// # Errors
/// Returns the last observation if the deadline expires without a result.
pub fn observe<T, E>(
    deadline: Instant,
    mut retry: impl FnMut(),
    mut attempt: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(last) if Instant::now() >= deadline => return Err(last),
            Err(_) => {}
        }
        retry();
    }
}

/// Drive one operation at a time until it reports a value. Check the deadline
/// *before* each operation, including the first. Use this when an attempt
/// submits work that must never start on an expired budget.
///
/// # Panics
/// Fails with `what` if a new operation would start at or beyond the deadline.
pub fn drive_until<T>(
    what: impl std::fmt::Display,
    deadline: Instant,
    mut drive: impl FnMut() -> Option<T>,
) -> T {
    loop {
        assert!(Instant::now() < deadline, "{what}");
        if let Some(value) = drive() {
            return value;
        }
    }
}

/// Wait without blocking the event loop that delivers the result. The caller
/// supplies its monotonic clock and a timer to await between misses. As with
/// [`until_at`], a result delivered during the last suspension is still taken.
///
/// # Panics
/// Fails with `what` if a miss reaches the absolute deadline.
pub async fn until_async<T, I: Ord, F: Future<Output = ()>>(
    what: &str,
    deadline: I,
    now: impl Fn() -> I,
    mut pause: impl FnMut() -> F,
    mut attempt: impl FnMut() -> Option<T>,
) -> T {
    loop {
        if let Some(value) = attempt() {
            return value;
        }
        assert!(now() < deadline, "{what}");
        pause().await;
    }
}
