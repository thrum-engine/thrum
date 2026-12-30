use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use super::{Game, NewGame, TestGame, TestSetup};
use crate::{
    Data, Error, Loaded, PerPlayer, Player, Players, Resource, Result, SaveStatus, SaveType, Slot,
    names::type_name,
    runtime::{AuthorityState, Value, ValueRef},
    save::{Aside, Backend, SlotBytes},
};

#[cfg(feature = "dev")]
mod gone_back;
#[cfg(feature = "multiplayer")]
pub(crate) mod profile;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Game,
    Player,
}

type ConfirmedValue = fn(&AuthorityState, Player) -> Option<&dyn Value>;
#[cfg(all(feature = "multiplayer", thrum_play))]
type Bring = fn(&mut AuthorityState, &dyn Value);
type InitialValue = fn(
    Option<&SlotBytes>,
    &crate::content::Catalog,
    &AuthorityState,
) -> (ValueRef, Result<SlotBytes>, Unread);
/// Why a slot that holds something could not be read.
type Unread = Option<String>;

pub(super) struct Persisted {
    slot: Slot,
    owner: Owner,
    kind: TypeId,
    /// The save type itself, which `kind` holds for each player in a profile.
    saves: TypeId,
    name: &'static str,
    initial: InitialValue,
    confirmed: ConfirmedValue,
    /// Put the value of the player on this machine into their solo world.
    #[cfg(all(feature = "multiplayer", thrum_play))]
    bring: Bring,
    encode: fn(&dyn Value, &crate::content::Catalog) -> Result<SlotBytes>,
    matches: fn(&SlotBytes, &crate::content::Catalog) -> bool,
    is_former: fn(&SlotBytes) -> bool,
    #[cfg(feature = "multiplayer")]
    profile: Option<profile::Spec>,
    #[cfg(feature = "multiplayer")]
    layout: u128,
}

/// Validate all scenes before opening any slot, including scenes entered only after startup.
pub(super) fn check_progress<'a>(
    persisted: &[Persisted],
    resources: impl Iterator<Item = &'a ValueRef>,
) -> Result {
    if persisted.is_empty() {
        return Ok(());
    }
    let mut names = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    let declared = resources.map(|value| value.id()).collect::<BTreeSet<_>>();
    for entry in persisted {
        entry.slot.check()?;
        if !names.insert(entry.slot.name().to_ascii_lowercase())
            || !kinds.insert(entry.kind)
            || declared.contains(&entry.kind)
            || declared.contains(&entry.saves)
        {
            return Err(Error::invalid(
                entry.name,
                "duplicate saved slot or world resource",
            ));
        }
    }
    Ok(())
}

#[cfg(feature = "multiplayer")]
pub(super) fn profiles(persisted: &[Persisted]) -> Vec<profile::Spec> {
    persisted.iter().filter_map(|entry| entry.profile).collect()
}

impl Persisted {
    pub(super) const fn kind(&self) -> TypeId {
        self.kind
    }

    /// The type of the value the slot keeps.
    pub(super) const fn saves(&self) -> TypeId {
        self.saves
    }

    fn new<T: SaveType + Resource + Default>(slot: Slot, owner: Owner) -> Self {
        let (initial, confirmed): (InitialValue, ConfirmedValue) = if owner == Owner::Player {
            (player_value::<T>, |state, player| {
                let profile = state.resources.get::<PerPlayer<T>>()?;
                Some(profile.get(player)?)
            })
        } else {
            (game_value::<T>, |state, _| {
                Some(state.resources.get::<T>()?)
            })
        };
        Self {
            slot,
            owner,
            kind: if owner == Owner::Game {
                TypeId::of::<T>()
            } else {
                TypeId::of::<PerPlayer<T>>()
            },
            saves: TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
            initial,
            confirmed,
            #[cfg(all(feature = "multiplayer", thrum_play))]
            bring: if owner == Owner::Player {
                |state, value| {
                    if let Some(profile) = state.resources.get_mut::<PerPlayer<T>>()
                        && let Some(own) = profile.get_mut(Player::FIRST)
                    {
                        value.copy_to(own);
                    }
                }
            } else {
                |state, value| {
                    if let Some(saved) = state.resources.get_mut::<T>() {
                        value.copy_to(saved);
                    }
                }
            },
            encode: |value, content| {
                SlotBytes::checked(
                    value.any().downcast_ref::<T>().expect("typed progress"),
                    content,
                    None,
                    crate::Tick::test(0),
                )
            },
            matches: |bytes, content| matches!(bytes.read::<T>(content), Loaded::Ready(_)),
            is_former: SlotBytes::is_former::<T>,
            #[cfg(feature = "multiplayer")]
            profile: (owner == Owner::Player).then(|| profile::Spec::of::<T>(slot)),
            #[cfg(feature = "multiplayer")]
            layout: T::LAYOUT,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn match_descriptor(&self) -> (&str, &str, u128, bool) {
        (
            self.slot.name(),
            self.name,
            self.layout,
            self.owner == Owner::Player,
        )
    }
}

fn initial<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
) -> (T, Unread) {
    match bytes.map(|value| value.read::<T>(content)) {
        Some(Loaded::Ready(value)) => (value, None),
        Some(Loaded::Failed(why)) => (T::default(), Some(why)),
        Some(Loaded::Newer { version }) => (
            T::default(),
            Some(format!(
                "a newer version of the game wrote it, save version {version}"
            )),
        ),
        Some(Loaded::Missing | Loaded::Loading) | None => (T::default(), None),
    }
}

fn game_value<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
    _: &AuthorityState,
) -> (ValueRef, Result<SlotBytes>, Unread) {
    let (value, unread) = initial::<T>(bytes, content);
    let bytes = SlotBytes::encode(&value);
    (Arc::new(value), bytes, unread)
}

fn player_value<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
    state: &AuthorityState,
) -> (ValueRef, Result<SlotBytes>, Unread) {
    let (value, unread) = initial::<T>(bytes, content);
    let bytes = SlotBytes::encode(&value);
    let mut profile = PerPlayer::<T>::default();
    Data::update_players(&mut profile, Players(&state.players.roster), true);
    if let Some(local) = profile.get_mut(Player::FIRST) {
        *local = value;
    }
    (Arc::new(profile), bytes, unread)
}

#[derive(Default)]
pub(super) struct Setup {
    pub(super) backend: Backend,
    /// What slots hold that the backend does not keep.
    held: StartingValues,
    fixtures: Vec<(Target, Result<SlotBytes>)>,
    /// What this machine keeps of the player's options, for the world to begin with.
    pub(super) options: serde_json::Map<String, serde_json::Value>,
}

