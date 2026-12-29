use std::{any::TypeId, cell::RefCell, marker::PhantomData, sync::Arc};

use thrum_core::profile::{Digest, StateEncode};

use crate::{
    Data, Error, Player, Players, Result, TickNumber,
    frame::{EventCursor, FrameArgument, FrameContext},
    names::registered,
    rule::{
        Invocation, ReadFunction, RuleIdentity,
        params::{Context, Param, ParameterList, ReadContext, ReadOnly},
    },
    runtime::ValueRef,
};

/// An offer in one entry of a scene.
///
/// ```
/// fn hold(_: thrum::OfferId) {}
/// ```
#[derive(crate::Data, Copy, Eq, Hash, Default)]
#[thrum_schema("thrum::OfferId", "input::offer")]
pub struct OfferId {
    entry: u64,
    ordinal: u64,
}

#[cfg(feature = "multiplayer")]
impl OfferId {
    pub(crate) fn match_bytes(self, card: CardAt) -> [u8; 24] {
        let mut bytes = [0; 24];
        bytes[..8].copy_from_slice(&self.entry.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.ordinal.to_le_bytes());
        bytes[16..20].copy_from_slice(&card.index.to_le_bytes());
        bytes[20..].copy_from_slice(&card.mark.to_le_bytes());
        bytes
    }

    pub(crate) fn match_choice(bytes: &[u8]) -> Option<(Self, CardAt)> {
        let (id, card) = bytes.split_at_checked(16)?;
        let (index, mark) = card.split_at_checked(4)?;
        let (entry, ordinal) = id.split_at_checked(8)?;
        Some((
            Self {
                entry: u64::from_le_bytes(entry.try_into().ok()?),
                ordinal: u64::from_le_bytes(ordinal.try_into().ok()?),
            },
            CardAt {
                index: u32::from_le_bytes(index.try_into().ok()?),
                mark: u32::from_le_bytes(mark.try_into().ok()?),
            },
        ))
    }
}

/// A card of a player's hand as an answer names it: its place, and a mark of what is on it. The hand a player saw
/// can differ from the host's when it was dealt in a world played ahead, and then the place alone would name
/// another card.
#[cfg(feature = "multiplayer")]
#[derive(Clone, Copy)]
pub(crate) struct CardAt {
    index: u32,
    mark: u32,
}

#[cfg(feature = "multiplayer")]
impl CardAt {
    fn new(index: usize, card: &dyn crate::data::value::Value) -> Option<Self> {
        let mut digest = Digest::default();
        card.encode_value(&mut digest);
        #[expect(clippy::cast_possible_truncation, reason = "half tells cards apart")]
        let mark = digest.finish() as u32;
        let index = u32::try_from(index).ok()?;
        Some(Self { index, mark })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "OfferId")]
pub(crate) struct RecordingOffer {
    entry: u64,
    ordinal: u64,
}

/// The player and offer for which a hand is dealt.
///
/// ```
/// fn choices(asked: thrum::Asked) -> [u32; 1] { [asked.player.index() as u32] }
/// ```
#[derive(Clone, Copy)]
pub struct Asked {
    /// This player's stay in the seat.
    ///
    /// ```
    /// fn seat(asked: thrum::Asked) -> u32 { asked.player.index() }
    /// ```
    pub player: Player,
    /// The offer that asks for this hand.
    ///
    /// ```
    /// fn id(asked: thrum::Asked) -> thrum::OfferId { asked.offer }
    /// ```
    pub offer: OfferId,
}

// SAFETY: Copies the identity prepared by the deal step.
#[expect(unsafe_code, reason = "trusted SDK offer adapter")]
unsafe impl Param for Asked {
    type State = ();
    type Item<'a> = Self;
    fn describe(_: &str, list: &mut ParameterList) {
        #[cfg(not(feature = "multiplayer"))]
        let _ = list;
        #[cfg(feature = "multiplayer")]
        list.confirmed_only("Asked");
    }
    fn read((): &mut (), context: &ReadContext<'_>) -> Result {
        if context.candidate.asked.is_none() {
            return Err(Error::invalid(
                context.name,
                "Asked is only available to a function in scene.deals.",
            ));
        }
        Ok(())
    }
    fn item((): &mut (), context: &ReadContext<'_>) -> Self {
        context.candidate.asked.expect("checked deal")
    }
}

impl ReadOnly for Asked {}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Audience {
    One(Player),
    Each,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Duration {
    #[default]
    Scene,
    Phase,
    Until(TickNumber),
}

impl Duration {
    fn expired_at(self, tick: TickNumber) -> bool {
        matches!(self, Self::Until(deadline) if tick >= deadline)
    }
}

#[derive(Clone, Copy)]
struct DealName {
    name: &'static str,
    identity: RuleIdentity,
}

/// Define a question for one player, each player, or a vote.
///
/// ```
/// let _ = thrum::Offer::to(thrum::Player::FIRST).choices([1_u32, 2]);
/// ```
pub struct Offer<T> {
    audience: Audience,
    choices: Vec<T>,
    deal: Option<DealName>,
    duration: Duration,
}

impl<T: Data> Offer<T> {
    fn new(audience: Audience) -> Self {
        Self {
            audience,
            choices: Vec::new(),
            deal: None,
            duration: Duration::Scene,
        }
    }

    /// Ask one player.
    ///
    /// ```
    /// let _ = thrum::Offer::<u32>::to(thrum::Player::FIRST);
    /// ```
    pub fn to(player: Player) -> Self {
        Self::new(Audience::One(player))
    }

