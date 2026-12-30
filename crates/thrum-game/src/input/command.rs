use std::{any::TypeId, cell::RefCell, collections::VecDeque, marker::PhantomData, sync::Arc};

use thrum_core::profile::{Digest, StateBytes, StateEncode};

use super::packet::ACTION_BYTES;
use crate::{
    Data, Player,
    data::value::{Value, ValueRef},
    names::registered,
};

/// Portable data sent once by a screen and read by a rule.
///
/// ```
/// #[derive(thrum::Command)] struct Buy(u16);
/// ```
pub trait Command: Data {}

/// Whether the screen queued a command for admission.
///
/// ```
/// assert_ne!(thrum::Delivery::Queued, thrum::Delivery::Closed);
/// ```
#[must_use]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Delivery {
    /// The command will be offered to the game.
    ///
    /// ```
    /// let delivery = thrum::Delivery::Queued;
    /// assert_eq!(delivery, thrum::Delivery::Queued);
    /// ```
    Queued,
    /// The link closed, the queue is full, the command failed its data checks,
    /// or the game has no rule that reads this command type.
    ///
    /// ```
    /// let delivery = thrum::Delivery::Closed;
    /// assert_eq!(delivery, thrum::Delivery::Closed);
    /// ```
    Closed,
}

#[derive(Clone)]
pub(crate) struct Message {
    player: Player,
    value: ValueRef,
}

impl Message {
    pub(crate) fn player(&self) -> Player {
        self.player
    }

    pub(crate) fn value(&self) -> &dyn Value {
        self.value.as_ref()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn share(&self) -> ValueRef {
        Arc::clone(&self.value)
    }

    pub(crate) fn kind(&self) -> TypeId {
        self.value.id()
    }

    pub(crate) fn name(&self) -> &'static str {
        self.value.label()
    }

    pub(crate) fn send_identity(&self) -> usize {
        Arc::as_ptr(&self.value).cast::<()>() as usize
    }
}

impl PartialEq for Message {
    fn eq(&self, rhs: &Self) -> bool {
        self.player == rhs.player && self.value.equals(rhs.value.as_ref())
    }
}

impl StateEncode for Message {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.encode_at(digest, crate::ids::Epoch::Canonical);
    }
}

impl Message {
    pub(crate) fn encode_at(&self, digest: &mut Digest<'_>, epoch: crate::ids::Epoch) {
        self.player.write(&mut crate::data::DataWriter::new(digest));
        epoch.schema(self.value.as_ref()).encode(digest);
        self.value.encode_value(digest);
    }
}

/// The screen's queue of commands waiting to be admitted.
///
/// ```
/// #[derive(thrum::Command)] struct Buy(u16);
/// fn send(mut outbox: thrum::Outbox) { let _ = outbox.send(Buy(12)); }
/// ```
pub struct Outbox<'a> {
    readers: &'a CommandReaders,
    player: Player,
    closed: bool,
    queue: &'a RefCell<VecDeque<Message>>,
}

impl<'a> Outbox<'a> {
    pub(crate) fn new(
        player: Player,
        readers: &'a CommandReaders,
        closed: bool,
        queue: &'a RefCell<VecDeque<Message>>,
    ) -> Self {
        Self {
            readers,
            player,
            closed,
            queue,
        }
    }

    /// Queue a value after this player's earlier commands. At least one rule
    /// in the game must read `Commands<T>` for this type.
    ///
    /// ```
    /// #[derive(thrum::Command)] struct Buy(u16);
    /// fn send(mut outbox: thrum::Outbox) { let _ = outbox.send(Buy(12)); }
    /// ```
    pub fn send<T: Command>(&mut self, command: T) -> Delivery {
        if self.closed {
            return Delivery::Closed;
        }
        let Some(message) = self.readers.message(self.player, command) else {
            return Delivery::Closed;
        };
        self.queue.borrow_mut().push_back(message);
        Delivery::Queued
    }
}

/// Read admitted commands and who sent them, in admission order.
///
/// ```
/// #[derive(thrum::Command)] struct Buy(u16);
/// fn sell(mut commands: thrum::Commands<Buy>) {
///     for (player, buy) in commands.read() { let _ = (player, buy.0); }
/// }
/// ```
pub struct Commands<'a, T>(&'a mut CommandRead<T>);

impl<T: Command> Commands<'_, T> {
    /// Read and take all messages of this type. A second read is empty.
    ///
    /// ```
    /// #[derive(thrum::Command)] struct Buy(u16);
    /// fn sell(mut commands: thrum::Commands<Buy>) { let _ = commands.read().count(); }
    /// ```
    #[expect(
        clippy::missing_panics_doc,
        reason = "only messages of the checked command type are loaned"
    )]
    pub fn read(&mut self) -> impl Iterator<Item = (Player, &T)> {
        let start = std::mem::replace(&mut self.0.read, true);
        let messages = if start { &[][..] } else { &self.0.messages };
        messages.iter().map(|message| {
            (
                message.player,
                message.value.any().downcast_ref().expect("typed commands"),
            )
        })
    }
}

