//! The per-run save coordinator owns slot receipts, the pending transfer and its offset.
use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::{
    Error, Player, Result, SaveStatus, Slot,
    runtime::{AuthorityState, Value, ValueRef},
    save::{Aside, Backend, Destination, SlotBytes, SlotFiles},
};

#[cfg(feature = "dev")]
mod gone_back;
#[cfg(feature = "multiplayer")]
pub(crate) mod profile;
#[cfg(test)]
mod tests;

use super::definition::progress::Owner;
#[cfg(feature = "multiplayer")]
pub(super) use super::definition::progress::profiles;
pub(super) use super::definition::progress::{Persisted, check_progress};
mod capture;
use crate::definition::restore::{Decoders, SaveRequest};
use crate::run::assembly::PIECE_BYTES;
pub(super) use capture::{Capture, Captured, check_captures};
#[derive(Default)]
pub(super) struct Setup {
    pub(super) backend: Backend,
    /// What slots hold that the backend does not keep.
    held: StartingValues,
    files: SlotFiles,
    fixtures: Vec<(Target, Result<SlotBytes>)>,
    /// What this machine keeps of the player's options, for the world to begin with.
    pub(super) options: serde_json::Map<String, serde_json::Value>,
}

/// Where a test's fixture goes.
#[derive(Clone, Copy)]
pub(super) enum Target {
    Slot(Slot),
    /// The slot of the resource that is this type, or else of the one that reads it.
    Resource(Owner, Option<TypeId>),
}

pub(super) type StartingValues = BTreeMap<String, SlotBytes>;

