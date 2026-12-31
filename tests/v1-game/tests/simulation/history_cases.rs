use super::*;

#[test]
fn rolling_history_reuses_deltas_and_replays_after_churn() {
    let mut sim = Simulation::new(WorldEpoch(24), config(3)).expect("game");
    let owned = Ownership {
        peer: PeerId(2),
        connection_epoch: 1,
        actor: ActorId(7),
    };
    let mut player = entity(1, 0.0);
    player.ownership = Some(owned);
    let player_handle = sim.seed(player).expect("player");
    let old = sim.seed(entity(2, 1.0)).expect("mover");
    sim.register_peer(owned, player_handle).expect("peer");
    let mut history = sim
        .begin_history(NonZeroUsize::new(4).expect("window"))
        .expect("committed endpoint");
    history
        .step(
            &mut sim,
            &[Command::Despawn(old), Command::Spawn(entity(3, 2.0))],
        )
        .expect("churn");
    let replacement = sim.handle(StableId(3)).expect("replacement");
    let mut frame = InputFrame::new(
        Origin {
            peer: owned.peer,
            connection_epoch: 1,
            sequence: 1,
        },
        owned.actor,
        2,
        [1.0, 0.0, 0.0],
    );
    frame.actions.push(SimAction::Damage(9));
    sim.admit_frame(frame).expect("admitted");
    history.step(&mut sim, &[]).expect("input tick");
    for _ in 0..2 {
        history.step(&mut sim, &[]).expect("moving tick");
    }
    let target = sim.tick();
    assert_eq!(target, 4);
    let at_target = sim.published_page().expect("target endpoint");
    let command = Command::SetVelocity(replacement, Velocity([3.0, 0.0, 0.0]));
    history.step(&mut sim, &[command]).expect("future tick");
    let expected = sim.published_page().expect("future page");
    history.step(&mut sim, &[]).expect("advance window");
    assert_eq!((history.oldest_tick(), history.latest_tick()), (2, 6));
    history
        .rewind(
            &mut sim,
            usize::try_from(history.latest_tick() - target).expect("retained count"),
        )
        .expect("retained endpoint");
    let patched = sim.published_page().expect("rewound endpoint");
    assert!(!patched.is_baseline());
    assert_eq!(patched.id().tick, target);
    let mut original_rows = Vec::new();
    at_target.visit(|handle, id, position, visual| {
        original_rows.push((handle, id, position, visual));
    });
    let mut restored_rows = Vec::new();
    patched.visit(|handle, id, position, visual| {
        restored_rows.push((handle, id, position, visual));
    });
    assert_eq!(restored_rows, original_rows);
    assert_eq!(patched.len(), at_target.len());
    assert_eq!(sim.tick(), 4);
    history.step(&mut sim, &[command]).expect("replayed future");
    let actual = sim.published_page().expect("replayed page");
    assert_eq!(actual.position(replacement), expected.position(replacement));
    assert_eq!(actual.velocity(replacement), expected.velocity(replacement));
    assert_eq!(actual.health(player_handle), expected.health(player_handle));
    assert_eq!(actual.structural_events(), expected.structural_events());
    assert_eq!(history.latest_tick(), 5);
}

#[test]
fn rewind_with_every_page_leased_keeps_authority_live_and_defers_view() {
    let mut sim = Simulation::new(WorldEpoch(31), config(1)).expect("game");
    sim.seed(entity(1, 0.0)).expect("entity");
    let mut history = sim
        .begin_history(NonZeroUsize::new(8).expect("window"))
        .expect("committed endpoint");
    let mut held = vec![sim.published_page().expect("tick zero")];
    for _ in 0..3 {
        history.step(&mut sim, &[]).expect("tick");
        held.push(sim.published_page().expect("held page"));
    }
    let ((), counted) = allocations::count(|| {
        history
            .rewind(
                &mut sim,
                usize::try_from(history.latest_tick() - 1).expect("retained count"),
            )
            .expect("authority rewind");
    });
    assert_eq!(counted.count, 0);
    assert!(!sim.has_current_page());
    assert!(matches!(
        sim.published_page(),
        Err(SimError::PublicationBusy)
    ));
    history.step(&mut sim, &[]).expect("authority advances");
    assert_eq!(sim.tick(), 2);
    drop(held);
    let first = sim.published_page().expect("released page catch-up");
    assert_eq!(first.id().tick, 2);
    assert!(!first.is_baseline());
}