/// Where a test's fixture goes.
#[derive(Clone, Copy)]
enum Target {
    Slot(Slot),
    /// The slot of the resource that is this type, or else of the one that reads it.
    Resource(Owner, Option<TypeId>),
}

pub(super) type StartingValues = BTreeMap<String, SlotBytes>;

/// A viewer borrows a read-only publication. It cannot reach a file, an async
/// writer, a validation callback on the world, or undo storage.
#[derive(Default)]
pub(crate) struct SaveView {
    slots: Arc<Slots>,
    allowed: Vec<TypeId>,
}

impl SaveView {
    pub(crate) fn allowed(&self, kind: TypeId) -> bool {
        self.allowed.contains(&kind)
    }
    pub(crate) fn slot_bytes(&self, slot: Slot) -> Result<Option<&SlotBytes>> {
        self.slots.read(slot)
    }
    pub(crate) fn status(&self, slot: Slot) -> SaveStatus {
        self.slots
            .status
            .get(slot.name())
            .cloned()
            .unwrap_or_default()
    }
}

/// A change copies the directory only if a viewer still has the previous publication.
#[derive(Default, Clone)]
struct Slots {
    bytes: BTreeMap<String, Arc<SlotBytes>>,
    errors: BTreeMap<String, String>,
    status: BTreeMap<String, SaveStatus>,
    unavailable: Option<String>,
}

impl Slots {
    fn revert(&mut self, name: &str, previous: Option<Arc<SlotBytes>>) {
        if let Some(bytes) = previous {
            self.bytes.insert(name.into(), bytes);
        } else {
            self.bytes.remove(name);
        }
    }
    fn open(backend: &Backend, held: StartingValues) -> Self {
        let mut slots = Self::default();
        let result = backend.load(|slot, value| match value {
            Ok(bytes) => {
                slots.bytes.insert(slot.into(), Arc::new(bytes));
            }
            Err(why) => {
                slots.errors.insert(slot.into(), why.why());
            }
        });
        if let Err(why) = result {
            slots.unavailable = Some(why.why());
        }
        for (name, value) in held {
            slots.bytes.insert(name, Arc::new(value));
        }
        slots
    }
    fn read(&self, slot: Slot) -> Result<Option<&SlotBytes>> {
        slot.check()?;
        if let Some(value) = self.bytes.get(slot.name()) {
            return Ok(Some(value.as_ref()));
        }
        if let Some(message) = self.errors.get(slot.name()).or(self.unavailable.as_ref()) {
            return Err(Error::invalid(slot.name(), message));
        }
        Ok(None)
    }
}

#[derive(Default)]
pub(crate) struct Storage {
    content: Arc<crate::content::Catalog>,
    backend: Backend,
    slots: Arc<Slots>,
    writing: BTreeMap<String, PendingWrite>,
    /// The value each progress slot was last given.
    observed: Vec<Option<Box<dyn Value>>>,
    /// Progress slots the next confirmed tick writes even when their value has not changed.
    again: BTreeSet<usize>,
    persisted: Arc<[Persisted]>,
    /// Input values from before any of the first scene's entry rules.
    pub(super) starting: StartingValues,
    undo: Vec<Undo>,
    /// Slots already looked at for contents this game cannot read.
    looked_at: BTreeSet<&'static str>,
    /// What to say, each once, of player files that could not be read or written.
    notices: Vec<String>,
    #[cfg(feature = "dev")]
    gone_back: gone_back::GoneBack,
}

/// New requests replace the tick but carry the last observed contents forward.
/// A backend can report a newer durable value when the write finishes.
struct PendingWrite {
    tick: u64,
    before: Option<Arc<SlotBytes>>,
}

struct Undo {
    tick: u64,
    slot: Slot,
    before: Option<Arc<SlotBytes>>,
    status: Option<SaveStatus>,
}

impl Setup {
    /// Give an independent seed its own backend state, preserving any explicit fixtures.
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn for_trial(&self) -> Result<Self> {
        let fixtures = self
            .fixtures
            .iter()
            .map(|(where_to, held)| {
                let bytes = held
                    .as_ref()
                    .map_err(|why| Error::invalid("trial save fixture", why.to_string()))?;
                Ok((*where_to, Ok(bytes.clone())))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            backend: self.backend.clone(),
            held: self.held.clone(),
            fixtures,
            options: self.options.clone(),
        })
    }

    pub(super) fn start(
        self,
        persisted: Arc<[Persisted]>,
        shared: &[crate::settings::Shared],
        state: &mut AuthorityState,
        content: &Arc<crate::content::Catalog>,
    ) -> Result<Storage> {
        let mut storage = Storage {
            content: Arc::clone(content),
            slots: Arc::new(Slots::open(&self.backend, self.held)),
            backend: self.backend,
            persisted,
            ..Storage::default()
        };
        for (target, bytes) in self.fixtures {
            let bytes = bytes?;
            let slot = match target {
                Target::Slot(slot) => slot,
                Target::Resource(owner, kind)
                    if let Some(saved) = storage
                        .persisted
                        .iter()
                        .find(|saved| saved.owner == owner && Some(saved.saves) == kind) =>
                {
                    saved.slot
                }
                Target::Resource(owner, _) => {
                    let mut found = storage
                        .persisted
                        .iter()
                        .filter(|saved| saved.owner == owner && (saved.matches)(&bytes, content));
                    let saved = found
                        .next()
                        .or_else(|| {
                            // A fixture whose validator refuses it may still be put in the
                            // only slot of that owner, to exercise startup's default path.
                            let mut owners = storage
                                .persisted
                                .iter()
                                .filter(|entry| entry.owner == owner);
                            owners.next().filter(|_| owners.next().is_none())
                        })
                        .ok_or_else(|| {
                            Error::invalid("save fixture", "no compatible registration")
                        })?;
                    if found.next().is_some() {
                        return Err(Error::invalid(
                            "save fixture",
                            "more than one registration matches",
                        ));
                    }
                    saved.slot
                }
            };
            slot.check()?;
            Arc::make_mut(&mut storage.slots)
                .bytes
                .insert(slot.name().into(), Arc::new(bytes));
        }
        for entry in storage.persisted.iter() {
            if state.resources.types().contains(&entry.kind) {
                return Err(Error::invalid(
                    entry.name,
                    "duplicate saved slot or world resource",
                ));
            }
            let held = storage.slot_bytes(entry.slot);
            let (value, input, unread) =
                (entry.initial)(held.as_ref().ok().and_then(Option::as_ref), content, state);
            if let Some(why) = held.as_ref().err().map(Error::why).or(unread) {
                storage
                    .notices
                    .push(unreadable(&storage.backend, entry.slot, &why));
            }
            storage.looked_at.insert(entry.slot.name());
            state.resources.install(value.as_ref(), false);
            storage.starting.insert(entry.slot.name().into(), input?);
            // A slot an earlier Thrum wrote is written again in today's layout by the first confirmed tick.
            let former = matches!(&held, Ok(Some(held)) if (entry.is_former)(held));
            if former {
                storage.again.insert(storage.observed.len());
            }
            storage
                .observed
                .push((entry.confirmed)(state, Player::FIRST).map(Value::copy_box));
        }
        // Beside the slots, so that a recording begins with the options its player had.
        for option in shared.iter().filter(|setting| setting.is_option()) {
            let slot = format!("option {}", option.name);
            let chosen = match storage.slots.bytes.get(&slot) {
                Some(recorded) => (option.decode)(&recorded.0, content.as_ref()).ok(),
                None => option.chosen_in(&state.resources, &self.options),
            };
            if let Some(value) = chosen
                && let Some(bytes) = crate::data::value::encode(value.as_ref())
            {
                state.resources.install(value.as_ref(), false);
                storage.starting.insert(slot, SlotBytes(bytes));
            }
        }
        Ok(storage)
    }