    /// Ask each player separately, including players who join while the offer is open.
    ///
    /// ```
    /// let _ = thrum::Offer::<u32>::to_each_player();
    /// ```
    pub fn to_each_player() -> Self {
        Self::new(Audience::Each)
    }

    /// Put the same choices to everyone as a vote.
    ///
    /// ```
    /// let _ = thrum::Offer::<u32>::to_all();
    /// ```
    pub fn to_all() -> Self {
        Self::new(Audience::All)
    }

    /// Set choices when the question opens.
    ///
    /// ```
    /// let _ = thrum::Offer::to_all().choices([2_u32, 1]);
    /// ```
    #[must_use]
    pub fn choices(mut self, choices: impl IntoIterator<Item = T>) -> Self {
        self.choices = choices.into_iter().collect();
        self.deal = None;
        self
    }

    /// Deal the choices by name when a player's hand reaches the front.
    ///
    /// ```
    /// fn cards() -> [u32; 2] { [2, 1] }
    /// let _ = thrum::Offer::to_each_player().choices_with(cards);
    /// ```
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "use the same function-item registration syntax as scene.deals"
    )]
    pub fn choices_with<M, I: IntoIterator<Item = T> + 'static>(
        mut self,
        callable: impl ReadFunction<M, I> + 'static,
    ) -> Self {
        fn name<F: 'static>(_: &F) -> DealName {
            DealName {
                name: registered::<F>(),
                identity: RuleIdentity::of::<F>(),
            }
        }
        self.choices.clear();
        self.deal = Some(name(&callable));
        self
    }

    /// Close the offer at this game tick.
    ///
    /// ```
    /// let _ = thrum::Offer::<u32>::to_all().expires(thrum::Tick::test(3).number());
    /// ```
    #[must_use]
    pub const fn expires(mut self, tick: TickNumber) -> Self {
        self.duration = Duration::Until(tick);
        self
    }

    /// Close the offer when the current phase ends.
    ///
    /// ```
    /// let _ = thrum::Offer::<u32>::to_all().until_phase_ends();
    /// ```
    #[must_use]
    pub const fn until_phase_ends(mut self) -> Self {
        self.duration = Duration::Phase;
        self
    }
}

/// A player's dealt hand, owned independently of the screen and world loans.
///
/// ```
/// fn cards(open: thrum::Pending<u32>) -> usize { open.choices().len() }
/// ```
pub struct Pending<T> {
    /// The question being answered.
    ///
    /// ```
    /// fn id(open: thrum::Pending<u32>) -> thrum::OfferId { open.offer }
    /// ```
    pub offer: OfferId,
    choices: Vec<T>,
}

impl<T> Pending<T> {
    /// Choices in the order they were offered.
    ///
    /// ```
    /// fn cards(open: thrum::Pending<u32>) -> usize { open.choices().len() }
    /// ```
    pub fn choices(&self) -> &[T] {
        &self.choices
    }
}

/// A reply admitted for one player and offer.
///
/// ```
/// fn value(answer: thrum::Answer<u32>) -> u32 { answer.choice }
/// ```
#[derive(Clone, Debug)]
pub struct Answer<T> {
    /// The player who was asked.
    ///
    /// ```
    /// fn seat(answer: thrum::Answer<u32>) -> u32 { answer.player.index() }
    /// ```
    pub player: Player,
    /// The question they answered.
    ///
    /// ```
    /// fn id(answer: thrum::Answer<u32>) -> thrum::OfferId { answer.offer }
    /// ```
    pub offer: OfferId,
    /// The accepted choice.
    ///
    /// ```
    /// fn value(answer: thrum::Answer<u32>) -> u32 { answer.choice }
    /// ```
    pub choice: T,
}

#[derive(Clone)]
pub(crate) struct Reply {
    pub(crate) player: Player,
    offer: OfferId,
    choice: ValueRef,
}

impl Reply {
    pub(crate) fn new(player: Player, offer: OfferId, choice: impl Data) -> Self {
        Self {
            player,
            offer,
            choice: Arc::new(choice),
        }
    }

    pub(crate) fn choice(&self) -> &dyn crate::data::value::Value {
        self.choice.as_ref()
    }

    pub(crate) fn key(&self) -> (Player, OfferId) {
        (self.player, self.offer)
    }

    pub(crate) fn kind(&self) -> TypeId {
        self.choice.id()
    }
}

impl PartialEq for Reply {
    fn eq(&self, rhs: &Self) -> bool {
        self.player == rhs.player
            && self.offer == rhs.offer
            && self.choice.equals(rhs.choice.as_ref())
    }
}

impl StateEncode for Reply {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.encode_at(digest, crate::ids::Epoch::Canonical);
    }
}

impl Reply {
    pub(crate) fn encode_at(&self, digest: &mut Digest<'_>, epoch: crate::ids::Epoch) {
        self.player
            .write(&mut crate::__derive::DataWriter::new(digest));
        self.offer
            .write(&mut crate::__derive::DataWriter::new(digest));
        epoch.schema(self.choice.as_ref()).encode(digest);
        self.choice.encode_value(digest);
    }
}

#[derive(Clone)]
struct Hand {
    player: Player,
    cards: Option<Vec<ValueRef>>,
    answer: Option<Reply>,
}

#[derive(Clone)]
struct Active {
    id: OfferId,
    kind: TypeId,
    schema: u128,
    audience: Audience,
    duration: Duration,
    ended: bool,
    common: Option<Vec<ValueRef>>,
    deal: Option<&'static str>,
    hands: Vec<Hand>,
}