#[test]
fn rolling_history_has_bounded_reused_storage_at_game_scales() {
    for count in [10_000, 100_000] {
        let mut sim = simulation_with_count(count).expect("game fixture");
        let full_bytes = sim.capture().reserved_bytes();
        let mut history = sim
            .begin_history(NonZeroUsize::new(64).expect("window"))
            .expect("committed endpoint");
        for _ in 0..65 {
            history.step(&mut sim, &[]).expect("warm tick");
        }
        let retained_bytes = history.reserved_bytes();
        assert!(retained_bytes < full_bytes * 6);
        let ((), counted) = allocations::count(|| {
            for _ in 0..100 {
                history.step(&mut sim, &[]).expect("steady tick");
            }
        });
        assert_eq!(counted.count, 0);
        let target = history.latest_tick() - 8;
        let ((), counted) = allocations::count(|| {
            history
                .rewind(
                    &mut sim,
                    usize::try_from(history.latest_tick() - target).expect("retained count"),
                )
                .expect("eight retained ticks restore");
        });
        assert_eq!(counted.count, 0);
        assert_eq!(sim.tick(), target);
    }
}

#[test]
fn rolling_history_refuses_a_divergent_same_tick_future() {
    let mut sim = Simulation::new(WorldEpoch(30), config(2)).expect("game");
    let moving = sim.seed(entity(1, 1.0)).expect("moving entity");
    let mut history = sim
        .begin_history(NonZeroUsize::new(4).expect("window"))
        .expect("committed endpoint");
    history.step(&mut sim, &[]).expect("tick one");
    let saved = sim.capture();
    history
        .step(
            &mut sim,
            &[Command::SetVelocity(moving, Velocity([2.0, 0.0, 0.0]))],
        )
        .expect("first future");
    sim.restore(&saved).expect("branch point");
    sim.step(&[Command::SetVelocity(moving, Velocity([3.0, 0.0, 0.0]))])
        .expect("divergent future");
    assert_eq!(sim.tick(), history.latest_tick());
    assert_eq!(history.step(&mut sim, &[]), Err(SimError::InvalidSnapshot));
    assert_eq!(
        history.rewind(
            &mut sim,
            usize::try_from(history.latest_tick() - 1).expect("retained count")
        ),
        Err(SimError::InvalidSnapshot)
    );
    assert_eq!(history.latest_tick(), 2);
}

#[test]
fn leased_pages_drop_publication_but_never_block_authority_or_lose_recovery_baseline() {
    let mut sim = Simulation::new(WorldEpoch(15), config(2)).expect("game");
    let owned = Ownership {
        peer: PeerId(3),
        connection_epoch: 1,
        actor: ActorId(3),
    };
    let mut body = entity(1, 0.0);
    body.ownership = Some(owned);
    let handle = sim.seed(body).expect("body");
    sim.seed(entity(2, 0.0)).expect("second body");
    sim.register_peer(owned, handle).expect("peer");
    let zero = sim.published_page().expect("baseline");
    sim.step(&[]).expect("tick one");
    let one = sim.published_page().expect("tick one page");
    sim.step(&[]).expect("tick two");
    let two = sim.published_page().expect("tick two page");
    sim.step(&[]).expect("tick three");
    let three = sim.published_page().expect("tick three page");
    let input = InputFrame::<SimAction>::new(
        Origin {
            peer: owned.peer,
            connection_epoch: owned.connection_epoch,
            sequence: 1,
        },
        owned.actor,
        4,
        [1.0, 0.0, 0.0],
    );
    sim.admit_frame(input)
        .expect("publication pressure does not block input");
    sim.step(&[])
        .expect("tick four commits without a free page");
    assert_eq!(sim.tick(), 4);
    assert!(!sim.has_current_page());
    assert!(matches!(
        sim.published_page(),
        Err(SimError::PublicationBusy)
    ));
    let second = sim.handle(StableId(2)).expect("second handle");
    sim.step(&[Command::Despawn(second)])
        .expect("churn commits while pages are held");
    sim.step(&[Command::Spawn(entity(3, 0.0))])
        .expect("replacement commits while pages are held");
    assert_eq!(sim.tick(), 6);
    assert_eq!(zero.id().tick, 0);
    assert_eq!(one.id().tick, 1);
    assert_eq!(two.id().tick, 2);
    assert_eq!(three.id().tick, 3);
    drop(zero);
    let recovered = sim.published_page().expect("zero-tick recovery page");
    assert_eq!(sim.tick(), 6, "recovery cannot apply the tick twice");
    assert_eq!(recovered.id().tick, 6);
    assert!(!recovered.is_baseline());
    assert_eq!(recovered.len(), 2);
    assert!(recovered.position(handle).expect("moving body").0[0] > 0.0);
    assert!(recovered.stable_id(second.slot).is_some());
    assert_eq!(recovered.stable_id(second.slot), Some(StableId(3)));
    assert_eq!(recovered.dirty().position().len(), 2);
    assert_eq!(recovered.structural_events().len(), 2);
    drop(one);
    sim.step(&[]).expect("authority continues after release");
    assert_eq!(sim.tick(), 7);
    assert!(!sim.published_page().expect("adjacent page").is_baseline());
    assert_eq!(two.id().tick, 2);
    assert_eq!(three.id().tick, 3);
}