pub(crate) mod publication;
use publication::Slots;
impl Slots {
    fn open(backend: &Backend, held: StartingValues, files: &mut SlotFiles) -> Self {
        let mut slots = Self::default();
        let result = backend.load(|slot, stored, value| {
            let key = slot.to_ascii_lowercase();
            match files.discover(slot, stored).and(value) {
                Ok(bytes) => {
                    slots.bytes.insert(key, Arc::new(bytes));
                }
                Err(why) => {
                    slots.bytes.remove(&key);
                    slots.errors.insert(key, why.why());
                }
            }
        });
        if let Err(why) = result {
            slots.unavailable = Some(why.why());
        }
        for (mut name, value) in held {
            // Recorded options are not slots. Their authored spelling is significant.
            if !name.starts_with("option ") {
                name.make_ascii_lowercase();
            }
            slots.bytes.insert(name, Arc::new(value));
        }
        slots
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
    files: SlotFiles,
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
    pub(super) fn fixture(&mut self, fixture: (Target, Result<SlotBytes>)) {
        self.fixtures.push(fixture);
    }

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
            files: SlotFiles::default(),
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
        let mut files = self.files;
        let mut storage = Storage {
            content: Arc::clone(content),
            slots: Arc::new(Slots::open(&self.backend, self.held, &mut files)),
            files,
            backend: self.backend,
            persisted,
            ..Storage::default()
        };
        for (target, bytes) in self.fixtures {
            let bytes = bytes?;
            let slot =
                match target {
                    Target::Slot(slot) => slot,
                    Target::Resource(owner, kind)
                        if let Some(saved) = storage.persisted.iter().find(|saved| {
                            saved.owner() == owner && Some(saved.saves()) == kind
                        }) =>
                    {
                        saved.slot()
                    }
                    Target::Resource(owner, _) => {
                        let mut found = storage.persisted.iter().filter(|saved| {
                            saved.owner() == owner && saved.matches(&bytes, content)
                        });
                        let saved = found
                            .next()
                            .or_else(|| {
                                // A fixture whose validator refuses it may still be put in the
                                // only slot of that owner, to exercise startup's default path.
                                let mut owners = storage
                                    .persisted
                                    .iter()
                                    .filter(|entry| entry.owner() == owner);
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
                        saved.slot()
                    }
                };
            slot.check()?;
            Arc::make_mut(&mut storage.slots)
                .bytes
                .insert(slot.name().to_ascii_lowercase(), Arc::new(bytes));
        }
        for entry in storage.persisted.iter() {
            if state.resources.types().contains(&entry.kind()) {
                return Err(Error::invalid(
                    entry.name(),
                    "duplicate saved slot or world resource",
                ));
            }
            let destination = storage.files.claim(entry.slot())?;
            let held = storage.slot_bytes(entry.slot());
            let (value, input, unread) = entry.read(
                held.as_ref().ok().and_then(Option::as_ref),
                content,
                &state.players.roster,
            );
            let accepted = unread.is_none();
            if let Some(why) = held.as_ref().err().map(Error::why).or(unread) {
                storage
                    .notices
                    .push(unreadable(&storage.backend, &destination, &why));
            }
            storage.looked_at.insert(entry.slot().name());
            state.resources.install(value.as_ref(), false);
            storage.starting.insert(entry.slot().name().into(), input?);
            // A slot an earlier Thrum wrote is written again in today's layout by the first confirmed tick.
            let former = matches!(&held, Ok(Some(held)) if entry.is_former(held));
            if accepted && former {
                storage.again.insert(storage.observed.len());
            }
            storage.observed.push(
                entry
                    .confirmed(&state.resources, Player::FIRST)
                    .map(Value::copy_box),
            );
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
fn unreadable(backend: &Backend, slot: &Destination, why: &str) -> String {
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
    pub(super) fn publish(&self, view: &mut publication::SaveView) {
        view.publish(&self.slots);
    }
    pub(super) fn in_memory(&self) -> bool {
        matches!(self.backend, Backend::Memory)
    }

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
            files: self.files.pending(self.writing.keys()),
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
    pub(super) fn look_at(&mut self, slot: Slot, read: impl FnOnce(&SlotBytes) -> Result) {
        if self.looked_at.contains(slot.name()) {
            return;
        }
        let Ok(destination) = self.files.claim(slot) else {
            return;
        };
        self.looked_at.insert(slot.name());
        let held = self.slot_bytes(slot);
        if let Err(why) = held.and_then(|held| held.as_ref().map_or(Ok(()), read)) {
            self.notices
                .push(unreadable(&self.backend, &destination, &why.why()));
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
        let destination = match self.files.claim(slot) {
            Ok(destination) => destination,
            Err(error) => return self.fail(slot.name(), error.to_string()),
        };
        self.backend.write(&destination, &bytes);
        Arc::make_mut(&mut self.slots)
            .bytes
            .insert(slot.name().to_ascii_lowercase(), Arc::new(bytes));
    }

    pub(super) fn checkpoint(&self, slot: Slot) -> Result {
        self.files.check(slot)?;
        if self
            .persisted
            .iter()
            .any(|entry| entry.slot().name().eq_ignore_ascii_case(slot.name()))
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
            let destination = self.files.claim(slot)?;
            #[cfg(feature = "dev")]
            self.keep_what_came_later(&destination);
            self.backend.write(&destination, &bytes);
            Ok(bytes)
        });
        let (status, success) = match result {
            Ok(bytes) => {
                let slots = Arc::make_mut(&mut self.slots);
                let before = slots
                    .bytes
                    .insert(slot.name().to_ascii_lowercase(), Arc::new(bytes));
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
    pub(super) fn poll(&mut self) {
        for (stored, result) in self.backend.completed() {
            let slot = self.files.receipt(stored);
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
                        .position(|entry| entry.slot().name() == slot)
                    {
                        self.again.insert(index);
                    }
                    self.notices.push(format!(
                        "T0316: save slot \"{slot}\" could not be kept: {}.",
                        failure.reason
                    ));
                    SaveStatus::Failed(failure.reason)
                }
            };
            Arc::make_mut(&mut self.slots).status.insert(slot, status);
        }
    }

    pub(super) fn confirmed(&mut self, state: &AuthorityState, tick: u64, oldest: u64) {
        self.confirmed_for(state, tick, oldest, true, Some(Player::FIRST));
    }

    /// Rejoining before a failed write can be retried must send this machine's
    /// last confirmed value. The slot itself still shows the last durable bytes.
    #[cfg(feature = "multiplayer")]
    fn profile_to_offer(&self, slot: Slot) -> Option<SlotBytes> {
        for &index in &self.again {
            let entry = &self.persisted[index];
            if entry.owner() == Owner::Player
                && entry.slot() == slot
                && let Some(value) = self.observed[index].as_deref()
                && let Ok(bytes) = entry.encode(value, &self.content)
            {
                return Some(bytes);
            }
        }
        self.slot_bytes(slot).ok().flatten()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn local_profile_fixtures(&self) -> Vec<(Slot, SlotBytes)> {
        self.persisted
            .iter()
            .filter(|entry| entry.owner() == Owner::Player)
            .filter_map(|entry| {
                self.profile_to_offer(entry.slot())
                    .map(|bytes| (entry.slot(), bytes))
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
            let failed = self.slots.status.get(entry.slot().name()).cloned();
            let slot = entry.slot();
            if self.write(slot, entry.encode(value, &self.content), tick) {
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
                entry.bring(&mut state.resources, last.as_ref());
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
        let player = match entry.owner() {
            Owner::Game if game => Player::FIRST,
            Owner::Player => local?,
            Owner::Game => return None,
        };
        let value = entry.confirmed(&state.resources, player)?;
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
            *last = entry
                .confirmed(&state.resources, Player::FIRST)
                .map(Value::copy_box);
        }
    }
}

pub(crate) use crate::input::orders::RestorePiece as Piece;

struct Transfer {
    from: Option<Player>,
    name: String,
    slot: Slot,
    scene: ValueRef,
    bytes: SlotBytes,
    offset: usize,
}

impl Transfer {
    fn piece(&self, end: usize) -> Piece {
        Piece {
            name: self.name.clone(),
            slot: self.slot.name().into(),
            total: self.bytes.0.len(),
            offset: self.offset,
            bytes: self.bytes.0[self.offset..end].to_vec(),
        }
    }
}

pub(super) struct SaveCoordinator {
    pub(super) storage: Storage,
    restore: Option<Transfer>,
}
impl SaveCoordinator {
    pub(super) fn new(storage: Storage) -> Self {
        Self {
            storage,
            restore: None,
        }
    }

    pub(super) fn restoring(&self) -> bool {
        self.restore.is_some()
    }

    pub(super) fn retire(&mut self, retired: impl FnOnce(Player) -> bool) -> bool {
        self.restore
            .take_if(|transfer| transfer.from.is_some_and(retired))
            .is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.restore = None;
    }

    /// The same budget and ordered restore bytes are used by the session and its replay.
    pub(super) fn admit(&mut self, input: &mut crate::run::input::TickInputs) {
        let restore = &mut self.restore;
        let Some(transfer) = restore else {
            return;
        };
        let budget = input
            .commands
            .iter()
            .map(|command| {
                crate::data::value::encode(command.value()).map_or(256, |bytes| bytes.len() + 8)
            })
            .sum::<usize>();
        let len = PIECE_BYTES.saturating_sub(budget);
        if len == 0 || input.scene.is_some() {
            return;
        }
        let total = transfer.bytes.0.len();
        let end = transfer.offset.saturating_add(len).min(total);
        input.restore = Some(transfer.piece(end));
        if end == total {
            input.scene = Some(Arc::clone(&transfer.scene));
            *restore = None;
        } else {
            transfer.offset = end;
        }
    }

    /// The destination must accompany the final piece, even if a whole tick
    /// is needed to leave enough room for both orders.
    #[cfg(feature = "multiplayer")]
    pub(super) fn stage(
        &mut self,
        actions: &mut Vec<crate::input::frame::session::Sample>,
        program: &crate::execution::program::Program,
    ) {
        use crate::input::frame::session::Sample;
        let Some(restore) = self.restore.as_mut() else {
            return;
        };
        let budget = Sample::room_in_frame(actions);
        if actions.len() + 2 > thrum_network::input_batch::MAX_ACTIONS {
            return;
        }
        let name = restore.slot.name();
        if restore.bytes.0.is_empty() || restore.slot.check().is_err() {
            self.storage
                .fail(name, "empty checkpoint or invalid slot name");
            self.restore = None;
            return;
        }
        let Some(scene) = Sample::restore_scene(
            restore.scene.as_ref(),
            program.names().ordered().iter().map(|entry| entry.id),
        ) else {
            self.storage.fail(
                name,
                "destination scene does not fit an ordered match action",
            );
            self.restore = None;
            return;
        };
        let piece_budget = budget.saturating_sub(thrum_network::input_batch::ACTION_HEADER_BYTES);
        let room = Sample::restore_room(name, piece_budget);
        let remaining = restore.bytes.0.len().saturating_sub(restore.offset);
        // When the final piece and its destination do not fit together, leave a
        // byte for a later tick rather than advertising an incomplete scene.
        let finish = remaining
            <= Sample::restore_room(name, piece_budget.saturating_sub(scene.wire_bytes()));
        let count = if finish {
            remaining
        } else {
            room.min(remaining.saturating_sub(1))
        };
        if count == 0 {
            return;
        }
        let end = restore.offset + count;
        let piece = restore.piece(end);
        let Some(action) =
            Sample::restore_piece(&piece, piece_budget, program.save_decoders.wire())
        else {
            self.storage
                .fail(name, "restore type or piece does not fit a match action");
            self.restore = None;
            return;
        };
        actions.push(action);
        if finish {
            actions.push(scene);
            self.restore = None;
        } else {
            restore.offset = end;
        }
    }

    pub(super) fn queue_restore(
        &mut self,
        from: Option<Player>,
        scene: ValueRef,
        save: SaveRequest,
        decoders: &Decoders,
        bytes: Result<Option<SlotBytes>>,
    ) {
        match bytes {
            Ok(Some(bytes)) => {
                let Some(decoder) = decoders.for_type(save.kind) else {
                    self.storage.fail(
                        save.slot.name(),
                        format!(
                            "{} has no registered capture",
                            crate::names::presented(save.name)
                        ),
                    );
                    return;
                };
                self.restore = Some(Transfer {
                    from,
                    name: crate::names::presented(decoder.name).into_owned(),
                    slot: save.slot,
                    scene,
                    bytes,
                    offset: 0,
                });
            }
            Ok(None) => self.storage.fail(save.slot.name(), "save slot is missing"),
            Err(error) => self.storage.fail(save.slot.name(), error.to_string()),
        }
    }
}
#[cfg(feature = "multiplayer")]
impl SaveCoordinator {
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

#[cfg(feature = "dev")]
impl Storage {
    /// Stand at a tick that was played already, or go over it again, and write nothing.
    pub(super) fn go_over(&mut self, state: &AuthorityState, tick: u64) {
        self.gone_back.visit(tick);
        self.observe(state);
    }

    /// Leave the play that was gone over, if there is one, at the last tick of it.
    pub(super) fn play_on(&mut self) {
        if self.gone_back.replaying() {
            self.gone_back.branch(self.saved_later());
        }
    }

    /// The slots that hold something from after the tick this game stands at.
    pub(super) fn saved_later(&self) -> BTreeSet<String> {
        self.gone_back
            .later(self.slots.status.iter().map(|(slot, status)| {
                let at = match status {
                    SaveStatus::Written { at } => Some(*at),
                    _ => self.writing.get(slot).map(|pending| pending.tick),
                };
                (slot, at)
            }))
    }
    /// Go on from an earlier tick in the game's next build, whose `later` slots are from after it.
    pub(super) fn go_on_with(&mut self, later: BTreeSet<String>, state: &AuthorityState) {
        if !later.is_empty() {
            self.gone_back.carry(later);
            self.observe(state);
        }
    }

    /// Before a slot's first write after going back, keep what a later tick had saved in it.
    fn keep_what_came_later(&mut self, slot: &Destination) {
        self.play_on();
        if self.gone_back.take(slot.name())
            && let Some(kept) = self.backend.keep_aside(slot, Aside::Later)
        {
            self.notices.push(format!(
                "save slot \"{}\" held progress from after the tick this game went back to. It is kept as {kept}, and the slot goes on from here",
                slot.name()
            ));
        }
    }
}
