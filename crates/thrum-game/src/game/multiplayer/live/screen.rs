use thrum_core::{profile::StateBytes, sim::RuleSetIdentity};
use thrum_network::session::Settings;

use super::{MatchTicket, RunningGame, guest_link, mode_identity};
use crate::{
    Error, Result, TestGame,
    game::multiplayer::{SessionState, closing, drive, screen::Intent, world::MatchWorld},
};

impl RunningGame {
    pub(super) fn apply_screen_request(&mut self, now: u64) -> Result {
        let intent = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .lobby
            .intent
            .get_mut()
            .take();
        if intent.is_none() {
            return self.receive_service_reply(now);
        }
        // A new explicit decision owns this frame, including a leave that
        // raced with a successful reply. Stop the old guest before asking
        // again so it cannot overwrite the new progress or refusal.
        self.session.network_mut().connection.pending_lookup = None;
        self.session.network_mut().connection.courier = None;
        if matches!(intent, Some(Intent::Join(_) | Intent::Host)) && matches!(self, Self::Guest(_))
        {
            self.return_home()?;
        }
        if let Some(intent) = &intent
            && matches!(self, Self::Solo(_))
            && let Some(asking) = self.service_asking(intent)
        {
            // A game that names a match service hosts and joins by code through it.
            self.session.network_mut().connection.courier =
                Some(super::super::courier::Courier::send(asking));
            return Ok(());
        }
        match intent {
            None => Ok(()),
            Some(Intent::Leave) => {
                self.session.network_mut().connection.last_ask = None;
                self.return_home()
            }
            Some(Intent::Host) if self.session.network().connection.service.is_some() => Ok(()),
            Some(Intent::Host) => {
                #[cfg(target_os = "macos")]
                if let Self::Solo(game) = self
                    && let Some(identity) = game.definition.match_identity()
                {
                    // Whatever can refuse the match is asked before it takes the solo game.
                    let opened = game
                        .save_session_home(mode_identity(identity, true))
                        .and_then(|()| super::Opening::new(game, ([127, 0, 0, 1], 0).into()));
                    match opened {
                        Ok(opening) => {
                            let (world, storage) = game.session.checkpoint();
                            if let Some(checkpoint) = game.definition.lobby_checkpoint()
                                && let Some(seed) =
                                    checkpoint.seed(world.authority(), storage, false)
                            {
                                game.session.world_mut().seed_lobby(seed);
                            }
                            *self = Self::listen_on(opening, self.take_solo(), identity, true)?;
                        }
                        Err(error) => self.hosting_failed(did_not_start(&error)),
                    }
                }
                Ok(())
            }
            Some(Intent::Join(text)) => self.join_from_screen(text, now, None),
        }
    }

    /// Join the match the service found, or leave the lobby showing why it found none.
    fn receive_service_reply(&mut self, now: u64) -> Result {
        let Some(reply) = self
            .session
            .network()
            .connection
            .courier
            .as_ref()
            .and_then(super::super::courier::Courier::poll)
        else {
            return Ok(());
        };
        let courier = self
            .session
            .network_mut()
            .connection
            .courier
            .take()
            .expect("polled courier");
        let reply = reply
            .as_ref()
            .map(|(status, body)| (*status, body.as_slice()))
            .map_err(|failure| *failure);
        let Some(found) = self.service_answered(&courier.asking, reply) else {
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox_closed = true;
            return Ok(());
        };
        let (invite, hosted, last_ask) = (
            self.session.network().connection.invite.clone(),
            self.session.network().connection.hosted,
            self.session.network().connection.last_ask.clone(),
        );
        self.join_from_screen(found.ticket, now, found.token)?;
        let session = &mut self.session.network_mut().connection;
        session.invite = invite;
        session.hosted = hosted;
        if matches!(session.state, SessionState::Closed { .. }) {
            session.last_ask = last_ask;
        }
        Ok(())
    }