#[doc(hidden)]
/// The prepared command loan for one rule invocation.
///
/// ```
/// use thrum::{Command, __derive::CommandRead};
/// #[derive(Command)] struct Buy(u16);
/// let _ = CommandRead::<Buy>::default();
/// ```
pub struct CommandRead<T> {
    messages: Vec<Message>,
    read: bool,
    kind: PhantomData<T>,
}

impl<T> Default for CommandRead<T> {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            read: false,
            kind: PhantomData,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CommandReader {
    image: crate::data::image::ValueReader,
    pub(crate) name: &'static str,
    declared_bytes: usize,
    max_bytes: usize,
    pub(crate) decode: crate::data::value::DecodeValue,
    #[cfg(feature = "multiplayer")]
    pub(crate) schema: u128,
}

/// One entry per command type, in first-reader order. A running rule selects
/// by Rust identity, a recording by portable name and a peer by slot.
pub(crate) struct CommandReaders(Vec<CommandReader>);

impl CommandReaders {
    pub(crate) fn compile<'a>(
        declarations: impl IntoIterator<Item = (&'static str, &'a CommandReader)>,
    ) -> crate::Result<Self> {
        let mut readers = Vec::<CommandReader>::new();
        for (rule, &reader) in declarations {
            if readers.iter().any(|known| known.kind() == reader.kind()) {
                continue;
            }
            let size = reader.declared_bytes;
            let name = reader.name;
            let limit = ACTION_BYTES;
            if size > limit {
                return Err(crate::Error::refused(
                    "T0231",
                    rule,
                    format!(
                        "command {name} has encoded size {size} bytes, above the {limit}-byte limit"
                    ),
                    "Use smaller or more tightly bounded fields in the command.",
                ));
            }
            let recorded = crate::names::presented(name);
            if readers
                .iter()
                .any(|known| crate::names::recorded_as(known.name, &recorded))
            {
                return Err(crate::Error::invalid(
                    rule,
                    format!(
                        "two command types record as {recorded}. Give the commands distinct names."
                    ),
                ));
            }
            readers.push(reader);
        }
        Ok(Self(readers))
    }

    pub(crate) fn message<T: Command>(&self, player: Player, command: T) -> Option<Message> {
        let reader = self.0.get(self.slot(TypeId::of::<T>())?)?;
        (crate::data::value::check_value(&command).is_ok() && reader.fits(&command)).then(|| {
            Message {
                player,
                value: Arc::new(command),
            }
        })
    }

    /// A snapshot or recording has already checked its schema and bytes.
    /// The decoded Rust type must still have a reader in this definition.
    pub(crate) fn restored(&self, player: Player, value: ValueRef) -> Option<Message> {
        let reader = self.0.get(self.slot(value.id())?)?;
        reader
            .fits(value.as_ref())
            .then_some(Message { player, value })
    }

    /// A sample carries an ordinal. Bind its value only to the same reader.
    #[cfg(feature = "multiplayer")]
    pub(super) fn sample(&self, slot: usize, player: Player, value: &ValueRef) -> Option<Message> {
        let reader = self.0.get(slot)?;
        (reader.kind() == value.id() && reader.fits(value.as_ref())).then(|| Message {
            player,
            value: Arc::clone(value),
        })
    }

    pub(crate) fn recorded(&self, name: &str) -> Option<&CommandReader> {
        self.0
            .iter()
            .find(|reader| crate::names::recorded_as(reader.name, name))
    }

    pub(super) fn slot(&self, kind: TypeId) -> Option<usize> {
        self.0.iter().position(|reader| reader.kind() == kind)
    }

    pub(crate) fn images(&self) -> impl Iterator<Item = &crate::data::image::ValueReader> {
        self.0.iter().map(|reader| &reader.image)
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn ordered(&self) -> &[CommandReader] {
        &self.0
    }
}

impl CommandReader {
    pub(crate) const fn kind(&self) -> TypeId {
        self.image.id
    }

    /// A declaration that fit before custom shaders can still carry the
    /// same values. Only measure an instance if the extension could overflow.
    fn fits(self, value: &dyn Value) -> bool {
        if self.max_bytes <= ACTION_BYTES {
            return true;
        }
        let mut bytes = StateBytes::new(ACTION_BYTES);
        bytes.record(|sink| value.encode_value(sink));
        bytes.into_bytes().is_some()
    }

    pub(crate) fn of<T: Command>() -> Self {
        Self {
            image: crate::data::image::ValueReader::of::<T>(),
            name: registered::<T>(),
            declared_bytes: T::__INPUT_BYTES,
            max_bytes: T::MAX_ENCODED_BYTES,
            decode: crate::data::value::decode::<T>,
            #[cfg(feature = "multiplayer")]
            schema: T::SCHEMA_ID,
        }
    }
}

impl<T: Command> CommandRead<T> {
    pub(crate) fn begin(&mut self, commands: &[Message]) -> bool {
        self.read = false;
        self.messages.clear();
        self.messages.extend(
            commands
                .iter()
                .filter(|message| message.kind() == TypeId::of::<T>())
                .cloned(),
        );
        !self.messages.is_empty()
    }

    pub(crate) fn lend(&mut self) -> Commands<'_, T> {
        Commands(self)
    }

    pub(crate) fn finish(&self, commands: &mut Vec<Message>) {
        if self.read {
            commands.retain(|message| message.kind() != TypeId::of::<T>());
        }
    }
}