impl Active {
    fn add(&mut self, player: Player) {
        if !self.hands.iter().any(|hand| hand.player == player) {
            self.hands.push(Hand {
                player,
                cards: self.common.clone(),
                answer: None,
            });
            self.hands.sort_by_key(|hand| hand.player.seat());
        }
    }

    fn exhausted(&self) -> bool {
        !self.hands.is_empty() && self.hands.iter().all(|hand| hand.answer.is_some())
    }
}

#[derive(Clone, PartialEq)]
struct Waiting {
    reply: Reply,
    // A reply is due on its first unpaused tick. On an open hand it can
    // outlast that tick, but it no longer postpones a later boundary.
    holds_hand: bool,
    // Rule scratch sees this flag within the admitting tick only. It is
    // cleared before publication, so it is not part of the world digest.
    fresh: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum ReadAnswers {
    #[default]
    None,
    AdmittedNow,
    All,
}

pub(crate) enum OfferNotice {
    Waiting(&'static str),
    LostUnread(&'static str),
}

#[derive(Default)]
pub(crate) struct OfferBook {
    next: u64,
    entries: Vec<Active>,
    waiting: Vec<Waiting>,
}

impl Clone for OfferBook {
    fn clone(&self) -> Self {
        let Self {
            next,
            entries,
            waiting,
        } = self;
        Self {
            next: *next,
            entries: entries.clone(),
            waiting: waiting.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let Self {
            next,
            entries,
            waiting,
        } = source;
        self.next = *next;
        self.entries.clone_from(entries);
        self.waiting.clone_from(waiting);
    }
}

impl PartialEq for OfferBook {
    fn eq(&self, rhs: &Self) -> bool {
        self.next == rhs.next
            && self.waiting == rhs.waiting
            && self.entries.len() == rhs.entries.len()
            && self.entries.iter().zip(&rhs.entries).all(|(entry, other)| {
                entry.id == other.id
                    && entry.kind == other.kind
                    && entry.audience == other.audience
                    && entry.duration == other.duration
                    && entry.ended == other.ended
                    && entry.deal == other.deal
                    && same_cards(entry.common.as_deref(), other.common.as_deref())
                    && entry.hands.len() == other.hands.len()
                    && entry.hands.iter().zip(&other.hands).all(|(hand, other)| {
                        hand.player == other.player
                            && hand.answer == other.answer
                            && same_cards(hand.cards.as_deref(), other.cards.as_deref())
                    })
            })
    }
}

fn same_cards(cards: Option<&[ValueRef]>, other: Option<&[ValueRef]>) -> bool {
    match (cards, other) {
        (None, None) => true,
        (Some(cards), Some(other)) => {
            cards.len() == other.len()
                && cards
                    .iter()
                    .zip(other)
                    .all(|(card, other)| card.equals(other.as_ref()))
        }
        _ => false,
    }
}

mod image;

impl OfferBook {
    pub(crate) fn encode_at(&self, digest: &mut Digest<'_>, epoch: crate::ids::Epoch) {
        if self.next == 0 && self.waiting.is_empty() {
            return;
        }
        digest.bytes(b"thrum offers");
        self.encode_entries(digest, epoch);
    }
}

impl OfferBook {
    #[cfg(feature = "dev")]
    pub(crate) fn pending_answers(&self) -> Vec<Reply> {
        self.waiting.iter().map(|w| w.reply.clone()).collect()
    }

    /// What a traced rule changed in the book since `before`: a row for each offer that it opened,
    /// closed or answered, or whose answer it took.
    #[cfg(feature = "dev")]
    pub(crate) fn trace_changes(
        &self,
        before: &Self,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<serde_json::Value> {
        use std::collections::BTreeMap;

        if self == before {
            return Vec::new();
        }
        let open = |book: &Self| -> BTreeMap<_, _> {
            let rows = book.entries.iter();
            rows.map(|entry| {
                (
                    (entry.id.entry, entry.id.ordinal),
                    book.trace_offer(entry, layers),
                )
            })
            .collect()
        };
        let (old, new) = (open(before), open(self));
        let mut ids: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).collect();
        // An offer that opened past its deadline, or closed again, left only its number.
        let scene = old.keys().chain(new.keys()).map(|id| id.0).max();
        let passed: Vec<_> = (before.next..self.next)
            .map(|ordinal| (scene.unwrap_or_default(), ordinal))
            .collect();
        ids.extend(&passed);
        ids.into_iter()
            .filter(|id| old.get(id) != new.get(id) || passed.contains(id))
            .map(|id| serde_json::json!({"kind": "offer", "offer": id.1, "before": old.get(id), "after": new.get(id)}))
            .collect()
    }

    #[cfg(feature = "dev")]
    fn trace_offer(
        &self,
        offer: &Active,
        layers: &crate::ids::layer::LayerNames,
    ) -> serde_json::Value {
        let cards = |cards: &Option<Vec<ValueRef>>| {
            cards.as_ref().map(|cards| {
                cards
                    .iter()
                    .map(|card| card.read_fields(layers))
                    .collect::<Vec<_>>()
            })
        };
        let hands: Vec<_> = offer
            .hands
            .iter()
            .map(|hand| {
                let reply = self
                    .waiting()
                    .find(|reply| reply.key() == (hand.player, offer.id));
                serde_json::json!({
                    "seat": hand.player.seat(), "choices": cards(&hand.cards),
                    "answer": reply.or(hand.answer.as_ref()).map(|reply| reply.choice.read_fields(layers)),
                    "accepted": hand.answer.is_some(),
                })
            })
            .collect();
        serde_json::json!({
            "to": match offer.audience {
                Audience::One(_) => "one player",
                Audience::Each => "each player",
                Audience::All => "all players",
            },
            "dealt_by": offer.deal, "ended": offer.ended, "hands": hands,
        })
    }

    pub(crate) fn encode_entries(&self, digest: &mut Digest<'_>, epoch: crate::ids::Epoch) {
        let Self {
            next,
            entries,
            waiting,
        } = self;
        next.encode(digest);
        (waiting.len() as u64).encode(digest);
        for pending in waiting {
            pending.reply.encode_at(digest, epoch);
            pending.holds_hand.encode(digest);
        }
        (entries.len() as u64).encode(digest);
        for offer in entries {
            offer
                .id
                .write(&mut crate::__derive::DataWriter::new(digest));
            offer.schema.encode(digest);
            match offer.audience {
                Audience::One(player) => {
                    0_u8.encode(digest);
                    player.write(&mut crate::__derive::DataWriter::new(digest));
                }
                Audience::Each => 1_u8.encode(digest),
                Audience::All => 2_u8.encode(digest),
            }
            match offer.duration {
                Duration::Scene => 0_u8.encode(digest),
                Duration::Phase => 1_u8.encode(digest),
                Duration::Until(tick) => {
                    2_u8.encode(digest);
                    tick.0.encode(digest);
                }
            }
            offer.ended.encode(digest);
            let name = offer.deal.unwrap_or_default().as_bytes();
            (name.len() as u64).encode(digest);
            digest.bytes(name);
            write_cards(offer.common.as_deref(), digest);
            (offer.hands.len() as u64).encode(digest);
            for hand in &offer.hands {
                hand.player
                    .write(&mut crate::__derive::DataWriter::new(digest));
                write_cards(hand.cards.as_deref(), digest);
                hand.answer.is_some().encode(digest);
                if let Some(reply) = &hand.answer {
                    reply.encode_at(digest, epoch);
                }
            }
        }
    }
}

fn write_cards(cards: Option<&[ValueRef]>, digest: &mut Digest<'_>) {
    cards.is_some().encode(digest);
    if let Some(cards) = cards {
        (cards.len() as u64).encode(digest);
        for card in cards {
            card.encode_value(digest);
        }
    }
}

impl OfferBook {
    pub(crate) fn leave(self: &mut Arc<Self>) {
        if self.entries.is_empty() && self.waiting.is_empty() {
            return;
        }
        let book = Arc::make_mut(self);
        book.entries.clear();
        book.waiting.clear();
    }

    pub(crate) fn player_left(self: &mut Arc<Self>, player: Player) {
        if self.entries.is_empty() && self.waiting.is_empty() {
            return;
        }
        let book = Arc::make_mut(self);
        book.waiting
            .retain(|waiting| waiting.reply.player != player);
        book.entries.retain_mut(|entry| {
            if matches!(entry.audience, Audience::One(addressed) if addressed == player) {
                return false;
            }
            entry.hands.retain(|hand| hand.player != player);
            !entry.ended || !entry.hands.is_empty()
        });
    }

    pub(crate) fn end_phase(self: &mut Arc<Self>, notices: &mut Vec<OfferNotice>) {
        if !self
            .entries
            .iter()
            .any(|entry| entry.duration == Duration::Phase)
        {
            return;
        }
        let book = Arc::make_mut(self);
        book.end_parts(|entry| entry.duration == Duration::Phase, notices);
    }

    pub(crate) fn finish_rules(
        self: &mut Arc<Self>,
        paused: Option<bool>,
        notices: &mut Vec<OfferNotice>,
    ) {
        let release = paused == Some(false);
        let pending = self
            .waiting
            .iter()
            .any(|w| w.fresh || (w.holds_hand && release));
        let expired = release && self.entries.iter().any(|entry| entry.ended);
        if !(pending || expired) {
            return;
        }
        let book = Arc::make_mut(self);
        for waiting in &mut book.waiting {
            match paused {
                Some(true) if waiting.fresh => {
                    notices.push(OfferNotice::Waiting(waiting.reply.choice.label()));
                }
                Some(false) => waiting.holds_hand = false,
                _ => {}
            }
            waiting.fresh = false;
        }
        if paused == Some(false) {
            book.end_parts(|entry| entry.ended, notices);
        }
    }

    fn end_parts(&mut self, ends: impl Fn(&Active) -> bool, notices: &mut Vec<OfferNotice>) {
        self.entries.retain_mut(|entry| {
            if !ends(entry) {
                return true;
            }
            entry.ended = true;
            self.waiting.retain(|waiting| {
                if waiting.reply.offer != entry.id || waiting.holds_hand {
                    return true;
                }
                notices.push(OfferNotice::LostUnread(waiting.reply.choice.label()));
                false
            });
            entry.hands.retain(|hand| {
                self.waiting
                    .iter()
                    .any(|waiting| waiting.reply.key() == (hand.player, entry.id))
            });
            !entry.hands.is_empty()
        });
    }

    pub(crate) fn synchronize(
        self: &mut Arc<Self>,
        players: Players<'_>,
        tick: TickNumber,
        notices: &mut Vec<OfferNotice>,
    ) {
        let seated = |player| players.iter().any(|current| current == player);
        if !self.waiting.iter().any(|w| !seated(w.reply.player))
            && !self.entries.iter().any(|entry| {
                (!entry.ended && entry.duration.expired_at(tick))
                    || entry.hands.iter().any(|h| !seated(h.player))
                    || (!entry.ended
                        && match entry.audience {
                            Audience::One(p) => !seated(p),
                            Audience::Each | Audience::All => players
                                .iter()
                                .any(|p| !entry.hands.iter().any(|h| h.player == p)),
                        })
            })
        {
            return;
        }
        let book = Arc::make_mut(self);
        book.waiting.retain(|waiting| seated(waiting.reply.player));
        book.end_parts(|entry| entry.duration.expired_at(tick), notices);
        book.entries.retain_mut(|entry| {
            entry.hands.retain(|hand| seated(hand.player));
            if entry.ended {
                return !entry.hands.is_empty();
            }
            match entry.audience {
                Audience::One(player) => seated(player),
                Audience::Each | Audience::All => {
                    for player in players.iter() {
                        entry.add(player);
                    }
                    true
                }
            }
        });
    }

    fn front(&self, player: Player, kind: TypeId) -> Option<(&Active, &Hand)> {
        self.entries
            .iter()
            .filter(|offer| offer.kind == kind)
            .find_map(|offer| {
                offer
                    .hands
                    .iter()
                    .find(|hand| hand.player == player && hand.answer.is_none())
                    .map(|hand| (offer, hand))
            })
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
                    [card.saved(), card.schema(), card.former_schema()].contains(&schema)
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

    pub(crate) fn pending<T: Data>(&self, player: Player) -> Option<Pending<T>> {
        let (offer, hand) = self.front(player, TypeId::of::<T>())?;
        Some(Pending {
            offer: offer.id,
            choices: hand
                .cards
                .as_ref()?
                .iter()
                .map(|card| card.any().downcast_ref::<T>().expect("typed hand").clone())
                .collect(),
        })
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn reply_card(&self, reply: &Reply) -> Option<CardAt> {
        let (offer, hand) = self.front(reply.player, reply.kind())?;
        if offer.id != reply.offer {
            return None;
        }
        let index = hand
            .cards
            .as_ref()?
            .iter()
            .position(|card| card.equals(reply.choice()))?;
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
        self.valid(&reply).then_some(reply)
    }

    pub(crate) fn missing(&self, name: &str) -> Vec<Asked> {
        self.entries
            .iter()
            .filter(|offer| offer.deal == Some(name))
            .flat_map(|offer| {
                offer.hands.iter().filter_map(|hand| {
                    (hand.cards.is_none()
                        && hand.answer.is_none()
                        && self
                            .front(hand.player, offer.kind)
                            .is_some_and(|(first, _)| first.id == offer.id))
                    .then_some(Asked {
                        player: hand.player,
                        offer: offer.id,
                    })
                })
            })
            .collect()
    }

    pub(crate) fn put_hand(self: &mut Arc<Self>, asked: Asked, cards: Vec<ValueRef>) -> Result {
        for card in &cards {
            crate::data::value::check_value(card.as_ref())?;
        }

        let book = Arc::make_mut(self);
        let offer = book
            .entries
            .iter_mut()
            .find(|entry| entry.id == asked.offer)
            .expect("current offer");
        let hand = offer
            .hands
            .iter_mut()
            .find(|hand| hand.player == asked.player)
            .expect("current hand");
        hand.cards = Some(cards);
        if matches!(offer.audience, Audience::One(_)) {
            offer.deal = None;
        }
        Ok(())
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

    fn admit_one(&mut self, reply: &Reply) -> bool {
        if !self.valid(reply) || self.waiting().any(|other| other.key() == reply.key()) {
            return false;
        }
        self.waiting.push(Waiting {
            reply: reply.clone(),
            holds_hand: true,
            fresh: true,
        });
        true
    }

    fn waiting(&self) -> impl Iterator<Item = &Reply> {
        self.waiting.iter().map(|waiting| &waiting.reply)
    }

    fn valid(&self, reply: &Reply) -> bool {
        self.front(reply.player, reply.choice.id())
            .is_some_and(|(offer, hand)| {
                !offer.ended
                    && offer.id == reply.offer
                    && hand.cards.as_ref().is_some_and(|cards| {
                        cards.iter().any(|card| card.equals(reply.choice.as_ref()))
                    })
            })
    }
}

/// A vote's current counts and waiting players.
///
/// ```
/// fn leader(tally: &thrum::Tally<u32>) -> Option<u32> { tally.leading() }
/// ```
pub struct Tally<T> {
    choices: Vec<(T, u32)>,
    waiting: Vec<Player>,
    answered: u32,
}

impl<T: Data> Tally<T> {
    /// The count of an offered choice.
    ///
    /// ```
    /// fn yes(tally: &thrum::Tally<u32>) -> u32 { tally.count(1) }
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "query by the offered value, like choose and answer_for"
    )]
    pub fn count(&self, choice: T) -> u32 {
        self.choices
            .iter()
            .find(|(value, _)| value.same_encoding(&choice))
            .map_or(0, |(_, count)| *count)
    }

    /// The most selected choice, with ties in offer order.
    ///
    /// ```
    /// fn first(tally: &thrum::Tally<u32>) -> Option<u32> { tally.leading() }
    /// ```
    pub fn leading(&self) -> Option<T> {
        self.choices
            .iter()
            .rev()
            .max_by_key(|(_, count)| *count)
            .map(|(choice, _)| choice.clone())
    }

    /// The number of players who have answered.
    ///
    /// ```
    /// fn done(tally: &thrum::Tally<u32>) -> u32 { tally.answered() }
    /// ```
    pub const fn answered(&self) -> u32 {
        self.answered
    }

    /// Players whose vote is outstanding.
    ///
    /// ```
    /// fn missing(tally: &thrum::Tally<u32>) -> usize { tally.waiting().count() }
    /// ```
    pub fn waiting(&self) -> impl Iterator<Item = Player> + '_ {
        self.waiting.iter().copied()
    }

    /// Whether all addressed players have answered.
    ///
    /// ```
    /// fn done(tally: &thrum::Tally<u32>) -> bool { tally.everyone_answered() }
    /// ```
    pub const fn everyone_answered(&self) -> bool {
        self.waiting.is_empty()
    }
}

/// Open offers and read accepted answers in a rule.
///
/// ```
/// fn ask(mut offers: thrum::Offers<u32>) { offers.open(thrum::Offer::to_all().choices([1, 2])); }
/// ```
pub struct Offers<'a, T>(&'a mut OfferScratch<T>);

#[doc(hidden)]
/// The prepared offer loan for one rule invocation.
///
/// ```
/// let _ = thrum::__derive::OfferScratch::<u32>::default();
/// ```
pub struct OfferScratch<T> {
    epoch: crate::ids::Epoch,
    book: Arc<OfferBook>,
    read: ReadAnswers,
    allowed: Arc<[(&'static str, TypeId)]>,
    roster: crate::player::Roster,
    away: crate::Away,
    entry: u64,
    tick: TickNumber,
    error: Option<Error>,
    kind: PhantomData<T>,
}

impl<T> Default for OfferScratch<T> {
    fn default() -> Self {
        Self {
            book: Arc::default(),
            epoch: crate::ids::Epoch::default(),
            read: ReadAnswers::default(),
            allowed: Arc::default(),
            roster: crate::player::Roster::default(),
            away: crate::Away::default(),
            entry: 0,
            tick: TickNumber(0),
            error: None,
            kind: PhantomData,
        }
    }
}

impl<T: Data> Offers<'_, T> {
    /// Open a question and return its identity. If its deadline has already been
    /// reached, the identity is still distinct but no hand is opened.
    ///
    /// ```
    /// fn ask(mut offers: thrum::Offers<u32>) { offers.open(thrum::Offer::to_all().choices([1, 2])); }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn open(&mut self, offer: Offer<T>) -> OfferId {
        let id = OfferId {
            entry: self.0.entry,
            ordinal: self.0.book.next,
        };
        let deal = offer.deal.and_then(|deal| {
            if matches!(offer.audience, Audience::All) {
                self.0.error = Some(Error::invalid(deal.name, "a vote uses .choices(..), not .choices_with(..)"));
            } else if deal.identity.id().is_some_and(|id| self.0.allowed.contains(&(deal.name, id))) {
                return Some(deal.name);
            } else {
                self.0.error = Some(Error::refused(
                    "T0207", deal.name,
                    format!("choices_with cannot use this callable here; register the named function with scene.deals({})", deal.name),
                    "Write a named function, then list it in the scene's deals line.",
                ));
            }
            None
        });
        let mut common = None;
        if deal.is_none() {
            let mut values: Vec<ValueRef> = Vec::new();
            for choice in offer.choices {
                if let Err(error) = crate::data::value::check_value(&choice) {
                    self.0.error = Some(error);
                    break;
                }
                values.push(Arc::new(choice));
            }
            common = Some(values);
        }
        let book = Arc::make_mut(&mut self.0.book);
        book.next = book.next.saturating_add(1);
        if offer.duration.expired_at(self.0.tick) {
            return id;
        }
        let mut active = Active {
            id,
            audience: offer.audience,
            duration: offer.duration,
            ended: false,
            kind: TypeId::of::<T>(),
            schema: self.0.epoch.choose(T::SCHEMA_ID, T::FORMER_SCHEMA_ID),
            common,
            deal,
            hands: Vec::new(),
        };
        for player in Players(&self.0.roster).iter() {
            if !matches!(offer.audience, Audience::One(addressed) if addressed != player) {
                active.add(player);
            }
        }
        book.entries.push(active);
        id
    }

    /// Close this offer.
    ///
    /// ```
    /// fn close(mut offers: thrum::Offers<u32>, id: thrum::OfferId) { offers.close(id); }
    /// ```
    pub fn close(&mut self, offer: OfferId) {
        let book = Arc::make_mut(&mut self.0.book);
        book.entries
            .retain(|entry| entry.id != offer || entry.kind != TypeId::of::<T>());
        book.waiting.retain(|waiting| {
            waiting.reply.offer != offer || waiting.reply.kind() != TypeId::of::<T>()
        });
    }

    /// Get the oldest hand for a player.
    ///
    /// ```
    /// fn pending(offers: thrum::Offers<u32>) { let _ = offers.pending(thrum::Player::FIRST); }
    /// ```
    pub fn pending(&self, player: Player) -> Option<Pending<T>> {
        self.0.book.pending(player)
    }

    /// Add a bot's reply using the same acceptance path as a player's.
    ///
    /// ```
    /// fn choose(mut offers: thrum::Offers<u32>, bot: thrum::Player, offer: thrum::OfferId) {
    ///     offers.answer_for(bot, offer, 1);
    /// }
    /// ```
    pub fn answer_for(&mut self, player: Player, offer: OfferId, choice: T) -> bool {
        if !self.0.away.is_bot(Players(&self.0.roster).status(player)) {
            return false;
        }
        Arc::make_mut(&mut self.0.book).admit_one(&Reply::new(player, offer, choice))
    }

    /// Read accepted answers once, sorted by seat and in that seat's admission order.
    ///
    /// Under pause, only an eligible rule marked `.even_when_paused()` can read
    /// answers, and it sees only those admitted in the current tick.
    ///
    /// ```
    /// fn award(mut offers: thrum::Offers<u32>) { for answer in offers.accept() { let _ = answer.choice; } }
    /// ```
    #[expect(
        clippy::missing_panics_doc,
        reason = "validated replies have a matching typed offer and hand"
    )]
    pub fn accept(&mut self) -> impl Iterator<Item = Answer<T>> + use<T> {
        let stale = |entry: &Active| {
            if entry.ended {
                entry.hands.is_empty()
            } else {
                !matches!(entry.audience, Audience::All) && entry.exhausted()
            }
        };
        let eligible = |waiting: &Waiting| {
            waiting.reply.kind() == TypeId::of::<T>()
                && match self.0.read {
                    ReadAnswers::None => false,
                    ReadAnswers::AdmittedNow => waiting.fresh,
                    ReadAnswers::All => true,
                }
        };
        let mut accepted = Vec::new();
        if !self.0.book.waiting.iter().any(eligible) && !self.0.book.entries.iter().any(stale) {
            return accepted.into_iter();
        }
        let mut replies = Vec::new();
        let book = Arc::make_mut(&mut self.0.book);
        book.waiting.retain(|waiting| {
            if eligible(waiting) {
                replies.push(waiting.reply.clone());
                false
            } else {
                true
            }
        });
        replies.sort_by_key(|reply| reply.player.seat());
        for reply in replies {
            let choice = reply
                .choice
                .any()
                .downcast_ref::<T>()
                .expect("typed reply")
                .clone();
            accepted.push(Answer {
                player: reply.player,
                offer: reply.offer,
                choice,
            });
            let entry = book
                .entries
                .iter_mut()
                .find(|entry| entry.id == reply.offer)
                .expect("validated offer");
            if entry.ended {
                entry.hands.retain(|hand| hand.player != reply.player);
            } else {
                let hand = entry
                    .hands
                    .iter_mut()
                    .find(|hand| hand.player == reply.player)
                    .expect("validated hand");
                hand.answer = Some(reply);
            }
        }
        book.entries.retain(|entry| !stale(entry));
        accepted.into_iter()
    }