    pub(super) fn replay(values: StartingValues) -> Self {
        Self {
            backend: Backend::Replay,
            held: values,
            ..Self::default()
        }
    }
}

/// Have the slot's contents kept when it is next written, and word the notice of it.
fn unreadable(backend: &Backend, slot: Slot, why: &str) -> String {
    let kept = backend
        .keep_aside(slot, Aside::Unreadable)
        .map_or_else(String::new, |name| {
            format!(" It is kept as {name} when the game next saves that slot.")
        });
    format!(
        "T0314: save slot \"{}\": this game cannot read what it holds, so play goes on without it: {why}.{kept}",
        slot.name()
    )
}

impl Storage {
    pub(super) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The slots for the next build of the running game to start on, with writes still on their way.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(super) fn hand_on(&self) -> Setup {
        Setup {
            backend: self.backend.clone(),
            held: self
                .slots
                .bytes
                .iter()
                .map(|(name, data)| (name.clone(), data.as_ref().clone()))
                .collect(),
            ..Setup::default()
        }
    }

    /// Go on telling what became of the writes the build before asked for.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(super) fn carry_on(&mut self, from: &mut Self) {
        let slots = Arc::make_mut(&mut self.slots);
        for (slot, status) in std::mem::take(&mut Arc::make_mut(&mut from.slots).status) {
            slots.status.entry(slot).or_insert(status);
        }
        for (slot, mut pending) in std::mem::take(&mut from.writing) {
            if let Some(newer) = self.writing.get(&slot) {
                pending.tick = newer.tick;
            }
            self.writing.insert(slot, pending);
        }
        self.notices.append(&mut from.notices);
        self.gone_back.follow(&mut from.gone_back);
    }

    /// Before a slot's first write, look at what it holds. `read` says why this game cannot use it.
    fn look_at(&mut self, slot: Slot, read: impl FnOnce(&SlotBytes) -> Result) {
        if slot.check().is_err() || !self.looked_at.insert(slot.name()) {
            return;
        }
        let held = self.slot_bytes(slot);
        if let Err(why) = held.and_then(|held| held.as_ref().map_or(Ok(()), read)) {
            self.notices
                .push(unreadable(&self.backend, slot, &why.why()));
        }
    }

    pub(crate) fn status(&self, slot: Slot) -> SaveStatus {
        self.slots
            .status
            .get(slot.name())
            .cloned()
            .unwrap_or_default()
    }
    pub(crate) fn fail(&mut self, slot: &str, error: impl Into<String>) {
        Arc::make_mut(&mut self.slots)
            .status
            .insert(slot.into(), SaveStatus::Failed(error.into()));
    }
    pub(super) fn is_replay(&self) -> bool {
        matches!(self.backend, Backend::Replay)
    }

    /// Keep bytes in a slot of the target's storage and in memory. A failed write
    /// is reported in the slot's status later and the bytes are still kept in memory.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn keep_bytes(&mut self, slot: Slot, bytes: Vec<u8>) {
        let bytes = SlotBytes(bytes);
        self.backend.write(slot, &bytes);
        Arc::make_mut(&mut self.slots)
            .bytes
            .insert(slot.name().into(), Arc::new(bytes));
    }

    fn checkpoint(&self, slot: Slot) -> Result {
        slot.check()?;
        if self
            .persisted
            .iter()
            .any(|entry| entry.slot.name().eq_ignore_ascii_case(slot.name()))
        {
            return Err(Error::invalid(
                slot.name(),
                "this slot belongs to saved progress",
            ));
        }
        Ok(())
    }

    pub(crate) fn slot_bytes(&self, slot: Slot) -> Result<Option<SlotBytes>> {
        Ok(self.slots.read(slot)?.cloned())
    }

    pub(super) fn write(&mut self, slot: Slot, bytes: Result<SlotBytes>, tick: u64) -> bool {
        if matches!(self.backend, Backend::Replay) {
            return false;
        }
        let result = bytes.and_then(|bytes| {
            slot.check()?;
            #[cfg(feature = "dev")]
            self.keep_what_came_later(slot);
            self.backend.write(slot, &bytes);
            Ok(bytes)
        });
        let (status, success) = match result {
            Ok(bytes) => {
                let slots = Arc::make_mut(&mut self.slots);
                let before = slots.bytes.insert(slot.name().into(), Arc::new(bytes));
                if matches!(self.backend, Backend::Memory) {
                    let status = slots.status.get(slot.name()).cloned();
                    self.undo.push(Undo {
                        tick,
                        slot,
                        before,
                        status,
                    });
                    (SaveStatus::Written { at: tick }, true)
                } else if self.backend.asynchronous() {
                    self.writing
                        .entry(slot.name().into())
                        .and_modify(|pending| pending.tick = tick)
                        .or_insert(PendingWrite { tick, before });
                    (SaveStatus::Writing, true)
                } else {
                    (SaveStatus::Written { at: tick }, true)
                }
            }
            Err(error) => (SaveStatus::Failed(error.to_string()), false),
        };
        Arc::make_mut(&mut self.slots)
            .status
            .insert(slot.name().into(), status);
        success
    }

    /// Take the results of the writes that ended.
    fn poll(&mut self) {
        for (slot, result) in self.backend.completed() {
            let pending = self.writing.remove(&slot);
            let status = match result {
                Ok(()) => SaveStatus::Written {
                    at: pending.map_or(0, |write| write.tick),
                },
                Err(failure) => {
                    if let Some(write) = pending {
                        let durable = failure.published.map(Arc::new).or(write.before);
                        Arc::make_mut(&mut self.slots).revert(&slot, durable);
                    }
                    // The next confirmed tick writes it again.
                    if let Some(index) = self
                        .persisted
                        .iter()
                        .position(|entry| entry.slot.name() == slot)
                    {
                        self.again.insert(index);
                    }
                    SaveStatus::Failed(failure.reason)
                }
            };
            Arc::make_mut(&mut self.slots).status.insert(slot, status);
        }
    }

    pub(super) fn confirmed(&mut self, state: &AuthorityState, tick: u64, oldest: u64) {
        self.confirmed_for(state, tick, oldest, true, Some(Player::FIRST));
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn local_profile_fixtures(&self) -> Vec<(Slot, SlotBytes)> {
        self.persisted
            .iter()
            .filter(|entry| entry.owner == Owner::Player)
            .filter_map(|entry| {
                self.slot_bytes(entry.slot)
                    .ok()
                    .flatten()
                    .map(|bytes| (entry.slot, bytes))
            })
            .collect()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn confirmed_match(
        &mut self,
        state: &AuthorityState,
        tick: u64,
        oldest: u64,
        host: bool,
        local: Option<Player>,
    ) {
        self.confirmed_for(state, tick, oldest, host, local);
    }

    fn confirmed_for(
        &mut self,
        state: &AuthorityState,
        tick: u64,
        oldest: u64,
        game: bool,
        local: Option<Player>,
    ) {
        if matches!(self.backend, Backend::Replay) {
            return;
        }
        self.poll();
        #[cfg(feature = "dev")]
        self.play_on();
        for index in 0..self.persisted.len() {
            let Some(value) = self.unsaved(index, state, game, local) else {
                continue;
            };
            let entry = &self.persisted[index];
            let failed = self.slots.status.get(entry.slot.name()).cloned();
            let slot = entry.slot;
            if self.write(slot, (entry.encode)(value, &self.content), tick) {
                self.observed[index] = Some(value.copy_box());
                self.again.remove(&index);
                // A failure stays on show until a write succeeds, not only until the next is tried.
                if self.backend.asynchronous()
                    && let Some(failed @ SaveStatus::Failed(_)) = failed
                {
                    Arc::make_mut(&mut self.slots)
                        .status
                        .insert(slot.name().into(), failed);
                }
            }
        }
        let discard = self.undo.partition_point(|entry| entry.tick < oldest);
        self.undo.drain(..discard);
    }

    /// Give a solo world from before a match the progress this player made in it, so no slot goes back.
    #[cfg(all(feature = "multiplayer", thrum_play))]
    pub(super) fn bring_progress(&mut self, state: &mut AuthorityState) {
        for (entry, last) in self.persisted.iter().zip(&self.observed) {
            if let Some(last) = last {
                (entry.bring)(state, last.as_ref());
            }
        }
        // The ticks of the match are not the solo world's, so it cannot rewind into them.
        self.undo.clear();
    }

    /// The value that a slot has yet to be given of this world, for a game's own slot or a player's.
    fn unsaved<'a>(
        &self,
        index: usize,
        state: &'a AuthorityState,
        game: bool,
        local: Option<Player>,
    ) -> Option<&'a dyn Value> {
        let entry = &self.persisted[index];
        let player = match entry.owner {
            Owner::Game if game => Player::FIRST,
            Owner::Player => local?,
            Owner::Game => return None,
        };
        let value = (entry.confirmed)(state, player)?;
        let last = self.observed[index].as_ref();
        let known = last.is_some_and(|last| value.equals(last.as_ref()));
        (self.again.contains(&index) || !known).then_some(value)
    }

    /// Whether playing this game writes what somebody keeps.
    #[cfg(feature = "dev")]
    pub(super) fn writes_slots(&self) -> bool {
        !self.persisted.is_empty() && self.is_live()
    }

    fn is_live(&self) -> bool {
        !matches!(self.backend, Backend::Memory | Backend::Replay)
    }

    pub(super) fn check_rewind(&self) -> Result {
        // With the tools, slots that were written keep what they hold, as `gone_back` has it.
        if cfg!(feature = "dev") || self.persisted.is_empty() || !self.is_live() {
            Ok(())
        } else {
            Err(Error::invalid(
                "save slots",
                "cannot rewind a game with live storage",
            ))
        }
    }

    pub(super) fn rewind(&mut self, state: &AuthorityState, tick: u64) -> Result {
        self.check_rewind()?;
        #[cfg(feature = "dev")]
        if self.is_live() {
            self.go_over(state, tick);
            self.play_on();
            return Ok(());
        }
        while self.undo.last().is_some_and(|undo| undo.tick > tick) {
            let undo = self.undo.pop().expect("last undo");
            Arc::make_mut(&mut self.slots).revert(undo.slot.name(), undo.before);
            if let Some(status) = undo.status {
                Arc::make_mut(&mut self.slots)
                    .status
                    .insert(undo.slot.name().into(), status);
            } else {
                Arc::make_mut(&mut self.slots)
                    .status
                    .remove(undo.slot.name());
            }
        }
        self.observe(state);
        Ok(())
    }

    /// Take the progress in this world for what the slots were last given, so that only a change is written.
    fn observe(&mut self, state: &AuthorityState) {
        for (entry, last) in self.persisted.iter().zip(&mut self.observed) {
            *last = (entry.confirmed)(state, Player::FIRST).map(Value::copy_box);
        }
    }
}