    fn join_from_screen(
        &mut self,
        text: String,
        now: u64,
        token: Option<thrum_network::session::PlayerToken>,
    ) -> Result {
        let ticket = MatchTicket::read(text.trim())
            .map_err(|_| closing::CloseReason::InvalidTicket)
            .and_then(|ticket| {
                let link = guest_link(&ticket.carrier)
                    .map_err(|_| closing::CloseReason::Startup(closing::NO_NETWORK.into()))?;
                Ok((ticket, link))
            });
        match ticket {
            Ok((ticket, link)) => {
                self.return_home()?;
                if let Some(identity) = self.definition.match_identity() {
                    if let Err(error) =
                        self.save_session_home(mode_identity(identity, ticket.windowed))
                    {
                        self.close_session(closing::CloseReason::Startup(did_not_start(&error)));
                        self.session.network_mut().connection.last_ticket = Some(text);
                        return Ok(());
                    }
                    *self = Self::join_link(self.take_solo(), identity, &ticket, link, now);
                    if let (Some(token), Self::Guest(guest)) = (token, &mut *self) {
                        guest.return_with(token);
                    }
                }
            }
            Err(why) => {
                self.close_session(why);
                self.session.network_mut().connection.last_ticket = Some(text);
            }
        }
        Ok(())
    }

    /// Leave the solo game running, with its lobby saying why there is no match.
    fn close_session(&mut self, reason: closing::CloseReason) {
        self.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox_closed = true;
        self.session.network_mut().connection.close(reason);
    }

    #[cfg(target_os = "macos")]
    fn hosting_failed(&mut self, reason: String) {
        self.close_session(closing::CloseReason::Startup(reason));
        self.session.network_mut().connection.last_ask = Some(Intent::Host);
    }

    /// The match lost the socket it runs on, so its host is back in their own game.
    #[cfg(target_os = "macos")]
    pub(super) fn carrier_failed(&mut self) -> Result {
        self.return_home()?;
        self.hosting_failed(closing::NO_SOCKET.into());
        Ok(())
    }

    fn take_solo(&mut self) -> TestGame {
        let Self::Solo(game) = std::mem::replace(self, Self::Switching) else {
            unreachable!("only a solo world can start hosting or joining")
        };
        *game
    }

    /// Leave whatever match there is and go back to the solo game. Everybody else hears of it now: the players
    /// of a host that the match has ended, and a host that this player's seat is free.
    fn return_home(&mut self) -> Result {
        let mut game = match std::mem::replace(self, Self::Switching) {
            Self::Solo(game) => game,
            #[cfg(target_os = "macos")]
            Self::Listen(listen) => Box::new(restore_home(listen.session.into_world())?),
            Self::Guest(mut guest) => {
                let mut session = guest.session.take().expect("guest session");
                session.leave();
                Box::new(restore_home(session.into_world())?)
            }
            Self::Switching => unreachable!("match role is being replaced"),
        };
        game.session.network_mut().connection.pending_lookup = None;
        game.session.network_mut().connection.closed = None;
        game.session.network_mut().connection.state = SessionState::Alone;
        game.session.network_mut().connection.last_ticket = None;
        game.session.network_mut().connection.invite = None;
        game.session.network_mut().connection.hosted = false;
        *game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .lobby
            .ticket_copy
            .get_mut() = None;
        game.session.network_mut().connection.ticket_copy_result = None;
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox_closed = false;
        *self = Self::Solo(game);
        Ok(())
    }
}

/// A match the game itself cannot run is its makers' to mend, so the player reads the reason as they wrote it.
fn did_not_start(error: &Error) -> String {
    format!(
        "The match did not start. Tell the game's makers: {}.",
        error.why()
    )
}

fn restore_home(mut world: MatchWorld) -> Result<TestGame> {
    let (tick, bytes) = world
        .game
        .session
        .network_mut()
        .connection
        .home
        .take()
        .ok_or_else(|| Error::invalid("session", "there is no solo session to return to"))?;
    let mut game = world.go_home(tick, &bytes)?;
    game.return_to_solo_lobby();
    Ok(game)
}

impl TestGame {
    pub(in crate::game::multiplayer) fn save_session_home(
        &mut self,
        identity: RuleSetIdentity,
    ) -> Result {
        let mut bytes = StateBytes::new(Settings::default().image_limit as usize);
        self.session
            .world()
            .runtime()
            .write_world_image_with(identity, &mut bytes, |sink| {
                self.session.world().state().write_image(sink);
            })
            .map_err(drive::link_error)?;
        let bytes = bytes
            .into_bytes()
            .ok_or_else(|| Error::invalid("session", "solo world exceeds the match image limit"))?;
        self.session.network_mut().connection.home = Some((self.committed_tick(), bytes));
        Ok(())
    }
}