    /// Count votes for each offered choice and report who still needs to answer.
    ///
    /// ```
    /// fn lead(offers: thrum::Offers<u32>, vote: thrum::OfferId) -> Option<u32> { offers.tally(vote).leading() }
    /// ```
    #[expect(
        clippy::missing_panics_doc,
        reason = "the lookup already matched the declared type"
    )]
    pub fn tally(&self, offer: OfferId) -> Tally<T> {
        let mut tally = Tally {
            choices: Vec::new(),
            waiting: Vec::new(),
            answered: 0,
        };
        let Some(entry) = self.0.book.entries.iter().find(|entry| {
            entry.id == offer && entry.kind == TypeId::of::<T>() && entry.audience == Audience::All
        }) else {
            return tally;
        };
        if let Some(cards) = &entry.common {
            tally.choices.extend(cards.iter().map(|card| {
                (
                    card.any().downcast_ref::<T>().expect("typed vote").clone(),
                    0,
                )
            }));
        }
        for hand in &entry.hands {
            if let Some(answer) = &hand.answer {
                tally.answered += 1;
                if let Some((_, count)) = tally
                    .choices
                    .iter_mut()
                    .find(|(choice, _)| answer.choice.equals(choice))
                {
                    *count += 1;
                }
            } else {
                tally.waiting.push(hand.player);
            }
        }
        tally
    }
}