macro_rules! progress {
    ($game:ty, $description:tt) => {
        impl $game {
            /// Read a game resource from this slot at startup and persist committed changes.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save, Default)] struct Records(u32);
            /// let _game = Game::new("Ship").saved::<Records>(Slot::new("records"));
            /// ```
            pub fn saved<T: SaveType + Resource + Default>(mut self, slot: Slot) -> Self {
                self.$description
                    .persisted
                    .push(Persisted::new::<T>(slot, Owner::Game));
                self
            }

            /// Register each player's own progress as a `PerPlayer<T>` game resource.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save, Default)] struct Best(u32);
            /// let _game = Game::new("Ship").profile::<Best>(Slot::new("progress"));
            /// ```
            pub fn profile<T: SaveType + Resource + Default>(mut self, slot: Slot) -> Self {
                self.$description
                    .persisted
                    .push(Persisted::new::<T>(slot, Owner::Player));
                self
            }
        }
    };
}

progress!(Game, description);
progress!(NewGame, 0);

impl TestSetup {
    /// Put a version of a save type in a test's slot.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// let _setup = Game::new("Ship").scene(|_: &mut Scene| {}).test_setup()
    ///     .with_save(Slot::AUTO, Checkpoint(2));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_save(mut self, slot: Slot, value: impl SaveType) -> Self {
        self.game
            .description
            .save_setup
            .fixtures
            .push((Target::Slot(slot), SlotBytes::encode(&value)));
        self
    }

    /// Put raw file bytes in a test slot, for damage or compatibility tests.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _setup = Game::new("Ship").scene(|_: &mut Scene| {}).test_setup()
    ///     .with_save_bytes(Slot::AUTO, b"damaged".to_vec());
    /// ```
    pub fn with_save_bytes(mut self, slot: Slot, bytes: Vec<u8>) -> Self {
        self.game
            .description
            .save_setup
            .fixtures
            .push((Target::Slot(slot), Ok(SlotBytes(bytes))));
        self
    }

    /// Supply the starting slot value of a saved resource.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Points(u32);
    /// let _setup = Game::new("Ship").saved::<Points>(Slot::new("points"))
    ///     .scene(|_: &mut Scene| {}).test_setup().with_saved(Points(1));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_saved(mut self, value: impl SaveType) -> Self {
        self.game.description.save_setup.fixtures.push((
            Target::Resource(Owner::Game, Some(Any::type_id(&value))),
            SlotBytes::encode(&value),
        ));
        self
    }

    /// Supply the starting slot value of the local player's profile.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Best(u32);
    /// let _setup = Game::new("Ship").profile::<Best>(Slot::new("best"))
    ///     .scene(|_: &mut Scene| {}).test_setup().with_profile(Best(2));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_profile(mut self, value: impl SaveType) -> Self {
        self.add_profile_fixture(SlotBytes::encode(&value), Some(Any::type_id(&value)));
        self
    }

    pub(super) fn add_profile_fixture(&mut self, bytes: Result<SlotBytes>, kind: Option<TypeId>) {
        self.game
            .description
            .save_setup
            .fixtures
            .push((Target::Resource(Owner::Player, kind), bytes));
    }
}

