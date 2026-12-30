use crate::{RulesModule, prelude::*};

#[derive(Resource, Default)]
struct Count(u32);

fn counter() -> crate::NewGame {
    Game::new("Receipts")
        .add(RulesModule::declared(
            module_path!(),
            "crate::game::recording::tests::command_identity",
            Some("receipts"),
            None,
            (None, None, "thrum", None),
        ))
        .resource(Count::default())
}

#[derive(Command)]
struct Registered;

#[derive(Command)]
struct Unread;

fn earn(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) {
    if commands.read().next().is_some() {
        count.0 += 1;
    }
}

#[cfg(feature = "dev")]
#[test]
fn retrying_a_refused_turn_does_not_repeat_the_recorded_command() -> Result {
    fn pair(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) -> Result {
        let n = commands.read().count();
        if n != 2 {
            return Err(Error::invalid("pair", format!("marks received = {n}")));
        }
        count.0 += 2;
        Ok(())
    }

    let mut original = counter()
        .scene(|scene: &mut Scene| scene.rules(earn))
        .test()?;
    original.start_recording()?;
    assert_eq!(original.send(Registered), Delivery::Queued);
    original.step()?;
    let recording = original.finish_recording().expect("a single mark");

    let mut target = counter()
        .scene(|scene: &mut Scene| scene.rules(pair))
        .carry(recording)?;
    let before = target.digest();
    for attempt in 1..=2 {
        let error = target
            .dev_step(1)
            .expect_err("a lone mark cannot make a pair");
        assert!(
            error.to_string().contains("marks received = 1"),
            "attempt {attempt}: {error}"
        );
        assert_eq!(target.committed_tick(), 0);
        assert_eq!(target.digest(), before);
    }
    // A new command with the same value is a second intent and must count.
    assert_eq!(target.send(Registered), Delivery::Queued);
    target.dev_step(1)?;
    assert_eq!(target.committed_tick(), 1);
    assert_eq!(target.resource::<Count>()?.0, 2);
    Ok(())
}

#[cfg(feature = "dev")]
#[test]
fn a_full_recorded_turn_can_retry_after_the_combined_pause_limit() -> Result {
    use crate::run::input::TickInputs;
    let build = || counter().scene(|scene: &mut Scene| scene.rules(earn));
    for recording in [false, true] {
        for full in [false, true] {
            let mut original = build().test()?;
            original.start_recording()?;
            let count = TickInputs::MAX_PAUSES / 2 - usize::from(!full);
            for _ in 0..count {
                original.pause();
                original.unpause();
            }
            original.step()?;
            let mut target = build().carry(original.finish_recording().expect("a full turn"))?;
            if recording {
                target.start_recording()?;
            }
            assert_eq!(target.send(Registered), Delivery::Queued);
            target.pause();
            target.unpause();
            if full {
                let before = target.digest();
                let error = target
                    .step()
                    .expect_err("the combined pause list is over capacity");
                assert!(error.to_string().contains("pause"), "{error}");
                assert_eq!(target.committed_tick(), 0);
                assert_eq!(target.digest(), before);
            }
            // Refuse the overfull local pause list once. Preserve the recorded turn
            // and the independent command. At capacity there is no refusal.
            target
                .step()
                .unwrap_or_else(|e| panic!("recording={recording}, full={full}: {e}"));
            assert_eq!(target.committed_tick(), 1);
            assert_eq!(target.resource::<Count>()?.0, 1);
            if recording {
                let run = target.finish_recording().expect("a committed turn");
                assert_eq!(run.0.ticks.len(), 1);
                assert_eq!(run.0.ticks[0].input.pauses.len(), TickInputs::MAX_PAUSES);
            }
        }
    }
    Ok(())
}

