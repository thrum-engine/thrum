//! What a rule says, and to whom.

use crate::prelude::*;

#[test]
fn a_rule_says_things_and_nobody_is_flooded() {
    #[expect(clippy::needless_pass_by_value, reason = "a rule owns its parameters")]
    fn speak(everybody: Query<'_, Entity>) {
        for one in &everybody {
            log!(one, "is number {one}");
        }
        for _ in 0..100 {
            log!("again");
        }
    }
    let scene = |scene: &mut Scene| {
        scene.on_enter(|mut entities: Entities<'_>| {
            for _ in 0..3 {
                entities.spawn(());
            }
        });
        scene.rules(speak);
    };
    let mut game = Game::new("Talk").scene(scene).test().unwrap();
    let ((), said) = super::said::kept(|| {
        game.step().unwrap();
        super::said::quietly(|| game.step().unwrap());
    });
    assert_eq!(said.len(), 3 + 24 + 1);
    let second = &said[1];
    assert_eq!(second.entity.as_deref(), Some("2"));
    assert_eq!(
        (second.text.as_str(), second.tick),
        ("is number 2", Some(1))
    );
    assert!(second.at.as_deref().unwrap().starts_with(file!()));
    assert!(second.rule.as_deref().unwrap().ends_with("::speak"));
    assert_eq!((said[27].text.as_str(), said[27].more), ("", 76));
}

/// The pool resumes a worker payload on the owning rule's thread. Force
/// the other rule's worker to fail in between, without a clock or sleeps.
#[cfg(all(not(target_arch = "wasm32"), panic = "unwind"))]
#[test]
fn two_rules_with_the_same_worker_panic_keep_their_own_entities() {
    fn fail(entity: Entity, then: impl FnOnce()) {
        super::lend(|lent| {
            let payload = std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        lent.batch(|| {
                            let mut hand = super::hand();
                            hand.hold(Some(entity));
                            panic!("a shared fault")
                        });
                    })
                    .join()
                    .unwrap_err()
            });
            then();
            std::panic::resume_unwind(payload);
        });
    }

    let (a_ready, a) = std::sync::mpsc::channel();
    let (b_ready, b) = std::sync::mpsc::channel();
    let first = std::thread::spawn(move || {
        let error = super::run(super::At::rule("first", 7), || {
            fail(Entity(11), || {
                a_ready.send(()).unwrap();
                b.recv().unwrap();
            });
        })
        .unwrap_err();
        error.fault().unwrap().hands.clone()
    });
    a.recv().unwrap();
    let mut hands = Vec::new();
    let second = super::run(super::At::rule("second", 9), || {
        fail(Entity(22), || {
            b_ready.send(()).unwrap();
            hands = first.join().unwrap();
        });
    })
    .unwrap_err();
    assert_eq!(hands, [Entity(11).to_string()], "the first rule's entity");
    assert_eq!(
        second.fault().unwrap().hands,
        [Entity(22).to_string()],
        "the second rule's entity"
    );
}

#[cfg(all(not(target_arch = "wasm32"), panic = "unwind"))]
#[test]
fn the_worker_returns_its_context_and_the_rule_receives_the_original_payload() {
    use std::panic::{AssertUnwindSafe, catch_unwind, panic_any, resume_unwind};
    super::run(super::At::rule("typed", 12), || {
        let own = super::here();
        let err = catch_unwind(AssertUnwindSafe(|| {
            super::lend(|lent| {
                let payload = std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            let before = super::here();
                            lent.batch(|| assert_eq!(super::here(), own));
                            assert_eq!(super::here(), before);
                            let payload = catch_unwind(AssertUnwindSafe(|| {
                                lent.batch(|| panic_any(73_u32));
                            }))
                            .unwrap_err();
                            assert_eq!(super::here(), before);
                            payload
                        })
                        .join()
                        .unwrap()
                });
                resume_unwind(payload);
            });
        }))
        .unwrap_err();
        assert_eq!(err.downcast_ref::<u32>(), Some(&73));
        assert_eq!(super::here(), own);
    })
    .unwrap();
}