impl TestGame {
    /// Read a slot through the same version chain as the running game.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn look(game: &thrum::TestGame) -> Loaded<Checkpoint> { game.slot(Slot::AUTO) }
    /// ```
    pub fn slot<T: SaveType>(&self, slot: Slot) -> Loaded<T> {
        match self.session.saves().storage.slot_bytes(slot) {
            Ok(Some(bytes)) => bytes.read_at(
                &self.definition.program().content,
                Some(&self.definition.program().prefabs),
                self.save_tick(),
            ),
            Ok(None) => Loaded::Missing,
            Err(error) => Loaded::Failed(error.why()),
        }
    }

    /// Read the encoded bytes of a test slot for a compatibility fixture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Ship").scene(|_: &mut Scene| {}).test()?;
    /// assert_eq!(game.save_bytes(Slot::AUTO)?, None);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    /// # Errors
    /// The slot name or the file could not be read.
    pub fn save_bytes(&self, slot: Slot) -> Result<Option<Vec<u8>>> {
        self.session
            .saves()
            .storage
            .slot_bytes(slot)
            .map(|bytes| bytes.map(|bytes| bytes.0))
    }

    /// Read a saved game resource from the committed world.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Points(u32);
    /// fn points(game: &thrum::TestGame) -> Result<&Points> { game.saved() }
    /// ```
    /// # Errors
    /// The resource is not active.
    pub fn saved<T: SaveType + Resource>(&self) -> Result<&T> {
        self.session
            .world()
            .state()
            .resources
            .get::<T>()
            .ok_or_else(|| Error::invalid(type_name::<T>(), "resource is not active"))
    }

    /// Read the committed profile for one player's stay.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Best(u32);
    /// fn best(game: &thrum::TestGame) -> Result<&Best> { game.profile(Player::FIRST) }
    /// ```
    /// # Errors
    /// The profile is not registered, or the stay is not present.
    pub fn profile<T: SaveType + Resource + Default>(&self, player: Player) -> Result<&T> {
        self.session
            .world()
            .state()
            .resources
            .get::<PerPlayer<T>>()
            .and_then(|profiles| profiles.get(player))
            .ok_or_else(|| Error::invalid(type_name::<T>(), "player has no current profile"))
    }
}

use crate::{
    RulesModule, SceneType,
    rule::{Invocation, ReadFunction, access::Column},
    save::params::{RestoredValue, SaveRequest},
};

pub(super) struct Capture {
    kind: TypeId,
    name: &'static str,
    reader: Arc<Invocation<Captured>>,
    condition: Option<Arc<Invocation<bool>>>,
    decoder: Decoder,
    columns: Vec<Column>,
}

struct Captured {
    value: RestoredValue,
    encode: fn(
        &RestoredValue,
        &crate::content::Catalog,
        &crate::prefab::Catalog,
        crate::Tick,
    ) -> Result<SlotBytes>,
}

#[derive(Clone, Copy)]
pub(crate) struct Decoder {
    pub(crate) name: &'static str,
    #[cfg(feature = "multiplayer")]
    pub(crate) layout: u128,
    pub(crate) max: usize,
    pub(crate) read: fn(
        &SlotBytes,
        &crate::content::Catalog,
        &crate::prefab::Catalog,
        crate::Tick,
    ) -> Result<RestoredValue>,
}

impl Decoder {
    pub(super) fn of<T: SaveType>() -> Self {
        Self {
            name: crate::names::registered::<T>(),
            #[cfg(feature = "multiplayer")]
            layout: T::LAYOUT,
            max: T::MAX_BYTES + crate::save::HEADER_BYTES,
            read: |bytes, content, prefabs, tick| match bytes.read_at::<T>(
                content,
                Some(prefabs),
                tick,
            ) {
                Loaded::Ready(value) => Ok(Arc::new(value)),
                Loaded::Newer { version } => Err(Error::invalid(
                    type_name::<T>(),
                    format!("newer save version {version}"),
                )),
                Loaded::Failed(why) => Err(Error::invalid(type_name::<T>(), why)),
                _ => Err(Error::invalid(type_name::<T>(), "save is unavailable")),
            },
        }
    }
}

impl Capture {
    /// What the capture and its condition read.
    pub(super) fn signatures(&self) -> Vec<crate::rule::access::Signature> {
        let reader = self.reader.signature.clone();
        let condition = self
            .condition
            .as_ref()
            .map(|condition| condition.signature.clone());
        std::iter::once(reader).chain(condition).collect()
    }

