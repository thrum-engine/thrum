//! A linked hold lasts for eligible frames on the same clock as its player.
use super::*;
use crate::{TestGame, dev::Connection};

#[derive(Actions)]
struct Walk {
    #[bind(Key::D)]
    right: Button,
    #[bind(Keys::A_D)]
    go: Axis,
}

#[derive(Resource, Default)]
struct Distance(u32, u32);

#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are passed by value"
)]
fn move_player(inputs: Inputs<'_, Walk>, mut distance: ResMut<'_, Distance>) {
    for (_, walk) in inputs.iter() {
        distance.0 += u32::from(walk.right.held);
        distance.1 += u32::from(walk.go > Num::ZERO);
    }
}

fn game() -> Game {
    fixture_game(
        Game::new("Linked controls")
            .multiplayer(Multiplayer::players(1..=4).pause(Pausing::Anyone))
            .resource(Distance::default())
            .scene(|scene: &mut Scene| scene.rules(move_player)),
    )
}

fn hold(game: &mut TestGame) -> Result {
    let seat = game.my_player()?.seat();
    let mut link = thrum_link::Link::in_page();
    for (id, field, edit) in [
        (1, "right", serde_json::json!({"kind":"hold"})),
        (2, "go", serde_json::json!({"kind":"steer","x":1})),
    ] {
        let frame = serde_json::json!({"id":id,"request":"input","seat":seat,"map":"Walk","field":field,"edit":edit,"ticks":12});
        link.push_input(&format!("{frame}\n"));
    }
    game.set_link(Some(Box::new(Connection::new(link))));
    assert!(game.__dev_pump());
    Ok(())
}

fn mixed_input(guest: bool, key: Option<Key>, linked: bool) -> Result<(u32, u32)> {
    let mut table = TestMatch::new(game)?;
    let peer = table.join(Link::default())?;
    table.step_for(seconds(1))?;
    let local = if guest {
        table.peer(peer)
    } else {
        table.host()
    };
    if let Some(key) = key {
        local.screen().key(key, true);
        assert!(local.screens.active().primary().input.speaks());
    }
    if linked {
        hold(local)?;
    }
    table.step_for(seconds(1))?;
    assert!(table.digests_agree());
    let total = table.host().resource::<Distance>()?;
    Ok((total.0, total.1))
}

#[test]
fn an_unrelated_key_cannot_replace_the_linked_button_and_axis() -> Result {
    let mut runs = Vec::new();
    for guest in [false, true] {
        runs.push(mixed_input(guest, None, true)?);
        runs.push(mixed_input(guest, Some(Key::F), true)?);
    }
    assert_eq!(runs, [(12, 12); 4]);
    Ok(())
}

#[test]
fn a_physical_key_remains_down_when_the_linked_hold_ends() -> Result {
    for guest in [false, true] {
        let own = mixed_input(guest, Some(Key::D), false)?;
        assert!(own.0 > 12 && own.1 > 12);
        assert_eq!(mixed_input(guest, Some(Key::D), true)?, own);
    }
    Ok(())
}

#[test]
fn paused_match_ticks_preserve_the_remaining_tool_hold() -> Result {
    fn run(stop: bool) -> Result<(u32, u32)> {
        let mut table = TestMatch::new(game)?;
        let peer = table.join(Link::default())?;
        table.step_for(seconds(1))?;
        hold(table.host())?;
        table.step_for(seconds(0.05))?;
        let first = table.host().resource::<Distance>()?.0;
        assert!(
            first > 0 && first < 12,
            "held for {first} ticks before pausing"
        );
        if stop {
            table.host().pause();
            table.step_for(seconds(0.5))?;
            assert!(table.peer(peer).session.world().state().paused());
            table.host().unpause();
        }
        table.step_for(seconds(1))?;
        assert!(table.digests_agree());
        let total = table.host().resource::<Distance>()?;
        Ok((total.0, total.1))
    }
    assert_eq!(run(false)?, (12, 12));
    assert_eq!(run(true)?, (12, 12));
    Ok(())
}

#[test]
fn one_late_poll_charges_each_new_guest_frame() -> Result {
    let mut table = TestMatch::new(game)?;
    let peer = table.join(Link::default())?;
    table.step_for(seconds(1))?;
    hold(table.peer(peer))?;
    table.step_for(seconds(0.05))?;
    let guest = &mut table.peers[peer.0];
    let held = |game: &TestGame| {
        game.held_by_the_tool()
            .into_iter()
            .map(|held| held.into_action().1.ticks.expect("a timed hold"))
            .collect::<Vec<_>>()
    };
    let before = held(&guest.replica.world().game);
    let seq = guest.replica.last_frame().1;
    guest.advance(table.now + 4 * table.period)?;
    let frames = guest.replica.last_frame().1 - seq;
    assert!(frames > 1, "expected catch up, got {frames} frames");
    let after = held(&guest.replica.world().game);
    assert_eq!(before.len(), 2);
    assert_eq!(after.len(), 2);
    for (start, end) in before.into_iter().zip(after) {
        assert_eq!(u64::from(start - end), frames);
    }
    Ok(())
}

#[test]
fn pumping_a_guest_without_authoring_a_frame_spends_no_hold_ticks() -> Result {
    let mut table = TestMatch::new(game)?;
    let peer = table.join(Link::default())?;
    table.step_for(seconds(1))?;
    hold(table.peer(peer))?;
    table.step_for(seconds(0.05))?;
    let guest = &mut table.peers[peer.0];
    let remaining = |game: &TestGame| {
        game.held_by_the_tool()
            .into_iter()
            .map(|held| held.into_action().1.ticks)
            .collect::<Vec<_>>()
    };
    let before = remaining(&guest.replica.world().game);
    assert!(
        matches!(&before[..], [Some(1..=12), Some(1..=12)]),
        "{before:?}"
    );
    for _ in 0..4 {
        guest.advance(table.now)?;
        assert_eq!(guest.authored, None);
    }
    assert_eq!(remaining(&guest.replica.world().game), before);
    Ok(())
}
