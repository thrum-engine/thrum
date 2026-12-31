use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicU32, Ordering},
};

use crate::sim::{CrewPolicy, CrewSide, Executor};

/// Tests that assert a particular assignment run one at a time even under
/// the parallel unit-test harness. Calls inside one test remain concurrent.
pub(in crate::sim) fn reserve() -> std::sync::MutexGuard<'static, ()> {
    static TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TEST.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn crews() -> impl Iterator<Item = Executor> {
    let hands = [1, 2, 4, 10].map(Executor::of);
    hands.into_iter().chain([1, 2].map(Executor::shuffled))
}

#[test]
fn every_share_is_run_once_whoever_is_at_hand() {
    let _reservation = reserve();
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
    let _reservation = reserve();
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
    let _reservation = reserve();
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
    let _reservation = reserve();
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
    let _reservation = reserve();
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

    let _reservation = reserve();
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn two_worlds_borrow_disjoint_hands_without_starving_either_caller() {
    let _reservation = reserve();
    // Keep the first loan open until the second world returns.
    let world = |side| {
        Executor::for_world(CrewPolicy::Interactive {
            performance_cores: 10,
            beside: Some(side),
        })
    };
    let first = world(CrewSide::First);
    let second = world(CrewSide::Second);
    first.with_crew(|crew| {
        assert_eq!(crew.hands(), 5);
        std::thread::scope(|scope| {
            let other = scope.spawn(|| second.with_crew(super::Crew::hands));
            assert_eq!(other.join().unwrap(), 5);
        });
    });
}

#[test]
fn shuffled_candidate_jobs_take_the_selected_order() {
    let _reservation = reserve();
    let order = std::sync::Mutex::new(Vec::new());
    let mut jobs: Vec<_> = (0..256).collect();
    Executor::shuffled(9).for_each_mut(&mut jobs, |value| {
        order.lock().unwrap().push(*value);
    });
    let mut visited = order.into_inner().unwrap();
    assert!(!visited.is_sorted());
    visited.sort_unstable();
    assert_eq!(visited, jobs);
}

#[test]
fn the_host_reserves_two_performance_cores_even_on_a_phone() {
    let _reservation = reserve();
    for cores in [0, 1, 2, 3, 5, 6, 9, 10, 12, 63, 64, 128, usize::MAX] {
        let policy = |beside| CrewPolicy::Interactive {
            performance_cores: cores,
            beside,
        };
        let all = policy(None);
        let first = policy(Some(CrewSide::First));
        let second = policy(Some(CrewSide::Second));
        assert_eq!(all.helpers(), cores.saturating_sub(2).min(63));
        assert_eq!(first.helpers() + second.helpers(), all.helpers());
        assert_eq!(first.helpers(), second.share().0);
        assert!(first.helpers().abs_diff(second.helpers()) <= 1);
    }
    assert_eq!(CrewPolicy::Serial.helpers(), 0);
}

#[test]
fn borrowed_chunks_keep_the_last_partial_share_in_every_order() {
    let _reservation = reserve();
    for width in [1, 32, 33, 65, 256] {
        let mut rows = vec![0; width * 3 - 1];
        for executor in crews() {
            rows.fill(0);
            let jobs = rows.chunks_mut(3).enumerate();
            executor.chunks(width, jobs, |(at, part)| part.fill(*at + 1));
            assert!(rows.iter().enumerate().all(|(at, &row)| row == at / 3 + 1));
        }
    }
}

#[test]
fn query_groups_cover_each_row_once_without_an_empty_tail() {
    let _guard = reserve();
    for executor in crews() {
        for size in [0, 1, 63, 64, 65, 127, 128, 129, 513] {
            let mut rows = vec![0_u8; size];
            executor.for_each_query_chunk(&mut rows, |part| {
                assert_ne!(part, []);
                for row in part {
                    *row += 1;
                }
            });
            assert_eq!(rows, vec![1_u8; size]);
        }
    }
}