#[test]
fn restore_with_every_old_page_leased_keeps_old_views_and_publishes_a_new_baseline() {
    let mut sim = Simulation::new(WorldEpoch(16), config(2)).expect("game");
    let handle = sim.seed(entity(1, 0.0)).expect("body");
    let old = std::array::from_fn::<_, 4, _>(|index| {
        if index != 0 {
            sim.step(&[Command::SetPosition(
                handle,
                Position([index as f64, 0.0, 0.0]),
            )])
            .expect("next tick");
        }
        sim.published_page().expect("held endpoint")
    });
    let saved = sim.capture();
    sim.step(&[Command::SetPosition(handle, Position([9.0, 0.0, 0.0]))])
        .expect("unpublished future tick");
    sim.restore(&saved).expect("restore with full old ring");
    let current = sim.published_page().expect("new baseline");
    assert!(current.is_baseline());
    assert_eq!(current.id().tick, 3);
    assert_eq!(current.position(handle).expect("restored body").0[0], 3.0);
    for (tick, page) in old.iter().enumerate() {
        assert_eq!(page.id().tick, tick as u64);
        assert_eq!(page.position(handle).expect("old body").0[0], tick as f64);
    }
}

#[test]
fn restore_rebuilds_warm_unleased_pages_from_cold_authority() {
    let mut sim = Simulation::new(WorldEpoch(160), config(1)).expect("game");
    let handle = sim.seed(entity(1, 0.0)).expect("body");
    sim.published_page().expect("initial page");
    sim.step(&[Command::SetPosition(handle, Position([1.0, 0.0, 0.0]))])
        .expect("saved tick");
    let saved = sim.capture();
    sim.step(&[Command::SetPosition(handle, Position([9.0, 0.0, 0.0]))])
        .expect("future tick");
    sim.restore(&saved).expect("cold restore");
    let restored = sim.published_page().expect("restored baseline");
    assert_eq!(restored.position(handle), Some(Position([1.0, 0.0, 0.0])));
    assert!(restored.is_baseline());
}

#[test]
fn delayed_publication_retains_adjacent_previous_transform() {
    let mut sim = Simulation::new(WorldEpoch(161), config(1)).expect("game");
    let handle = sim.seed(entity(1, 1.0)).expect("mover");
    let held = std::array::from_fn::<_, 4, _>(|index| {
        if index != 0 {
            sim.step(&[]).expect("published tick");
        }
        sim.published_page().expect("held page")
    });
    let previous = sim.get(handle).expect("live body").position;
    sim.step(&[]).expect("authority tick while pages are held");
    assert!(!sim.has_current_page());
    drop(held);
    let recovered = sim.published_page().expect("delayed publication");
    assert_eq!(recovered.id().tick, 4);
    assert_eq!(recovered.previous_position(handle), Some(previous));
}

