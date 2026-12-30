use std::collections::VecDeque;

use super::closing::CloseReason;
use thrum_network::session::{ClientState, Controls, Host, PredictionEvent, SessionError};

use super::{MatchScreen, Result, SessionState, world::MatchWorld};
use crate::{
    Error, TestGame,
    input::frame::session::{Sample, Wire, controls},
};

pub(super) fn stage(host: &mut Host<MatchWorld, Wire>, tick: u64) -> Result {
    let world = host.world_mut();
    #[cfg(feature = "dev")]
    world.game.__dev_pump();
    let (mut sample, finish) = local_controls(world, Some(0))?;
    let reserve_scene = usize::from(
        world
            .game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .is_some(),
    );
    world
        .host_orders
        .stage(&mut sample.actions, reserve_scene, |slots| {
            screen_orders(&mut world.game, slots)
        })?;
    if world.host_orders.is_empty() {
        world.game.stage_match_scene(&mut sample.actions)?;
    }
    host.stage_local(tick, sample.axes, sample.actions)
        .map_err(link_error)?;
    finish(host.world_mut());
    Ok(())
}

fn send_orders(replica: &mut super::prediction::Replica, ordered: &mut VecDeque<Sample>) -> Result {
    let slot = replica.slot();
    if let Some(slot) = slot
        && let Some(piece) = replica.world_mut().profile_piece(slot)
    {
        match replica.command(&piece) {
            Ok(_) => replica.world_mut().sent_profile_piece(),
            Err(SessionError::Full | SessionError::Closed) => {}
            Err(error) => return Err(link_error(error)),
        }
    }
    if ordered.is_empty() && replica.world().game.my_player().is_ok() {
        let game = &mut replica.world_mut().game;
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take();
        ordered.extend(screen_orders(
            game,
            thrum_network::input_batch::MAX_ACTIONS,
        )?);
    }
    while let Some(action) = ordered.front() {
        match replica.command(action) {
            Ok(_) => {
                ordered.pop_front();
            }
            Err(SessionError::Full | SessionError::Closed) => break,
            Err(error) => return Err(link_error(error)),
        }
    }
    Ok(())
}

pub(super) fn advance_replica(
    replica: &mut super::prediction::Replica,
    ordered: &mut VecDeque<Sample>,
    now: u64,
    budget: u8,
    mut observe: impl FnMut(PredictionEvent<super::prediction::Snapshot>),
) -> Result<Option<u64>> {
    #[cfg(feature = "dev")]
    replica.world_mut().game.__dev_pump();
    send_orders(replica, ordered)?;
    let slot = replica.slot();
    let playing = slot.filter(|_| replica.world().game.my_player().is_ok());
    let mut corrected = false;
    let mut authored = None;
    replica
        .advance_with_local_frames(
            now,
            budget,
            |world, tick| {
                authored = Some(tick);
                local_controls(world, playing).map_err(|_| SessionError::Input)
            },
            |event| {
                corrected |= matches!(
                    event,
                    PredictionEvent::Corrected(_) | PredictionEvent::Replayed { .. }
                );
                observe(event);
            },
        )
        .map_err(link_error)?;
    #[cfg(feature = "dev")]
    {
        let confirmed = replica.stepped();
        let authored_tick = replica.last_frame().0;
        let lead = authored_tick.saturating_sub(confirmed);
        let net = &mut replica.world_mut().game.session.network_mut().match_network;
        net.ticks_ahead = lead;
        if corrected {
            net.corrections = net.corrections.saturating_add(1);
        }
    }
    let view = replica.controller(now);
    let ahead = replica.played_ahead();
    #[cfg(feature = "dev")]
    replica.world_mut().tell_what_is_ahead(ahead);
    let ahead = ahead.is_some_and(|ahead| ahead.world);
    let position = replica.playout(now).map(|playout| playout.position);
    let slot = replica.slot();
    let refusal = if let ClientState::Refused(reason) = replica.state() {
        Some(*reason)
    } else {
        None
    };
    // Welcome reserves a slot before installing its world image. A fresh
    // guest can still have a solo occupant in that slot, not the admitted stay.
    let seated = matches!(
        replica.state(),
        ClientState::Playing | ClientState::Behind | ClientState::Ended(..)
    );
    let status = match replica.state() {
        ClientState::Refused(reason) => Err(CloseReason::Refused(*reason)),
        ClientState::Ended(reason, _) => Err(CloseReason::Ended(*reason)),
        ClientState::Closed(reason) => Err(CloseReason::Transport(
            reason.clone(),
            replica.slot().is_some(),
        )),
        ClientState::Playing | ClientState::Behind
            if replica.world().game.session.network().connection.hosted =>
        {
            Ok(SessionState::Hosting {
                ticket: None,
                invite: replica
                    .world()
                    .game
                    .session
                    .network()
                    .connection
                    .invite
                    .clone(),
                players: replica.world().game.players().count(),
            })
        }
        ClientState::Playing | ClientState::Behind => Ok(SessionState::Playing),
        ClientState::Connecting | ClientState::Negotiating => Ok(SessionState::Joining {
            progress: "Contacting the host",
        }),
        ClientState::Synchronizing | ClientState::Repairing => Ok(SessionState::Joining {
            progress: "Receiving the match",
        }),
    };
    let token = replica.token();
    let world = replica.world_mut();
    world.game.keep_stay(token);
    let closed = status.is_err();
    let session = &mut world.game.session.network_mut().connection;
    match status {
        Ok(state) => {
            session.connected(state);
        }
        Err(reason) => session.close(reason),
    }
    world
        .game
        .screens
        .active_mut()
        .primary_mut()
        .submission
        .outbox_closed = closed;
    if closed {
        world
            .game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .clear();
        world.game.session.controls_mut().clear_commands();
        world.game.discard_link_orders();
        ordered.clear();
    }
    let view = view.as_ref().filter(|view| view.current.available());
    if let Some(view) = view
        && view.predicted
    {
        view.current.emissions.display(
            &mut world
                .game
                .screens
                .active_mut()
                .primary_mut()
                .predicted_events,
            world.game.session.world().tick(),
        );
    }
    if ahead {
        world.show_ahead(position);
    } else {
        world.stop_playing_ahead();
        world
            .game
            .screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .reach(view.map_or(u64::MAX, |view| {
                crate::run::events::reached(view.tick, 1.0 - view.interpolation)
            }));
        world
            .game
            .screens
            .active_mut()
            .primary_mut()
            .prediction
            .update(view.map(super::prediction::project), corrected);
    }
    let player = world.bind_local(slot.filter(|_| seated));
    world.game.screens.active_mut().primary_mut().player = player;
    world.game.session.network_mut().match_screen = Some(
        slot.filter(|_| player.is_some())
            .map_or(MatchScreen::Loading, MatchScreen::Seated),
    );
    if let Some(reason) = refusal {
        world.game.lobby_refused(reason);
    }
    while replica.result().is_some() {}
    Ok(authored)
}