#[test]
fn the_same_warning_in_two_games_is_heard_once_in_each() {
    use std::{
        fmt,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };
    struct Warning(Arc<AtomicUsize>);
    impl fmt::Display for Warning {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fetch_add(1, Ordering::Relaxed);
            out.write_str("gone")
        }
    }
    let heard = Arc::new(AtomicUsize::new(0));
    let game = || {
        let warning = Warning(Arc::clone(&heard));
        Game::new("Warning")
            .scene(move |scene: &mut Scene| {
                let warning = Warning(Arc::clone(&warning.0));
                scene.rules(move || super::said::once(Entity(43), format_args!("{warning}")));
            })
            .test()
            .unwrap()
    };
    let (mut first, mut second) = (game(), game());
    first.step().unwrap();
    second.step().unwrap();
    first.step().unwrap();
    second.step().unwrap();
    assert_eq!(heard.load(Ordering::Relaxed), 2);
}

#[test]
fn a_nested_invocation_leaves_the_outer_refusal_in_hand() {
    let outer = super::At::rule("outer", 15);
    let error = super::run(outer, || {
        let mut hand = super::hand();
        hand.hold(Some(Entity(77)));
        let error = Error::invalid("outer", "refused");
        super::run(super::At::rule("inner", 2), || ()).unwrap();
        drop(hand);
        error.failed(outer)
    })
    .unwrap();
    assert_eq!(error.fault().unwrap().hands, [Entity(77).to_string()]);
}

#[cfg(panic = "unwind")]
#[test]
fn a_nested_sketch_can_listen_to_another_game() {
    use super::seen::{self, Seen};
    use std::sync::Arc;
    let (first, second) = (Arc::new(Seen::default()), Arc::new(Seen::default()));
    {
        let _outer = first.listen();
        super::run(super::At::rule("first", 3), || {
            seen::sketched(|| {
                let _inner = second.listen();
                super::run(super::At::rule("second", 9), || {
                    sketch::point([0.0, 0.0], "inside");
                })
                .unwrap();
                ([1.0, 1.0].into(), sketch::Form::Point, "outside".into())
            });
        })
        .unwrap();
    }
    assert_eq!(first.left(3)[0].sketches[0].1.name, "outside");
    assert_eq!(second.left(9)[0].sketches[0].1.name, "inside");
    assert!(!seen::listens());
}

