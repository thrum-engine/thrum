//! The scheduling class of the threads a picture waits for.
//!
//! macOS starts a thread at the class compilers run at, and when every core is wanted it
//! lowers such a thread's priority the longer it runs. A costly frame then waits behind a
//! build: 8 ms of work was done 194 ms after it was due at the 95th percentile, against
//! 10 ms at the class macOS gives the main thread. So the render thread, the world thread
//! and the query workers ask for that class while somebody can see the window.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::offscreen::thread_policy::{INTERACTIVE, class, set_class};

/// Workers may serve more than one visible window in this process.
static VISIBLE: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub(super) struct Visibility(bool);

impl Visibility {
    pub(super) fn on_show(&mut self, shown: bool) {
        if self.0 != shown {
            self.0 = shown;
            if shown {
                VISIBLE.fetch_add(1, Ordering::Relaxed);
            } else {
                VISIBLE.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for Visibility {
    fn drop(&mut self) {
        self.on_show(false);
    }
}

pub(super) fn install() {
    thrum_core::sim::before_frame_work(|| {
        let mut before = None;
        Box::new(move || follow(&mut before))
    });
}

/// Raise or lower the calling thread if the window's choice changed since it last looked.
#[expect(
    clippy::print_stderr,
    reason = "a slower window than the player should have is worth one line in the terminal"
)]
fn follow(before: &mut Option<u32>) {
    let wanted = match (VISIBLE.load(Ordering::Relaxed) != 0, *before) {
        (true, None) => {
            // Remembered even when macOS refuses, so a refused thread asks once.
            *before = Some(class());
            INTERACTIVE
        }
        (false, Some(previous)) => {
            *before = None;
            previous
        }
        _ => return,
    };
    if let Err(error) = set_class(wanted) {
        eprintln!("a frame thread kept its scheduling class: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_thread_is_raised_while_the_window_is_on_show() {
        std::thread::spawn(|| {
            install();
            let mut worker = thrum_core::sim::FrameThread::default();
            let mut first = Visibility::default();
            let mut second = Visibility::default();
            let started = class();
            worker.starting();
            assert_eq!(class(), started, "nothing is on show yet");
            first.on_show(true);
            first.on_show(true);
            second.on_show(true);
            worker.starting();
            assert_eq!(class(), INTERACTIVE);
            first.on_show(false);
            worker.starting();
            assert_eq!(class(), INTERACTIVE, "the second window is still visible");
            drop(second);
            assert_eq!(
                class(),
                INTERACTIVE,
                "only the thread itself changes its class"
            );
            worker.starting();
            assert_eq!(class(), started);
        })
        .join()
        .expect("frame thread");
    }
}