pub(super) fn link_error(error: impl std::fmt::Display) -> Error {
    Error::invalid("match link", error.to_string())
}

fn screen_orders(game: &mut TestGame, max_orders: usize) -> Result<Vec<Sample>> {
    let mut orders = Vec::new();
    while orders.len() < max_orders && !game.session.controls().inputs.pause.is_empty() {
        let request = game.session.controls_mut().inputs.pause.remove(0);
        orders.push(Sample::pause(request.ask));
    }
    while orders.len() < max_orders && !game.session.controls().inputs.settings.is_empty() {
        let setting = game.session.controls_mut().inputs.settings.remove(0);
        if let Some(sample) = Sample::shared_setting(
            setting.as_ref(),
            game.definition
                .shared_settings()
                .iter()
                .map(|entry| entry.name),
        ) {
            orders.push(sample);
        }
    }
    {
        let refused =
            game.session
                .stage_settings(game.definition.shared_settings(), &mut orders, max_orders);
        #[cfg(feature = "dev")]
        game.send_match_dev_replies(refused, Vec::new());
        #[cfg(not(feature = "dev"))]
        debug_assert!(refused.is_empty());
    }
    #[cfg(feature = "dev")]
    game.session
        .network_mut()
        .edits
        .stage(&mut orders, max_orders);
    game.lobby_orders(&mut orders, max_orders);
    if orders.len() < max_orders {
        let replies = game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .replies
            .get_mut();
        if !replies.is_empty() {
            let reply = replies.remove(0);
            if let Some(card) = game.session.world().state().offers.reply_card(&reply) {
                orders.push(Sample::offer_reply(reply.key().1, card));
            }
        }
    }
    if orders.len() < max_orders {
        let tested = game.session.controls_mut().next_match_command();
        let screen = if orders.len() + usize::from(tested.is_some()) < max_orders {
            game.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut()
                .pop_front()
        } else {
            None
        };
        for message in tested.into_iter().chain(screen) {
            orders.push(
                Sample::command(&message, &game.definition.program().command_readers).ok_or_else(
                    || {
                        Error::invalid(
                            message.name(),
                            "the screen command is not registered or exceeds the action limit",
                        )
                    },
                )?,
            );
        }
    }
    Ok(orders)
}

/// Keep the same duration and edge rules for the local host and guests.
/// Advance them only after the network has accepted the sampled frame.
#[cfg_attr(
    not(feature = "dev"),
    expect(
        clippy::unnecessary_wraps,
        reason = "only a linked input can refuse a local sample"
    )
)]
fn local_controls(
    world: &mut MatchWorld,
    seat: Option<usize>,
) -> Result<(Controls<Sample>, impl FnOnce(&mut MatchWorld) + use<>)> {
    let game = &mut world.game;
    #[cfg(feature = "dev")]
    let actions = if seat.is_some() {
        game.sample_dev_actions(false)?
    } else {
        None
    };
    let player = seat.and_then(|_| game.my_player().ok());
    let devices = player.is_some() && game.screens.active().primary().input.speaks();
    if let Some(player) = player
        && devices
        && !game.session.world().state().paused()
    {
        game.session
            .controls_mut()
            .sampler
            .poll_devices(player, &game.screens.active().primary().input);
    }
    let frame = seat.map_or_else(
        || Controls::axes([0.0; 3]),
        |seat| {
            controls(
                &game
                    .session
                    .controls()
                    .sampler
                    .frame(&game.session.world().state().players.roster, seat),
            )
        },
    );
    Ok((frame, move |world: &mut MatchWorld| {
        let game = &mut world.game;
        if devices {
            game.screens.active_mut().primary_mut().input.finish_tick();
        }
        #[cfg(feature = "dev")]
        if let Some(sample) = actions {
            sample.commit(game);
        }
        game.session.controls_mut().sampler.finish();
    }))
}
