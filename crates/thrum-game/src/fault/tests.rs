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