// SAFETY: All offer access goes through invocation scratch and is published at the rule boundary.
#[expect(unsafe_code, reason = "trusted SDK offer adapter")]
unsafe impl<T: Data> Param for Offers<'_, T> {
    type State = OfferScratch<T>;
    type Item<'a> = Offers<'a, T>;
    fn describe(name: &str, list: &mut ParameterList) {
        list.writer::<OfferBook>(name);
        list.0.2.push(crate::runtime::image::ValueReader::of::<T>(
            crate::runtime::image::ValueKind::Offer,
        ));
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        state.epoch = context.candidate.state.resources.epoch();
        state.book.clone_from(&context.candidate.state.offers);
        state.read = context.read_answers;
        state.allowed.clone_from(&context.candidate.deal_names);
        state
            .roster
            .clone_from(&context.candidate.state.players.roster);
        state.away = context.candidate.state.players.away;
        state.entry = context.candidate.state.stage.scene_entry;
        state.tick = context.tick.number();
        state.error = None;
        Ok(())
    }
    fn item<'a>(state: &'a mut Self::State, _: &ReadContext<'_>) -> Self::Item<'a> {
        Offers(state)
    }
    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        std::mem::swap(&mut context.candidate.state.offers, &mut state.book);
        Ok(())
    }
}