#[test]
fn recorded_delayed_publication_retains_adjacent_previous_transform() {
    let mut sim = Simulation::new(WorldEpoch(162), config(1)).expect("game");
    let handle = sim.seed(entity(1, 1.0)).expect("mover");
    let mut history = sim
        .begin_history(NonZeroUsize::new(8).expect("window"))
        .expect("history");
    let held = std::array::from_fn::<_, 4, _>(|index| {
        if index != 0 {
            history.step(&mut sim, &[]).expect("published history tick");
        }
        sim.published_page().expect("held page")
    });
    let previous = sim.get(handle).expect("live body").position;
    history.step(&mut sim, &[]).expect("recorded delayed tick");
    drop(held);
    let recovered = sim.published_page().expect("delayed recorded page");
    assert_eq!(recovered.previous_position(handle), Some(previous));
}

#[test]
fn mover_index_tracks_velocity_replacement_and_history_replay() {
    let mut sim = Simulation::new(WorldEpoch(163), config(1)).expect("game");
    let handle = sim.seed(entity(1, 0.0)).expect("static body");
    let mut history = sim
        .begin_history(NonZeroUsize::new(8).expect("window"))
        .expect("history");
    history
        .step(
            &mut sim,
            &[Command::SetVelocity(handle, Velocity([3.0, 0.0, 0.0]))],
        )
        .expect("start moving");
    let started = sim.get(handle).expect("mover").position;
    history.step(&mut sim, &[]).expect("moving tick");
    let moved = sim.get(handle).expect("mover").position;
    assert!(moved.0[0] > started.0[0]);
    history
        .step(
            &mut sim,
            &[Command::SetVelocity(handle, Velocity::default())],
        )
        .expect("stop moving");
    let stopped = sim.get(handle).expect("stopped body").position;
    history.step(&mut sim, &[]).expect("stationary tick");
    assert_eq!(sim.get(handle).expect("stationary body").position, stopped);
    history
        .rewind(&mut sim, 3)
        .expect("rewind to moving branch");
    for _ in 0..3 {
        assert!(history.replay_next(&mut sim).expect("replay"));
    }
    assert_eq!(
        sim.get(handle).expect("replayed static body").position,
        stopped
    );
}

#[test]
fn old_page_reuse_after_journal_horizon_refreshes_membership_without_a_baseline() {
    let mut sim = Simulation::new(WorldEpoch(31), config(2)).expect("game");
    let old = sim.seed(entity(1, 1.0)).expect("mover");
    sim.seed(entity(2, 0.0)).expect("static");
    let held = sim.published_page().expect("tick-zero page");
    for _ in 0..6 {
        sim.step(&[]).expect("advance while old page held");
    }
    sim.step(&[Command::Despawn(old), Command::Spawn(entity(3, 2.0))])
        .expect("change membership beyond held page horizon");
    let replacement = sim.handle(StableId(3)).expect("replacement");
    assert_eq!(replacement.slot, old.slot);
    drop(held);
    for _ in 0..8 {
        sim.step(&[]).expect("reuse old page");
        let page = sim.published_page().expect("published endpoint");
        assert!(!page.is_baseline(), "adjacent endpoints remain incremental");
        assert_eq!(page.stable_id(old.slot), Some(StableId(3)));
        assert_eq!(
            page.position(replacement),
            Some(sim.get(replacement).expect("live").position)
        );
    }
}

#[test]
fn four_tick_page_catch_up_keeps_old_lease_and_current_dirty_flags() {
    let mut sim = Simulation::new(WorldEpoch(32), config(1)).expect("game");
    let old = sim.seed(entity(1, 1.0)).expect("mover");
    drop(sim.published_page().expect("tick-zero page"));
    sim.step(&[]).expect("first tick");
    let held = sim.published_page().expect("immutable tick-one lease");
    let held_position = held.position(old).expect("old body");
    sim.step(&[Command::Despawn(old), Command::Spawn(entity(2, 2.0))])
        .expect("same-slot churn");
    let replacement = sim.handle(StableId(2)).expect("replacement");
    sim.step(&[]).expect("third tick");
    sim.step(&[]).expect("reuse tick-zero page at tick four");
    let current = sim.published_page().expect("caught-up page");
    assert!(!current.is_baseline());
    assert_eq!(current.stable_id(old.slot), Some(StableId(2)));
    assert_eq!(
        current.position(replacement),
        Some(sim.get(replacement).expect("live").position)
    );
    assert_eq!(current.dirty().position(), &[old.slot]);
    assert_eq!(current.dirty().structural(), [0_u32; 0]);
    assert_eq!(held.stable_id(old.slot), Some(StableId(1)));
    assert_eq!(held.position(old), Some(held_position));
}