#[cfg(all(not(target_arch = "wasm32"), panic = "unwind"))]
#[test]
fn nested_and_parallel_attempts_report_only_their_own_panics() {
    fn check(message: &str, line: u32, report: (String, Option<String>)) {
        assert_eq!(report.0, message);
        assert!(
            report
                .1
                .unwrap()
                .starts_with(&format!("{}:{line}:", file!()))
        );
    }
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            let report = super::attempt(false, || {
                let line = line!() + 1;
                let inner = super::attempt(true, || panic!("caught inside")).unwrap_err();
                check("caught inside", line, inner);
                barrier.wait();
                let line = line!() + 1;
                let own = super::attempt(false, || panic!("same words")).unwrap_err();
                check("same words", line, own);
                panic!("outside")
            });
            assert_eq!(report.unwrap_err().0, "outside");
        });
        barrier.wait();
        let line = line!() + 1;
        let other = super::attempt(false, || panic!("same words")).unwrap_err();
        check("same words", line, other);
        first.join().unwrap();
    });
    let accepted = super::attempt(false, || {
        let _ignored = std::panic::catch_unwind(|| panic!("the game handled this"));
        Error::invalid("game", "refused")
    })
    .unwrap();
    assert_eq!(accepted.code(), "T0401");
    assert_eq!(super::here(), (None, 0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn worker_batches_share_only_the_call_budget_and_its_audience() {
    let seen = super::seen::Seen::default();
    let _capture = seen.listen();
    let ((), lines) = super::said::kept(|| {
        super::run(super::At::rule("together", 18), || {
            super::lend(|loan| {
                std::thread::scope(|scope| {
                    for _ in 0..2 {
                        scope.spawn(|| {
                            loan.batch(|| {
                                for _ in 0..20 {
                                    super::said::said(None, format_args!("same place"));
                                }
                                sketch::point([1.0, 2.0], "a worker");
                            });
                        });
                    }
                });
            });
        })
        .unwrap();
    });
    assert_eq!(lines.len(), 25);
    assert_eq!(lines[24].more, 16);
    assert!(
        lines
            .iter()
            .all(|line| line.tick == Some(18) && line.rule.as_deref() == Some("together"))
    );
    assert_eq!(seen.left(18)[0].sketches.len(), 2);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn each_game_publishes_to_its_own_watch_file() {
    use thrum_link::pulse::Busy;
    let folder = thrum_test_support::Scratch::new("two-watches");
    let a = folder.join("a");
    let b = folder.join("b");
    let game = |own: std::path::PathBuf, other: std::path::PathBuf| {
        let file = own.clone();
        Game::new("Watched")
            .scene(move |scene: &mut Scene| {
                let own = own.clone();
                let other = other.clone();
                scene.rules(move || {
                    let busy = Busy::read(&std::fs::read(&own).unwrap()).unwrap();
                    assert!(busy.tick > 0);
                    assert!(Busy::read(&std::fs::read(&other).unwrap()).is_none());
                });
            })
            .__watched_in(&file)
            .test()
            .unwrap()
    };
    let mut first = game(a.clone(), b.clone());
    let mut second = game(b.clone(), a.clone());
    first.step().unwrap();
    second.step().unwrap();
    first.step().unwrap();
    for file in [a, b] {
        assert!(Busy::read(&std::fs::read(file).unwrap()).is_none());
    }
}

#[test]
fn formatting_a_line_can_log_a_nested_line() {
    struct Label;
    impl std::fmt::Display for Label {
        fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            super::said::said(None, format_args!("inner"));
            out.write_str("outer")
        }
    }
    let ((), lines) = super::said::kept(|| super::said::said(None, format_args!("{Label}")));
    assert_eq!(
        lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["inner", "outer"]
    );
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[test]
fn the_host_watches_the_build_and_the_replacement_uses_the_same_pulse() {
    use thrum_link::pulse::Busy;
    let folder = thrum_test_support::Scratch::new("reload-watch");
    let file = folder.join("pulse");
    let host = super::Diagnostics::default();
    host.beat(&file);
    let next = super::Diagnostics::default();
    let busy = || Busy::read(&std::fs::read(&file).unwrap()).is_some();
    let call = || super::invoke(&next, super::At::making(), || Ok(busy())).unwrap();
    {
        let _loading = host.loading();
        assert!(call());
        assert!(!busy());
    }
    assert!(!call());
    next.follow(&host);
    drop(host);
    assert!(call());
    assert!(!busy());
}

#[cfg(not(target_arch = "wasm32"))]
#[global_allocator]
static COUNT: thrum_test_support::CountingAllocator = thrum_test_support::CountingAllocator;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn warmed_diagnostic_scopes_and_serial_shares_allocate_nothing() {
    let owner = super::Diagnostics::default();
    let seen = super::seen::Seen::default();
    let run = || {
        let _session = owner.scope();
        let _listener = seen.listen();
        super::attempt(true, || {
            super::invoke(&owner, super::At::rule("tick", 9), || {
                super::lend(|loan| loan.batch(|| assert_eq!(super::here().0.unwrap().tick, 9)));
                Ok(())
            })
            .unwrap();
        })
        .unwrap();
        assert_eq!(super::here().0, None);
    };
    run();
    let ((), work) = thrum_test_support::allocations::count(|| {
        for _ in 0..1_024 {
            run();
        }
    });
    assert_eq!(work.count, 0, "{work:?}");
}

#[cfg(panic = "unwind")]
#[test]
fn tracing_reaches_the_callers_subscriber_and_returns_to_it_after_unwind() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tracing_core::{Dispatch, Event, Metadata, Subscriber, dispatcher, span};

    struct Host(Arc<AtomicUsize>);
    impl Subscriber for Host {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, _: &Event<'_>) {}
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let exits = Arc::new(AtomicUsize::new(0));
    let host = Dispatch::new(Host(Arc::clone(&exits)));
    dispatcher::with_default(&host, || {
        let outcome = super::run(super::At::rule("outer", 1), || {
            super::said::quietly(|| {
                dispatcher::get_default(|listener| listener.exit(&span::Id::from_u64(1)));
                panic!("leave the listener")
            });
        });
        assert!(outcome.is_err());
        assert_eq!(exits.load(Ordering::Relaxed), 1);
        assert!(dispatcher::get_default(|listener| listener
            .downcast_ref::<Host>()
            .is_some()));
    });
}