/// The local delivery status of an offer's reply.
///
/// ```
/// assert_ne!(thrum::OfferStatus::Waiting, thrum::OfferStatus::Sending);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OfferStatus {
    /// Ready to choose.
    ///
    /// ```
    /// assert_eq!(thrum::OfferStatus::Waiting.to_string(), "Waiting");
    /// ```
    Waiting,
    /// A reply is on its way.
    ///
    /// ```
    /// assert!(thrum::OfferStatus::Sending.to_string().starts_with("Sending"));
    /// ```
    Sending,
    /// No reply remains to be made.
    ///
    /// ```
    /// assert_eq!(thrum::OfferStatus::Taken.to_string(), "Taken");
    /// ```
    Taken,
}

impl std::fmt::Display for OfferStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Waiting => "Waiting",
            Self::Sending => "Sending…",
            Self::Taken => "Taken",
        })
    }
}

/// The local player's current question of this kind. In a picture that several people share, it is
/// that of the first of them who has one, and then the next's.
///
/// ```
/// fn cards(offer: thrum::MyOffer<u32>) { let _ = offer.open(); }
/// ```
pub struct MyOffer<'a, T> {
    book: &'a OfferBook,
    player: Player,
    replies: &'a RefCell<Vec<Reply>>,
    kind: PhantomData<T>,
}

