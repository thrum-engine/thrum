//! Match a reply against the hand the player can answer. A rejected
//! choice must never appear in a screen observation or a recorded tick.

#[cfg(feature = "multiplayer")]
use super::CardAt;
use super::{OfferBook, OfferId, Reply, Waiting};
use crate::{Data, Error, Player, Result, data::value::Value};
use std::sync::Arc;

impl OfferBook {
    /// A frame answers the front hand. A test may also name the hand it saw.
    pub(crate) fn chosen(
        &self,
        player: Player,
        expected: Option<OfferId>,
        choice: impl Data,
    ) -> Option<Reply> {
        let (offer, _) = self.card(player, expected, &choice)?;
        Some(Reply::new(player, offer, choice))
    }

    fn card(
        &self,
        player: Player,
        expected: Option<OfferId>,
        choice: &dyn Value,
    ) -> Option<(OfferId, usize)> {
        let (offer, hand) = self.front(player, choice.id())?;
        if offer.ended || expected.is_some_and(|id| id != offer.id) {
            return None;
        }
        let index = hand
            .cards
            .as_ref()?
            .iter()
            .position(|card| card.equals(choice))?;
        Some((offer.id, index))
    }

    /// The world may have moved on since this screen queued a valid reply.
    pub(crate) fn accepts(&self, reply: &Reply) -> bool {
        self.card(reply.player, Some(reply.offer), reply.choice())
            .is_some()
    }

    pub(crate) fn replay_reply(
        &self,
        player: Player,
        id: OfferId,
        schema: u128,
        bytes: &[u8],
    ) -> Result<Reply> {
        let choice = self
            .entries
            .iter()
            .find(|offer| offer.id == id)
            .and_then(|offer| offer.hands.iter().find(|hand| hand.player == player))
            .and_then(|hand| hand.cards.as_ref())
            .and_then(|cards| {
                cards.iter().find(|card| {
                    card.recorded_as(schema)
                        && crate::data::value::encode(card.as_ref()).as_deref() == Some(bytes)
                })
            })
            .ok_or_else(|| Error::invalid("recording", "recorded offer choice is unavailable"))?;
        Ok(Reply {
            player,
            offer: id,
            choice: Arc::clone(choice),
        })
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn reply_card(&self, reply: &Reply) -> Option<CardAt> {
        let (_, index) = self.card(reply.player, Some(reply.offer), reply.choice())?;
        CardAt::new(index, reply.choice())
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn reply_at(&self, player: Player, offer: OfferId, card: CardAt) -> Option<Reply> {
        let entry = self.entries.iter().find(|entry| entry.id == offer)?;
        let hand = entry.hands.iter().find(|hand| hand.player == player)?;
        let choice = Arc::clone(hand.cards.as_ref()?.get(card.index as usize)?);
        if CardAt::new(card.index as usize, choice.as_ref())?.mark != card.mark {
            return None;
        }
        let reply = Reply {
            player,
            offer,
            choice,
        };
        self.accepts(&reply).then_some(reply)
    }

    pub(crate) fn admit(self: &mut Arc<Self>, replies: &[Reply]) {
        if replies.is_empty() {
            return;
        }
        let book = Arc::make_mut(self);
        for reply in replies {
            book.admit_one(reply);
        }
    }

    pub(super) fn admit_one(&mut self, reply: &Reply) -> bool {
        if !self.accepts(reply) || self.waiting().any(|other| other.key() == reply.key()) {
            return false;
        }
        self.waiting.push(Waiting {
            reply: reply.clone(),
            holds_hand: true,
            fresh: true,
        });
        true
    }

    pub(super) fn waiting(&self) -> impl Iterator<Item = &Reply> {
        self.waiting.iter().map(|waiting| &waiting.reply)
    }
}