#[test]
fn reused_page_recovers_an_older_position_edit_without_republishing_it() {
    let mut sim = Simulation::new(WorldEpoch(33), config(2)).expect("game");
    let stationary = sim.seed(entity(1, 0.0)).expect("stationary body");
    let moving = sim.seed(entity(2, 1.0)).expect("moving body");
    drop(sim.published_page().expect("tick-zero page"));
    sim.step(&[Command::SetPosition(stationary, Position([5.0, 0.0, 0.0]))])
        .expect("older position edit");
    for _ in 0..3 {
        sim.step(&[]).expect("advance to page reuse");
    }
    let page = sim.published_page().expect("reused page");
    assert_eq!(page.position(stationary), Some(Position([5.0, 0.0, 0.0])));
    assert_eq!(
        page.position(moving),
        Some(sim.get(moving).expect("live").position)
    );
    assert_eq!(page.dirty().position(), &[moving.slot]);
}

#[test]
fn admission_rejects_finite_motion_beyond_game_speed_limit_without_consuming_sequence() {
    let mut sim = Simulation::new(WorldEpoch(341), config(1)).expect("game");
    let owner = Ownership {
        peer: PeerId(1),
        connection_epoch: 1,
        actor: ActorId(1),
    };
    let mut player = entity(1, 0.0);
    player.ownership = Some(owner);
    let handle = sim.seed(player).expect("player");
    sim.register_peer(owner, handle).expect("binding");
    let mut frame = InputFrame::new(
        Origin {
            peer: owner.peer,
            connection_epoch: owner.connection_epoch,
            sequence: 1,
        },
        owner.actor,
        1,
        [1.0, 0.0, 0.0],
    );
    frame.actions.push(SimAction::Impulse([600.0, 0.0, 0.0]));
    frame.actions.push(SimAction::Impulse([600.0, 0.0, 0.0]));
    assert_eq!(
        sim.admit_frame(frame.clone()),
        Err(InputFrameError::InvalidAction)
    );
    assert_eq!(sim.tick(), 0);
    assert_eq!(
        sim.get(handle).expect("unchanged player").velocity,
        Velocity::default()
    );

    frame.actions.truncate(1);
    sim.admit_frame(frame)
        .expect("same sequence remains available");
    sim.step(&[]).expect("admitted motion commits once");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity([606.0, 0.0, 0.0])
    );
}

#[test]
fn direct_query_refusal_restores_earlier_rows_and_keeps_the_tick_retriable() {
    let mut sim = Simulation::new(WorldEpoch(342), config(2)).expect("game");
    let first = sim.seed(entity(1, 1.0)).expect("first mover");
    let mut overflowing = entity(2, f64::MAX);
    overflowing.position = Position([f64::MAX, 0.0, 0.0]);
    let second = sim.seed(overflowing).expect("second mover");
    let baseline = sim.published_page().expect("initial page");
    let before = sim.get(first).expect("first row");
    assert_eq!(sim.step(&[]), Err(SimError::NonFinite));
    assert_eq!(sim.tick(), 0);
    assert_eq!(sim.get(first).expect("restored first row"), before);
    assert_eq!(
        sim.get(second).expect("restored second row").position,
        overflowing.position
    );
    assert_eq!(baseline.id().tick, 0);

    sim.step(&[Command::Despawn(second)])
        .expect("retire invalid mover and retry tick");
    assert_eq!(sim.tick(), 1);
    assert_ne!(
        sim.get(first).expect("moving row").position,
        before.position
    );
}