impl<T: Data> MyOffer<'_, T> {
    /// Get an owned view of the current hand.
    ///
    /// ```
    /// fn cards(offer: thrum::MyOffer<u32>) { let _ = offer.open(); }
    /// ```
    pub fn open(&self) -> Option<Pending<T>> {
        self.book.pending(self.player)
    }

    /// Whose question it is.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn cards(offer: MyOffer<u32>, mut ui: Ui) {
    ///     if offer.open().is_some() {
    ///         ui.text(format!("Player {}, choose", offer.player().index() + 1));
    ///     }
    /// }
    /// ```
    pub const fn player(&self) -> Player {
        self.player
    }

    /// Queue the player's chosen value.
    ///
    /// ```
    /// fn choose(mut offer: thrum::MyOffer<u32>) { offer.choose(1); }
    /// ```
    pub fn choose(&mut self, choice: T) {
        if let Some((offer, _)) = self.book.front(self.player, TypeId::of::<T>()) {
            self.replies
                .borrow_mut()
                .push(Reply::new(self.player, offer.id, choice));
        }
    }

    /// Show whether this hand is waiting, sending or taken.
    ///
    /// ```
    /// fn status(offer: thrum::MyOffer<u32>) -> thrum::OfferStatus { offer.status() }
    /// ```
    pub fn status(&self) -> OfferStatus {
        let Some((offer, _)) = self.book.front(self.player, TypeId::of::<T>()) else {
            return OfferStatus::Taken;
        };
        if self
            .replies
            .borrow()
            .iter()
            .chain(self.book.waiting())
            .any(|reply| reply.offer == offer.id && reply.player == self.player)
        {
            OfferStatus::Sending
        } else {
            OfferStatus::Waiting
        }
    }
}

