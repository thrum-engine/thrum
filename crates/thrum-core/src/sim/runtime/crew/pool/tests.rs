use super::{Loan, Work};
use crate::sim::{CrewPolicy, CrewSide, Executor, runtime::crew::tests::reserve};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
};

fn joined(fail: bool) {
    // An exclusively held loan lets the test inspect the slot without another unsafe read.
    let mut loan = Loan::idle();
    let count = AtomicUsize::new(0);
    for first in [0, 4] {
        let run = |index| {
            count.fetch_add(1, Ordering::Relaxed);
            assert!(!fail || index != 2, "share failed");
        };
        let result = catch_unwind(AssertUnwindSafe(|| loan.share(8, first, 4, &run)));
        assert_eq!(result.is_err(), fail);
        assert_eq!(count.swap(0, Ordering::Relaxed), 8);
        assert_eq!(loan.take(0), None);
        assert_eq!(loan.take(first + 1), None);
        assert!(!*loan.failed.get_mut());
        assert!(loan.panics.get_mut().unwrap().is_empty());
        assert!(
            loan.work.get_mut().is_none(),
            "a closed loan retained the caller"
        );
    }
}

#[test]
fn a_finished_loan_keeps_no_work() {
    assert_eq!(size_of::<Work>(), size_of::<Option<Work>>());
    joined(false);
}

#[test]
fn a_failed_loan_keeps_no_work() {
    joined(true);
}

#[test]
fn both_lanes_release_every_failed_query_and_accept_a_new_one() {
    let _reservation = reserve();
    let together = Barrier::new(2);
    let play = |side, mark| {
        let executor = Executor::for_world(CrewPolicy::Interactive {
            performance_cores: 10,
            beside: Some(side),
        });
        let mut rows = [0; 320];
        let calls = AtomicUsize::new(0);
        let token = Arc::new(side);
        let weak = Arc::downgrade(&token);
        let failure = catch_unwind(AssertUnwindSafe(|| {
            executor.for_each_query_chunk(&mut rows, |_| {
                if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                    together.wait();
                }
                std::panic::panic_any(Arc::clone(&token));
            });
        }))
        .unwrap_err();
        let original = failure.downcast::<Arc<CrewSide>>().unwrap();
        assert!(Arc::ptr_eq(&original, &token));
        assert_eq!(calls.swap(0, Ordering::Relaxed), 5);
        drop(original);
        drop(token);
        assert!(weak.upgrade().is_none());
        executor.for_each_query_chunk(&mut rows, |part| {
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                together.wait();
            }
            part.fill(mark);
        });
        assert_eq!(calls.load(Ordering::Relaxed), 5);
        assert_eq!(rows, [mark; 320]);
    };
    std::thread::scope(|scope| {
        let second = scope.spawn(|| play(CrewSide::Second, 37));
        play(CrewSide::First, 11);
        second.join().unwrap();
    });
}
