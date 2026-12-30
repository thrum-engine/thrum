use std::{any::TypeId, cell::RefCell, collections::VecDeque, marker::PhantomData, sync::Arc};

use thrum_core::profile::{Digest, StateEncode};

use crate::{Data, Player, data::value::ValueRef, names::registered};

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
    /// The command cannot be sent.
    ///
    /// ```
    /// let delivery = thrum::Delivery::Closed;
    /// assert_eq!(delivery, thrum::Delivery::Closed);
    /// ```
    Closed,
}

#[derive(Clone)]
pub(crate) struct Message {
    pub(crate) player: Player,
    pub(crate) value: ValueRef,
}

impl Message {
    pub(crate) fn new<T: Command>(player: Player, command: T) -> Option<Self> {
        (T::MAX_ENCODED_BYTES <= super::packet::ACTION_BYTES
            && crate::data::value::check_value(&command).is_ok())
        .then(|| Self {
            player,
            value: Arc::new(command),
        })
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
    player: Player,
    closed: bool,
    queue: &'a RefCell<VecDeque<Message>>,
}

impl<'a> Outbox<'a> {
    pub(crate) fn new(player: Player, closed: bool, queue: &'a RefCell<VecDeque<Message>>) -> Self {
        Self {
            player,
            closed,
            queue,
        }
    }

    /// Queue a value after this player's earlier commands.
    ///
    /// ```
    /// #[derive(thrum::Command)] struct Buy(u16);
    /// fn send(mut outbox: thrum::Outbox) { let _ = outbox.send(Buy(12)); }
    /// ```
    pub fn send<T: Command>(&mut self, command: T) -> Delivery {
        if self.closed {
            return Delivery::Closed;
        }
        let Some(message) = Message::new(self.player, command) else {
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
    pub(crate) kind: TypeId,
    pub(crate) name: &'static str,
    pub(crate) max_bytes: usize,
    pub(crate) decode: crate::data::value::DecodeValue,
    #[cfg(feature = "multiplayer")]
    pub(crate) schema: u128,
}

impl CommandReader {
    pub(crate) fn of<T: Command>() -> Self {
        Self {
            kind: TypeId::of::<T>(),
            name: registered::<T>(),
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