impl<T: Data> FrameArgument for MyOffer<'_, T> {
    type Scratch = ();
    type Item<'a> = MyOffer<'a, T>;
    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<T>(crate::frame::NeedKind::Offer));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Self::Item<'a>> {
        let mut offer = MyOffer {
            book: &context.world.offers,
            player: context.player,
            replies: context.replies,
            kind: PhantomData,
        };
        for friend in &context.input.friends {
            if offer.status() == OfferStatus::Waiting {
                break;
            }
            offer.player = friend.player;
        }
        if offer.status() != OfferStatus::Waiting {
            offer.player = context.player;
        }
        Ok(offer)
    }
}

/// A prepared named function from a scene's deals line.
///
/// ```
/// fn hold(_: thrum::__derive::Deal) {}
/// ```
#[doc(hidden)]
pub struct Deal(pub(crate) Invocation<Vec<ValueRef>>);

/// A function or tuple of functions listed in a scene's deals line.
///
/// ```
/// fn choices() -> [u32; 2] { [1, 2] }
/// thrum::Scene::<()>::default().deals(choices);
/// ```
#[doc(hidden)]
pub trait Deals<M> {
    /// Prepare the functions without calling them.
    ///
    /// ```
    /// use thrum::__derive::Deals;
    /// fn cards() -> [u32; 1] { [2] }
    /// let mut deals = Vec::new();
    /// cards.collect(&mut deals);
    /// assert_eq!(deals.len(), 1);
    /// ```
    fn collect(self, deals: &mut Vec<Deal>);
}

impl<F, M, T, I> Deals<crate::__derive::Function<(M, T, I)>> for F
where
    F: ReadFunction<M, I>,
    T: Data,
    I: IntoIterator<Item = T> + 'static,
{
    fn collect(self, deals: &mut Vec<Deal>) {
        let source = self.schedule();
        deals.push(Deal(Invocation {
            name: source.name,
            identity: source.identity,
            signature: source.signature.clone(),
            stream: source.stream,
            invoke: Box::new(move |context, parts| {
                Ok(source
                    .call(context, parts)?
                    .into_iter()
                    .map(|value| -> ValueRef { Arc::new(value) })
                    .collect())
            }),
        }));
    }
}

macro_rules! tuples {
    ($(($($item:ident $marker:ident $index:tt),+)),+ $(,)?) => {$(
        impl<$($item, $marker),+> Deals<crate::__derive::Group<($($marker,)+)>> for ($($item,)+)
        where $($item: Deals<$marker>,)+
        {
            fn collect(self, deals: &mut Vec<Deal>) { $(self.$index.collect(deals);)+ }
        }
    )+};
}
tuples!((A MA 0, B MB 1), (A MA 0, B MB 1, C MC 2), (A MA 0, B MB 1, C MC 2, D MD 3));
