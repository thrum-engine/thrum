//! A primary viewer draws the current lobby and stages requests.
use crate::{
    Players, Request, Screen, Session, SessionState, Ui,
    game::multiplayer::lobby::{Entry, LobbyKeys, Panel},
};
use std::sync::Arc;

pub(in crate::game) fn picture(
    mut ui: Ui<'_>,
    players: Players<'_>,
    mut panel: Screen<'_, Panel>,
    mut request: Request<'_>,
    mut session: Session<'_>,
    seats: crate::LocalSeats<'_>,
) {
    if let Some(ticket) = session.dropped_ticket() {
        session.join(ticket);
    }
    if let SessionState::Closed { reason } = session.state() {
        ui.title("Lobby");
        ui.text(reason);
        if let Some(label) = session.retry_label()
            && ui
                .button(label)
                .pressed_by(if label == "Host again" {
                    LobbyKeys::HOST
                } else {
                    LobbyKeys::JOIN
                })
                .clicked()
        {
            session.retry();
        }
        if ui.button("Back").pressed_by(LobbyKeys::BACK).clicked() {
            session.leave();
        }
        return;
    }
    if let SessionState::Joining { progress } = session.state() {
        ui.title("Lobby");
        ui.text(*progress);
        if ui.button("Back").pressed_by(LobbyKeys::BACK).clicked() {
            session.leave();
        }
        return;
    }
    if let Some(refused) = panel.refusal() {
        ui.title("Lobby");
        ui.text(refused);
        return;
    }
    if panel.solo_start.is_some() {
        ui.title("Lobby");
        let together = seats.iter().count() > 1;
        if together {
            people_here(&mut ui, seats);
        } else if seats.have_a_free_pad() && !seats.are_full() {
            ui.text("Press Start on a pad to play together here.");
        }
        // A match has one seat for each machine.
        let far = !together;
        if far && session.can_host() && ui.button("Host").pressed_by(LobbyKeys::HOST).clicked() {
            session.host();
        }
        if far && session.can_join() && ui.button("Join").pressed_by(LobbyKeys::JOIN).clicked() {
            panel.paste_prompt = true;
        }
        if panel.paste_prompt {
            ui.text(if session.has_service() {
                "Paste the invite code or open the invite link."
            } else {
                "Paste the host's ticket."
            });
        }
        if ui
            .button(if together {
                "Play together"
            } else {
                "Play alone"
            })
            .pressed_by(LobbyKeys::START)
            .clicked()
            && let Some(start) = &panel.solo_start
        {
            request.described_scene(Arc::clone(start));
        }
    } else {
        // A full roster, both start options and clipboard feedback do not
        // fit in a single column on the standard Mac game window.
        ui.left(|ui| roster(ui, players, &panel));
        ui.right(|ui| match_actions(ui, &mut panel, &session));
    }
}

/// Who sits at this machine, and a way home for each but the first.
fn people_here(ui: &mut Ui<'_>, seats: crate::LocalSeats<'_>) {
    for here in seats.iter() {
        let who = here.player().index() + 1;
        let device = match here.device() {
            _ if here.needs_a_pad() => "No pad",
            crate::Device::Pad => "Pad",
            _ => "Keyboard",
        };
        ui.text(format!("Player {who} / {device}"));
    }
    for here in seats.iter().skip(1) {
        let who = here.player().index() + 1;
        if ui.button(format!("Player {who} leaves")).clicked() {
            here.leave();
        }
    }
    ui.text("To play over the network, one person sits at each machine.");
}

fn roster(ui: &mut Ui<'_>, players: Players<'_>, panel: &Panel) {
    ui.title("Lobby");
    if let Some(limit) = panel.seats {
        let held = players
            .iter()
            .filter(|&player| {
                matches!(
                    players.status(player),
                    crate::PlayerStatus::Here | crate::PlayerStatus::Away { .. }
                )
            })
            .count();
        ui.text(format!("Seats {held} / {limit}"));
    }
    for player in players.iter() {
        let ready = panel
            .ready
            .as_ref()
            .is_some_and(|marks| marks.ready(player));
        let status = match players.status(player) {
            crate::PlayerStatus::Here => "Here",
            crate::PlayerStatus::Away { .. } => "Away",
            crate::PlayerStatus::Bot => "Bot",
            crate::PlayerStatus::Gone => "Gone",
        };
        ui.text(format!(
            "Player {} / {status}{}",
            player.index() + 1,
            if ready { " / Ready" } else { "" }
        ));
    }
}

fn match_actions(ui: &mut Ui<'_>, panel: &mut Panel, session: &Session<'_>) {
    if let Some(invite) = session.invite() {
        // Large enough to read aloud across a room.
        ui.text("Invite code");
        ui.title(invite.code());
        let copy = match (session.ticket_copy_result(), invite.link().is_some()) {
            (Some(true), true) => "Invite link copied.",
            (Some(true), false) => "Invite code copied.",
            (Some(false), _) => "Copy failed. Retry",
            (None, true) => "Copy invite link",
            (None, false) => "Copy invite code",
        };
        if ui.button(copy).pressed_by(LobbyKeys::COPY_TICKET).clicked() {
            session.copy_ticket(invite.shared());
        }
    } else if let SessionState::Hosting {
        ticket: Some(ticket),
        ..
    } = session.state()
        && cfg!(all(thrum_play, target_os = "macos"))
    {
        let copy = match session.ticket_copy_result() {
            Some(true) => "Match ticket copied.",
            Some(false) => "Copy failed. Retry",
            None => "Copy match ticket",
        };
        if ui.button(copy).pressed_by(LobbyKeys::COPY_TICKET).clicked() {
            session.copy_ticket(ticket);
        }
    }
    if let Some(ready) = panel
        .local
        .and_then(|player| panel.ready.as_ref().map(|marks| marks.ready(player)))
        && ui
            .button(if ready { "Not ready" } else { "Ready" })
            .clicked()
    {
        panel.ready_requested = Some(!ready);
    }
    if panel.setup_blocked() {
        ui.text("Setup is too large to share. Reduce it before starting.");
        return;
    }
    if panel.entry == Entry::Checkpoint
        && ui
            .button("Continue")
            .pressed_by(LobbyKeys::RESUME)
            .clicked()
    {
        panel.enter = Some(Entry::Checkpoint);
    }
    if panel.entry != Entry::Unavailable
        && ui.button("Start").pressed_by(LobbyKeys::START).clicked()
    {
        panel.enter.get_or_insert(Entry::Fresh);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_standard_callback_keeps_its_recorded_name() {
        let name = std::any::type_name_of_val(&super::picture);
        assert_eq!(
            crate::names::presented(name),
            "thrum::game::multiplayer::lobby::picture"
        );
    }
}