#[test]
fn unchanged_mutable_query_row_does_not_publish_a_position_change() {
    let mut sim = Simulation::new(WorldEpoch(343), config(1)).expect("game");
    let owned = Ownership {
        peer: PeerId(1),
        connection_epoch: 1,
        actor: ActorId(1),
    };
    let mut player = entity(1, 0.0);
    player.ownership = Some(owned);
    let handle = sim.seed(player).expect("player with velocity column");
    sim.register_peer(owned, handle).expect("peer");
    sim.published_page().expect("initial page");
    assert_eq!(sim.step(&[]).expect("no-op tick").changed_positions, 0);
    let page = sim.published_page().expect("committed page");
    assert_eq!(page.dirty().position(), [0_u32; 0]);
    assert_eq!(page.position(handle), Some(Position::default()));
}

#[test]
fn position_command_overrides_motion_without_a_false_change_or_double_count() {
    let mut diagnostic = Simulation::new(WorldEpoch(345), config(1)).expect("game");
    let diagnostic_handle = diagnostic.seed(entity(1, 6.0)).expect("mover");
    assert_eq!(
        diagnostic
            .step(&[Command::SetPosition(diagnostic_handle, Position::default(),)])
            .expect("overridden motion")
            .changed_positions,
        0
    );
    let mut sim = Simulation::new(WorldEpoch(344), config(1)).expect("game");
    let handle = sim.seed(entity(1, 6.0)).expect("mover");
    sim.published_page().expect("initial page");
    let mut history = sim
        .begin_history(NonZeroUsize::new(4).expect("window"))
        .expect("history");
    let commands = [Command::SetPosition(handle, Position::default())];
    history
        .step(&mut sim, &commands)
        .expect("overridden motion");
    assert_eq!(
        sim.get(handle).expect("live mover").position,
        Position::default()
    );
    assert_eq!(
        sim.published_page().expect("page").dirty().position(),
        [0_u32; 0]
    );
    history.rewind(&mut sim, 1).expect("rewind no-op position");
    assert_eq!(
        sim.get(handle).expect("restored mover").position,
        Position::default()
    );
    assert!(
        history
            .replay_next(&mut sim)
            .expect("replay retained command")
    );
    assert_eq!(
        sim.get(handle).expect("replayed mover").position,
        Position::default()
    );
}

#[test]
fn one_tick_impulse_reverts_to_held_axes_on_the_following_tick() {
    let mut sim = Simulation::new(WorldEpoch(34), config(1)).expect("game");
    let owned = Ownership {
        peer: PeerId(1),
        connection_epoch: 1,
        actor: ActorId(1),
    };
    let mut player = entity(1, 0.0);
    player.ownership = Some(owned);
    let handle = sim.seed(player).expect("player");
    sim.register_peer(owned, handle).expect("binding");
    let mut frame = InputFrame::new(
        Origin {
            peer: owned.peer,
            connection_epoch: owned.connection_epoch,
            sequence: 1,
        },
        owned.actor,
        1,
        [1.0, 0.0, 0.0],
    );
    frame.actions.push(SimAction::Impulse([2.0, 0.0, 0.0]));
    sim.admit_frame(frame).expect("impulse input");
    sim.step(&[]).expect("impulse tick");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity([8.0, 0.0, 0.0])
    );
    sim.step(&[]).expect("held axes tick");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity([6.0, 0.0, 0.0])
    );
    sim.step(&[]).expect("steady held axes tick");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity([6.0, 0.0, 0.0])
    );
}

#[test]
fn held_control_reasserts_after_a_game_velocity_command() {
    let mut sim = Simulation::new(WorldEpoch(35), config(1)).expect("game");
    let owned = Ownership {
        peer: PeerId(1),
        connection_epoch: 1,
        actor: ActorId(1),
    };
    let mut player = entity(1, 0.0);
    player.ownership = Some(owned);
    let handle = sim.seed(player).expect("player");
    sim.register_peer(owned, handle).expect("binding");
    sim.step(&[Command::SetVelocity(handle, Velocity([3.0, 0.0, 0.0]))])
        .expect("game velocity command");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity([3.0, 0.0, 0.0])
    );
    sim.step(&[]).expect("held zero axes reasserted");
    assert_eq!(
        sim.get(handle).expect("player").velocity,
        Velocity::default()
    );
}

