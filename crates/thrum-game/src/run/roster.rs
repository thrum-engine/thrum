//! Apply roster transitions at the admission barrier and emit their events.
use crate::{
    Away, Entity, Player, PlayerAway, PlayerBack, PlayerJoined, PlayerLeft, PlayerStatus,
    TickNumber,
    player::{Roster, RosterChange},
};

impl RosterChange {
    pub(crate) fn apply(
        self,
        roster: &mut Roster,
        events: &mut crate::runtime::EventBuffers,
        tick: TickNumber,
        away: Away,
        mut waiting_joins: Option<&mut Vec<Player>>,
    ) -> Option<Entity> {
        match self {
            Self::Join { seat, bot } => {
                let replaced = roster.occupant(seat);
                let retired = replaced.and_then(|old| {
                    Self::Leave(old.player).apply(
                        roster,
                        events,
                        tick,
                        away,
                        waiting_joins.as_deref_mut(),
                    )
                });
                let player = roster.enter(seat, bot);
                if let Some(waiting) = waiting_joins {
                    waiting.push(player);
                } else {
                    events.extend(std::iter::once(PlayerJoined { player }));
                }
                retired
            }
            Self::Leave(player) => {
                let old = roster.leave(player)?;
                if let Some(waiting) = waiting_joins {
                    waiting.retain(|&waiting_player| waiting_player != player);
                }
                events.extend(std::iter::once(PlayerLeft {
                    player,
                    name: old.name,
                }));
                old.character
            }
            Self::Away(player) => {
                let entry = roster.get_mut(player)?;
                if entry.status != PlayerStatus::Here {
                    return None;
                }
                entry.status = PlayerStatus::Away { since: tick };
                events.extend(std::iter::once(PlayerAway { player }));
                (away == Away::Remove)
                    .then(|| entry.character.take())
                    .flatten()
            }
            Self::Back(player) => {
                let entry = roster.get_mut(player)?;
                if matches!(entry.status, PlayerStatus::Away { .. }) {
                    entry.status = PlayerStatus::Here;
                    entry.spawn_pending |= away == Away::Remove && entry.character.is_none();
                    events.extend(std::iter::once(PlayerBack { player }));
                }
                None
            }
        }
    }
}