#[cfg(feature = "dev")]
#[test]
fn retrying_a_turn_keeps_each_recorded_request_once() -> Result {
    fn open(mut offers: Offers<'_, u32>) {
        offers.open(Offer::to(Player::FIRST).choices([11, 12]));
    }
    fn accept(mut offers: Offers<'_, u32>) {
        let _ = offers.accept().count();
    }
    let build = || {
        counter().scene(|scene: &mut Scene| {
            scene.on_enter(open);
            scene.rules((earn, accept));
        })
    };
    let mut original = build().test()?;
    original.start_recording()?;
    original.pause();
    original.unpause();
    let other = original.join()?;
    let hand = original.offer::<u32>(Player::FIRST).expect("a hand");
    original.screen().reply(hand.offer, 12_u32);
    assert_eq!(original.send(Registered), Delivery::Queued);
    original.step()?;
    let mut target = build().carry(original.finish_recording().expect("a single turn"))?;
    target.pause();
    target.unpause();
    assert_eq!(target.send(Registered), Delivery::Queued);
    for attempt in 1..=2 {
        let admission = target.admit_tick()?;
        let inputs = &target.session.controls().inputs;
        assert_eq!(
            (
                inputs.pause.len(),
                inputs.roster.len(),
                inputs.replies.len(),
                inputs.commands.len()
            ),
            (4, 1, 1, 2),
            "attempt {attempt}"
        );
        let refusal = Err(Error::invalid("rule", "refused before commit"));
        let error = target.settle_tick(admission, refusal).expect_err("refused");
        assert!(error.to_string().contains("refused before commit"));
        assert_eq!(target.committed_tick(), 0);
    }
    target.dev_step(1)?;
    assert_eq!(target.committed_tick(), 1);
    assert_eq!(target.players().status(other), PlayerStatus::Here);
    assert!(target.offer::<u32>(Player::FIRST).is_none());
    Ok(())
}

#[cfg(feature = "dev")]
#[test]
fn a_full_recorded_turn_leaves_the_screen_command_for_the_next_tick() -> Result {
    use crate::run::input::TickInputs;
    fn count(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) {
        for _ in commands.read() {
            count.0 += 1;
        }
    }
    let build = || {
        counter().scene(|scene: &mut Scene| {
            scene.rules(count);
            scene.each_frame(|mut outbox: Outbox<'_>| {
                assert_eq!(outbox.send(Registered), Delivery::Queued);
            });
        })
    };
    let limit = TickInputs::MAX_COMMANDS;
    for reserved in [limit - 1, limit] {
        // Build a real turn one accepted batch at a time.
        let mut original = build().test()?;
        let mut written = 0;
        let turn = loop {
            original.start_recording()?;
            for _ in 0..8.min(reserved - written) {
                assert_eq!(original.send(Registered), Delivery::Queued);
                written += 1;
            }
            original.step()?;
            let run = original.finish_recording().expect("a committed turn");
            assert_eq!(run.0.ticks[0].input.commands.len(), written);
            if written == reserved {
                break run;
            }
            original = build().carry(run)?;
        };
        for recording in [false, true] {
            let mut target = build().carry(crate::game::recording::Recording(turn.0.clone()))?;
            if recording {
                target.start_recording()?;
            }
            target.screen().advance(seconds(0.016))?;
            if reserved < limit {
                assert_eq!(target.send(Registered), Delivery::Queued);
            }
            assert_eq!(target.send(Registered), Delivery::Closed);
            target.step()?;
            assert_eq!(target.resource::<Count>()?.0 as usize, limit);
            target.step()?;
            assert_eq!(target.resource::<Count>()?.0 as usize, limit + 1);
            if recording {
                let final_run = target.finish_recording().expect("two committed turns");
                assert_eq!(final_run.0.ticks[0].input.commands.len(), limit);
                assert_eq!(final_run.0.ticks[1].input.commands.len(), 1);
                assert_eq!(build().play_run(final_run)?.digest(), target.digest());
            }
        }
    }
    Ok(())
}

#[test]
fn both_local_senders_require_the_receiving_type() -> Result {
    let game = || {
        counter().scene(|scene: &mut Scene| {
            scene.rules(earn);
            scene.each_frame(|mut outbox: Outbox<'_>| {
                assert_eq!(outbox.send(Unread), Delivery::Closed);
                assert_eq!(outbox.send(Registered), Delivery::Queued);
            });
        })
    };
    let mut live = game().test()?;
    live.start_recording()?;
    assert_eq!(live.send(Unread), Delivery::Closed);
    live.screen().advance(seconds(0.016))?;
    live.step()?;
    assert_eq!(live.resource::<Count>()?.0, 1);
    let tape = live.finish_recording().unwrap();
    let replay = game().play_run(tape)?;
    assert_eq!(live.digest(), replay.digest());
    Ok(())
}

#[test]
fn one_recording_label_cannot_name_two_command_types() {
    let first = {
        #[derive(Command)]
        struct Claim;
        fn earn(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
            if commands.read().next().is_some() {
                count.0 += 1;
            }
        }
        earn
    };
    let second = {
        #[derive(Command)]
        struct Claim;
        fn spend(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
            if commands.read().next().is_some() {
                count.0 += 2;
            }
        }
        spend
    };
    let game = counter().scene(move |scene: &mut Scene| scene.rules((first, second)));
    let Err(error) = game.test() else {
        panic!("both readers shared the same recording label");
    };
    assert!(error.to_string().contains("Claim"), "{error}");
}