    fn new<M, T: SaveType>(capture: impl ReadFunction<M, T>) -> Self {
        let Invocation {
            name,
            signature,
            stream,
            identity,
            invoke: captured,
        } = capture.schedule();
        let mut columns = Vec::new();
        T::__kept_columns(&mut columns);
        Self {
            kind: TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
            columns,
            reader: Arc::new(Invocation {
                name,
                signature,
                stream,
                identity,
                invoke: Box::new(move |context, parts| {
                    let value = captured(context, parts)?;
                    Ok(Captured {
                        value: Arc::new(value),
                        encode: |value, content, prefabs, tick| {
                            SlotBytes::checked(
                                value.downcast_ref::<T>().expect("typed save"),
                                content,
                                Some(prefabs),
                                tick,
                            )
                        },
                    })
                }),
            }),
            condition: None,
            decoder: Decoder::of::<T>(),
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn match_descriptor(
        &self,
    ) -> (&str, u128, usize, &'static str, Option<&'static str>) {
        let reader = self.reader.name;
        let condition = self.condition.as_ref().map(|cond| cond.name);
        (
            self.decoder.name,
            self.decoder.layout,
            self.decoder.max,
            reader,
            condition,
        )
    }
}

pub(super) fn check_captures(
    captures: &[Capture],
    module: Option<RulesModule>,
    columns: &mut Vec<Column>,
) -> Result<Vec<Decoder>> {
    fn check<O>(
        callback: &Invocation<O>,
        module: Option<RulesModule>,
        route: &str,
        columns: &mut Vec<Column>,
    ) -> Result {
        if let Some(module) = module {
            callback.check_module(module, route)?;
        }
        callback.random_identity()?;
        callback.signature.validate_route(callback.name, route)?;
        for (column, _) in callback.signature.columns() {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
        Ok(())
    }
    let mut decoders = Vec::new();
    for capture in captures {
        if captures
            .iter()
            .filter(|other| other.kind == capture.kind)
            .count()
            != 1
        {
            return Err(Error::invalid(
                capture.name,
                "each save type has exactly one capture",
            ));
        }
        check(&capture.reader, module, "save capture", columns)?;
        if let Some(condition) = &capture.condition {
            check(condition, module, "save condition", columns)?;
        }
        for &column in &capture.columns {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
        decoders.push(capture.decoder);
    }
    Ok(decoders)
}

macro_rules! captures {
    ($game:ty, $description:tt) => {
        impl $game {
            /// Register the read-only capture for one save type.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save)] struct Checkpoint(u32);
            /// fn capture() -> Checkpoint { Checkpoint(2) }
            /// let _game = Game::new("Ship").save(capture);
            /// ```
            pub fn save<T: SaveType, M>(mut self, capture: impl ReadFunction<M, T>) -> Self {
                self.$description.captures.push(Capture::new(capture));
                self
            }

            /// Register a capture with a shared condition for rule and frame requests.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save)] struct Checkpoint(u32);
            /// fn capture() -> Checkpoint { Checkpoint(2) }
            /// fn allowed() -> bool { true }
            /// let _game = Game::new("Ship").save_if(capture, allowed);
            /// ```
            pub fn save_if<T: SaveType, M, N>(
                mut self,
                capture: impl ReadFunction<M, T>,
                condition: impl ReadFunction<N, bool>,
            ) -> Self {
                let mut capture = Capture::new(capture);
                capture.condition = Some(Arc::new(condition.schedule()));
                self.$description.captures.push(capture);
                self
            }
        }
    };
}

captures!(Game, description);
captures!(NewGame, 0);

impl TestGame {
    fn save_tick(&self) -> crate::Tick {
        let state = self.session.world().state();
        let rate = self.definition.program().rate();
        crate::Tick {
            number: crate::TickNumber(state.tick_number(self.session.world().tick())),
            rate,
            scene_entered: crate::TickNumber(state.stage.scene_entered),
            phase_time: state.stage.phase_clock.time(rate),
        }
    }

    fn invoke_save<O: Send + 'static>(&mut self, callback: Arc<Invocation<O>>) -> Result<O> {
        self.run_invocation(Invocation {
            name: callback.name,
            signature: callback.signature.clone(),
            stream: callback.stream,
            identity: callback.identity,
            invoke: Box::new(move |context, parts| callback.call(context, parts)),
        })
    }

    fn capture_for(&mut self, kind: TypeId, name: &'static str) -> Result<Captured> {
        let callback = self
            .definition
            .captures()
            .iter()
            .find(|capture| capture.kind == kind)
            .map(|capture| Arc::clone(&capture.reader))
            .ok_or_else(|| Error::invalid(name, "register its save capture before play"))?;
        self.invoke_save(callback)
    }

    /// Take a read-only capture at the current committed tick, without writing a slot.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn capture() -> Checkpoint { Checkpoint(2) }
    /// let mut game = Game::new("Ship").save(capture).scene(|_: &mut Scene| {}).test()?;
    /// assert_eq!(game.save::<Checkpoint>()?.0, 2);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    /// # Errors
    /// The save type has no capture or a capture parameter is unavailable.
    pub fn save<T: SaveType>(&mut self) -> Result<T> {
        let captured = self.capture_for(TypeId::of::<T>(), crate::names::registered::<T>())?;
        Arc::downcast::<T>(captured.value)
            .map(|value| (*value).clone())
            .map_err(|_| Error::invalid(type_name::<T>(), "capture returned another save type"))
    }

    pub(super) fn prepare_save_picture(&mut self) {
        self.session.saves_mut().storage.poll();
        self.report_notices();
        self.screens.active_mut().saves_mut().slots =
            Arc::clone(&self.session.saves().storage.slots);
        self.screens.active_mut().saves_mut().allowed.clear();
        if self.session.saves().storage.is_replay() {
            return;
        }
        for index in 0..self.definition.captures().len() {
            let Capture {
                kind, condition, ..
            } = &self.definition.captures()[index];
            let kind = *kind;
            if condition
                .clone()
                .is_none_or(|f| self.invoke_save(f).unwrap_or(false))
            {
                self.screens.active_mut().saves_mut().allowed.push(kind);
            }
        }
    }

    /// Rebuild the test fixture at this exact endpoint. Replaying a retained
    /// tick has no permission to write an external file.
    pub(super) fn settle_replay(&mut self, saves: &[SaveRequest]) {
        if matches!(self.session.saves().storage.backend, Backend::Memory) {
            self.settle_saves(saves);
            self.report_notices();
        }
    }

    /// Write what the tick that was just made saved, unless that tick was made before.
    pub(super) fn settle_saves(&mut self, requests: &[SaveRequest]) {
        let tick = self.session.world().tick();
        #[cfg(feature = "dev")]
        if self.went_as_it_did() {
            self.session.saves_mut().storage.poll();
            let (live, storage) = self.session.checkpoint();
            return storage.go_over(live.state(), tick);
        }
        self.save_committed_requests(requests);
        let oldest = self.session.world().oldest_tick();
        let (live, storage) = self.session.checkpoint();
        storage.confirmed(live.state(), tick, oldest);
    }

    pub(super) fn save_committed_requests(&mut self, requests: &[SaveRequest]) {
        #[cfg(feature = "dev")]
        if self.stands_in_the_past() {
            return;
        }
        if self.session.saves().storage.is_replay() {
            return;
        }
        let tick = self.session.world().tick();
        let clock = self.save_tick();
        for request in requests {
            if let Err(why) = self.session.saves().storage.checkpoint(request.slot) {
                self.session
                    .saves_mut()
                    .storage
                    .fail(request.slot.name(), why.to_string());
                continue;
            }
            let condition = self
                .definition
                .captures()
                .iter()
                .find(|capture| capture.kind == request.kind)
                .and_then(|capture| capture.condition.clone());
            if condition.is_some_and(|f| !self.invoke_save(f).unwrap_or(false)) {
                continue;
            }
            let encoded = self
                .capture_for(request.kind, request.name)
                .and_then(|captured| {
                    let program = self.definition.program();
                    (captured.encode)(&captured.value, &program.content, &program.prefabs, clock)
                });
            let bytes = match encoded {
                Ok(bytes) => bytes,
                Err(why) => {
                    self.session
                        .saves_mut()
                        .storage
                        .fail(request.slot.name(), why.to_string());
                    continue;
                }
            };
            // Any save type of the game may hold the slot: only what none of them can read is kept.
            let (captures, program) = (self.definition.captures(), self.definition.program());
            self.session
                .saves_mut()
                .storage
                .look_at(request.slot, |held| {
                    let read = |capture: &Capture| {
                        (capture.decoder.read)(held, &program.content, &program.prefabs, clock)
                    };
                    let (own, others): (Vec<_>, Vec<_>) = captures
                        .iter()
                        .partition(|capture| capture.kind == request.kind);
                    own.into_iter()
                        .map(read)
                        .next()
                        .unwrap_or_else(|| Err(Error::invalid(request.name, "no capture reads it")))
                        .map(drop)
                        .or_else(|why| {
                            let any = others.into_iter().any(|capture| read(capture).is_ok());
                            if any { Ok(()) } else { Err(why) }
                        })
                });
            self.session
                .saves_mut()
                .storage
                .write(request.slot, Ok(bytes), tick);
        }
    }
}

pub(crate) use crate::input::orders::RestorePiece as Piece;

pub(super) struct Transfer {
    pub(super) from: Option<Player>,
    save: SaveRequest,
    scene: ValueRef,
    bytes: SlotBytes,
    offset: usize,
}

pub(crate) const PIECE_BYTES: usize = 512;

#[derive(Clone, PartialEq)]
pub(crate) struct Assembly {
    name: String,
    slot: String,
    total: usize,
    bytes: SlotBytes,
}

impl Assembly {
    pub(crate) fn admit(
        state: &mut Option<Arc<Self>>,
        piece: &Piece,
        decoder: Decoder,
    ) -> Result<Option<SlotBytes>> {
        let invalid = |why| Error::invalid(&piece.slot, why);
        if piece.total > decoder.max || piece.bytes.len() > PIECE_BYTES {
            return Err(invalid("save exceeds its size limit"));
        }
        let end = piece
            .offset
            .checked_add(piece.bytes.len())
            .filter(|&end| end <= piece.total)
            .ok_or_else(|| invalid("invalid save piece range"))?;
        if piece.offset == 0 {
            *state = Some(Arc::new(Self {
                name: piece.name.clone(),
                slot: piece.slot.clone(),
                total: piece.total,
                bytes: SlotBytes(Vec::new()),
            }));
        }
        let assembly = state
            .as_mut()
            .filter(|current| {
                current.name == piece.name
                    && current.slot == piece.slot
                    && current.total == piece.total
                    && current.bytes.0.len() == piece.offset
            })
            .ok_or_else(|| invalid("save piece does not continue this transfer"))?;
        let assembly = Arc::make_mut(assembly);
        assembly.bytes.0.extend_from_slice(&piece.bytes);
        if end == piece.total {
            let bytes = std::mem::take(&mut assembly.bytes.0);
            *state = None;
            Ok(Some(SlotBytes(bytes)))
        } else {
            Ok(None)
        }
    }

    pub(crate) fn read_image(
        reader: &mut thrum_core::profile::StateReader<'_>,
        decoders: &[Decoder],
    ) -> std::result::Result<Self, thrum_core::profile::StateDecodeError> {
        use crate::data::image::{read_count, read_index, text};
        use thrum_core::profile::StateDecodeError;
        let name = text(reader)?;
        let slot = text(reader)?;
        let max = decoders
            .iter()
            .find(|entry| crate::names::presented(entry.name) == name)
            .ok_or(StateDecodeError::Invalid)?
            .max;
        let total = read_index(reader)?;
        if total > max {
            return Err(StateDecodeError::Limit);
        }
        if total == 0 {
            return Err(StateDecodeError::Invalid);
        }
        let length = read_count::<u8>(reader, total.saturating_sub(1))?;
        let data = reader.read_slice(length)?;
        reader.charge_allocation(
            name.len()
                .checked_add(slot.len())
                .ok_or(StateDecodeError::Limit)?,
        )?;
        Ok(Self {
            name: name.into(),
            slot: slot.into(),
            total,
            bytes: SlotBytes(data.to_vec()),
        })
    }

    pub(crate) fn encode(&self, digest: &mut thrum_core::profile::Digest<'_>) {
        digest.bytes(b"thrum restore");
        self.encode_payload(digest);
    }

    pub(crate) fn encode_payload(&self, digest: &mut thrum_core::profile::Digest<'_>) {
        use thrum_core::profile::StateEncode;
        (self.name.len() as u64).encode(digest);
        digest.bytes(self.name.as_bytes());
        (self.slot.len() as u64).encode(digest);
        digest.bytes(self.slot.as_bytes());
        (self.total as u64).encode(digest);
        (self.bytes.0.len() as u64).encode(digest);
        digest.bytes(&self.bytes.0);
    }
}

impl TestGame {
    #[cfg(feature = "multiplayer")]
    pub(super) fn stage_match_scene(
        &mut self,
        actions: &mut Vec<crate::input::frame::session::Sample>,
    ) -> Result {
        use crate::input::frame::session::Sample;

        self.retire_requests(&self.input_roster());
        if let Some(intent) = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take_if(|intent| intent.restore.is_some())
        {
            self.request_scene(intent);
        }
        let budget = (thrum_transport::DATAGRAM_LIMIT - 96)
            .saturating_sub(actions.iter().map(Sample::wire_bytes).sum::<usize>());
        let Some(restore) = self.session.saves_mut().restore.as_mut() else {
            if let Some(intent) = self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .as_ref()
            {
                let scene = &intent.target;
                let action = Sample::scene_request(
                    scene.as_ref(),
                    self.definition
                        .program()
                        .names()
                        .0
                        .iter()
                        .map(|entry| entry.id),
                )
                .ok_or_else(|| {
                    Error::invalid(scene.label(), "scene does not fit a match action")
                })?;
                if actions.len() < thrum_network::input_batch::MAX_ACTIONS
                    && action.wire_bytes() <= budget
                {
                    actions.push(action);
                    self.screens
                        .active_mut()
                        .primary_mut()
                        .submission
                        .requested_scene
                        .get_mut()
                        .take();
                }
            }
            return Ok(());
        };
        if actions.len() + 2 > thrum_network::input_batch::MAX_ACTIONS {
            return Ok(());
        }
        let name = restore.save.slot.name();
        if restore.bytes.0.is_empty() || restore.save.slot.check().is_err() {
            self.session
                .saves_mut()
                .storage
                .fail(name, "empty checkpoint or invalid slot name");
            self.session.saves_mut().restore = None;
            return Ok(());
        }
        let program = self.definition.program();
        let Some(scene) = Sample::restore_scene(
            restore.scene.as_ref(),
            program.names().0.iter().map(|entry| entry.id),
        ) else {
            self.session.saves_mut().storage.fail(
                name,
                "destination scene does not fit an ordered match action",
            );
            self.session.saves_mut().restore = None;
            return Ok(());
        };
        let room = Sample::restore_room(name, budget.saturating_sub(6));
        let remaining = restore.bytes.0.len().saturating_sub(restore.offset);
        // When the final piece and its destination do not fit together, leave a
        // byte for a later tick rather than advertising an incomplete scene.
        let finish =
            remaining <= Sample::restore_room(name, budget.saturating_sub(6 + scene.wire_bytes()));
        let count = if finish {
            remaining
        } else {
            room.min(remaining.saturating_sub(1))
        };
        if count == 0 {
            return Ok(());
        }
        let offset = restore.offset;
        let end = offset + count;
        let piece = Piece {
            name: crate::names::presented(restore.save.name).into_owned(),
            slot: name.into(),
            total: restore.bytes.0.len(),
            offset,
            bytes: restore.bytes.0[offset..end].to_vec(),
        };
        let Some(action) = Sample::restore_piece(
            &piece,
            budget.saturating_sub(6),
            program
                .save_decoders
                .iter()
                .map(|decoder| (decoder.name, decoder.max)),
        ) else {
            self.session
                .saves_mut()
                .storage
                .fail(name, "restore type or piece does not fit a match action");
            self.session.saves_mut().restore = None;
            return Ok(());
        };
        actions.push(action);
        if finish {
            actions.push(scene);
            self.session.saves_mut().restore = None;
        } else {
            restore.offset = end;
        }
        Ok(())
    }

    fn queue_restore(
        &mut self,
        from: Option<Player>,
        scene: ValueRef,
        save: SaveRequest,
        bytes: Result<Option<SlotBytes>>,
    ) {
        match bytes {
            Ok(Some(bytes)) => {
                self.session.saves_mut().restore = Some(Transfer {
                    from,
                    save,
                    scene,
                    bytes,
                    offset: 0,
                });
            }
            Ok(None) => self
                .session
                .saves_mut()
                .storage
                .fail(save.slot.name(), "save slot is missing"),
            Err(error) => self
                .session
                .saves_mut()
                .storage
                .fail(save.slot.name(), error.to_string()),
        }
    }

    fn request_scene(&mut self, intent: crate::runtime::SceneIntent) {
        if let Some(save) = intent.restore {
            let storage = &self.session.saves().storage;
            let bytes = storage
                .checkpoint(save.slot)
                .and_then(|()| storage.slot_bytes(save.slot));
            self.queue_restore(intent.from, intent.target, save, bytes);
        } else {
            self.session.controls_mut().inputs.scene = Some(intent.target);
        }
    }

    pub(super) fn admit_save_input(&mut self) {
        self.session.controls_mut().inputs.scene = None;
        if let Some(intent) = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take()
        {
            self.request_scene(intent);
        }
        let (restore, input) = self.session.transfer();
        let Some(transfer) = restore else {
            return;
        };
        let budget = input
            .commands
            .iter()
            .map(|command| {
                crate::data::value::encode(command.value.as_ref())
                    .map_or(256, |bytes| bytes.len() + 8)
            })
            .sum::<usize>();
        let len = PIECE_BYTES.saturating_sub(budget);
        if len == 0 || input.scene.is_some() {
            return;
        }
        let total = transfer.bytes.0.len();
        let offset = transfer.offset;
        let end = offset.saturating_add(len).min(total);
        input.restore = Some(Piece {
            name: crate::names::presented(transfer.save.name).into_owned(),
            slot: transfer.save.slot.name().into(),
            total,
            offset,
            bytes: transfer.bytes.0[offset..end].to_vec(),
        });
        if end == total {
            input.scene = Some(Arc::clone(&transfer.scene));
            *restore = None;
        } else {
            transfer.offset = end;
        }
    }

    /// Admit a typed save into a scene by stepping the same restore input used in play.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// #[derive(Scene, Default)] struct Arena;
    /// fn resume(game: &mut thrum::TestGame) -> Result { game.restore(Arena, Checkpoint(9)) }
    /// ```
    /// # Errors
    /// The save cannot be encoded or an ordinary rule refuses a tick.
    /// A refused restore is reported on the slot without failing its tick.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn restore<T: SaveType>(&mut self, scene: impl SceneType, save: T) -> Result {
        let bytes = SlotBytes::encode_at(&save, self.save_tick())?;
        self.queue_restore(
            None,
            Arc::new(scene),
            SaveRequest::for_type::<T>(Slot::AUTO),
            Ok(Some(bytes)),
        );
        while self.session.saves().restore.is_some() {
            self.step()?;
        }
        Ok(())
    }

    /// Read the last save or restore failure for a slot.
    ///
    /// ```
    /// fn save_status(game: &thrum::TestGame) -> thrum::SaveStatus { game.save_status(thrum::Slot::AUTO) }
    /// ```
    pub fn save_status(&self, slot: Slot) -> SaveStatus {
        self.session.saves().storage.status(slot)
    }
}

#[cfg(feature = "multiplayer")]
impl super::SaveCoordinator {
    pub(super) fn confirm_guest_profiles(
        &mut self,
        confirmed: &AuthorityState,
        tick: u64,
        oldest: u64,
        local: Option<Player>,
    ) {
        self.storage
            .confirmed_match(confirmed, tick, oldest, false, local);
    }
}
