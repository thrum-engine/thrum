use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicU32, Ordering},
};

use crate::sim::Executor;

fn crews() -> impl Iterator<Item = Executor> {
    let hands = [1, 2, 4, 10].map(Executor::of);
    hands.into_iter().chain([1, 2].map(Executor::shuffled))
}

#[test]
fn every_share_is_run_once_whoever_is_at_hand() {
    for executor in crews() {
        executor.with_crew(|crew| {
            for shares in (0..200).chain([5_000]) {
                let ran: Vec<_> = (0..shares).map(|_| AtomicU32::new(0)).collect();
                crew.share(shares, |share| {
                    ran[share].fetch_add(1, Ordering::Relaxed);
                });
                assert!(ran.iter().all(|ran| ran.load(Ordering::Relaxed) == 1));
            }
        });
    }
}

#[test]
fn each_share_has_items_of_its_own() {
    for executor in crews() {
        executor.with_crew(|crew| {
            for (count, most) in [(0, 3), (1, 3), (1_000, 7), (1_000, 2_000)] {
                let mut items = vec![0; count];
                crew.each_mut(&mut items, most, |first, items| {
                    assert!(items.len() <= most);
                    for (at, item) in (first..).zip(items) {
                        *item += at + 1;
                    }
                });
                assert!(items.iter().enumerate().all(|(at, &item)| item == at + 1));
            }
        });
    }
}

#[test]
fn a_share_that_panics_stops_whoever_asked_and_nobody_else() {
    for executor in crews() {
        executor.with_crew(|crew| {
            let ran = AtomicU32::new(0);
            let shares = |share| {
                assert!(share != 30, "share thirty");
                ran.fetch_add(1, Ordering::Relaxed);
            };
            let stopped = catch_unwind(AssertUnwindSafe(|| crew.share(100, shares)));
            assert!(stopped.is_err());
            // The next work is not touched by it.
            ran.store(0, Ordering::Relaxed);
            crew.share(100, |_| {
                ran.fetch_add(1, Ordering::Relaxed);
            });
            assert_eq!(ran.load(Ordering::Relaxed), 100);
        });
    }
}

#[test]
fn a_crew_within_a_crew_works_alone() {
    let ran = AtomicU32::new(0);
    Executor::of(4).with_crew(|crew| {
        crew.share(20, |_| {
            Executor::of(4).with_crew(|crew| {
                assert_eq!(crew.hands(), 1);
                crew.share(5, |_| {
                    ran.fetch_add(1, Ordering::Relaxed);
                });
            });
        });
    });
    assert_eq!(ran.load(Ordering::Relaxed), 100);
}

#[test]
fn a_shuffled_crew_takes_shares_in_another_order_each_time() {
    Executor::shuffled(3).with_crew(|crew| {
        let orders = [0, 1].map(|_| {
            let order = std::sync::Mutex::new(Vec::new());
            crew.share(50, |share| order.lock().expect("one thread").push(share));
            order.into_inner().expect("one thread")
        });
        assert_ne!(orders[0], orders[1]);
        assert!(!orders[0].is_sorted());
    });
}

#[test]
fn secondary_panic_payloads_cannot_abort_a_join() {
    struct Fault;
    impl Drop for Fault {
        fn drop(&mut self) {
            panic!("payload dropped");
        }
    }

    Executor::of(3).with_crew(|crew| {
        let finished = AtomicU32::new(0);
        let result = catch_unwind(AssertUnwindSafe(|| {
            crew.share(8, |share| {
                finished.fetch_add(1, Ordering::Relaxed);
                if share < 2 {
                    std::panic::panic_any(Fault);
                }
            });
        }));
        let original = result.expect_err("the original fault reaches the caller");
        assert!(original.is::<Fault>());
        assert!(catch_unwind(AssertUnwindSafe(|| drop(original))).is_err());
        if crew.hands() > 1 {
            assert_eq!(finished.load(Ordering::Relaxed), 8);
        }
        finished.store(0, Ordering::Relaxed);
        crew.share(2, |_| {
            finished.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(finished.load(Ordering::Relaxed), 2);
    });
}