#[test]
fn replay_cannot_turn_an_unrelated_command_into_a_claim() -> Result {
    let (rule, label) = {
        #[derive(Command)]
        struct Claim;
        fn earn(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
            if commands.read().next().is_some() {
                count.0 += 1;
            }
        }
        (earn, crate::names::type_name::<Claim>())
    };
    let game = || counter().scene(move |scene: &mut Scene| scene.rules(rule));
    let mut live = game().test()?;
    live.start_recording()?;
    let delivery = {
        #[derive(Command)]
        struct Claim;
        assert_eq!(crate::names::type_name::<Claim>(), label);
        live.send(Claim)
    };
    live.step()?;
    let run = live.finish_recording().unwrap();
    let replay = game().play_run(run)?;
    assert_eq!(live.resource::<Count>()?.0, 0);
    assert_eq!(replay.resource::<Count>()?.0, 0);
    assert_eq!(live.digest(), replay.digest());
    assert_eq!(delivery, Delivery::Closed);
    Ok(())
}

#[test]
fn three_plain_colours_still_travel_but_excess_shader_bytes_are_refused() -> Result {
    #[derive(Command)]
    struct Paint([Material; 3]);

    fn paint(mut commands: Commands<'_, Paint>, mut count: ResMut<'_, Count>) {
        for (_, paint) in commands.read() {
            if paint.0 == [Material::matte(Color::RED); 3] {
                count.0 += 3;
            }
        }
    }

    assert_eq!(Paint::__INPUT_BYTES, 222);
    assert_eq!(Paint::MAX_ENCODED_BYTES, 330);
    let build = || counter().scene(|scene: &mut Scene| scene.rules(paint));
    let mut game = build().test()?;
    game.start_recording()?;
    let full = Material::wood(Color::RED).shaded(ShaderAsset::new("grain"));
    assert_eq!(game.send(Paint([full; 3])), Delivery::Closed);
    assert_eq!(
        game.send(Paint([Material::matte(Color::RED); 3])),
        Delivery::Queued
    );
    game.step()?;
    assert_eq!(game.resource::<Count>()?.0, 3);
    let replay = build().play_run(game.finish_recording().unwrap())?;
    assert_eq!(replay.digest(), game.digest());
    Ok(())
}

#[test]
fn two_command_paths_cannot_share_a_world_image_schema() {
    fn left(scene: &mut Scene) {
        #[derive(Command)]
        struct Pair;
        fn earn(mut commands: Commands<'_, Pair>, mut count: ResMut<'_, Count>) {
            for _ in commands.read() {
                count.0 += 1;
            }
        }
        scene.rules(earn);
    }
    fn right(scene: &mut Scene) {
        #[derive(Command)]
        struct Pair;
        fn spend(mut commands: Commands<'_, Pair>, mut count: ResMut<'_, Count>) {
            for _ in commands.read() {
                count.0 += 10;
            }
        }
        scene.rules(spend);
    }
    // The full names include the function, but the schema includes only the
    // module and declaration. A paused command must survive an image by schema.
    let candidate = counter().scene(|scene: &mut Scene| {
        left(scene);
        right(scene);
    });
    let Err(error) = candidate.test() else {
        panic!("a paused command could reach the other rule on resume");
    };
    let report = error.to_string();
    assert!(
        report.contains("Pair") && report.contains("world image schema"),
        "{report}"
    );
}

#[test]
fn image_readers_distinguish_kinds_and_share_only_the_same_type() -> Result {
    use crate::{
        data::image::{ValueReader, ValueReaders},
        ids::Epoch,
    };
    fn first() -> ValueReader {
        #[derive(Command)]
        struct Choice(u8);
        ValueReader::of::<Choice>()
    }
    fn second() -> ValueReader {
        #[derive(Command)]
        struct Choice(u8);
        ValueReader::of::<Choice>()
    }
    let one = first();
    let two = second();
    assert_ne!(one.id, two.id);
    for epoch in [Epoch::Original, Epoch::Canonical] {
        let repeated = [&one, &one];
        let separate = [&one, &two];
        let good = ValueReaders::compile(epoch, repeated.into_iter(), [&two].into_iter())?;
        let (key, _) = good.offers().next().unwrap();
        assert_eq!(good.offer(key).unwrap().0, two.id);
        for swaps in [separate, [&two, &one]] {
            let Err(reason) = ValueReaders::compile(epoch, std::iter::empty(), swaps.into_iter())
            else {
                panic!("two offers shared a schema");
            };
            assert!(reason.to_string().contains("Offer"), "{reason}");
            assert!(ValueReaders::compile(epoch, swaps.into_iter(), std::iter::empty()).is_err());
        }
    }
    Ok(())
}
