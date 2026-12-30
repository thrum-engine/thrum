//! Save queries in a picture borrow a publication and stage requests.
use super::{EventCursor, FrameArgument, FrameContext};
use crate::{Loaded, Result, SaveStatus, SaveType, Slot, definition::restore::SaveRequest};
use std::any::TypeId;

/// A frame's view of local save slots and its route to request a capture.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Save)] struct Checkpoint(u32);
/// fn menu(saves: Saves) { let _ = saves.can_save::<Checkpoint>(); }
/// ```
pub struct Saves<'a>(&'a FrameContext<'a>);

impl Saves<'_> {
    /// Whether this screen may save this type from the last committed world.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn menu(saves: Saves) { let _ = saves.can_save::<Checkpoint>(); }
    /// ```
    pub fn can_save<T: SaveType>(&self) -> bool {
        #[cfg(feature = "multiplayer")]
        if self.0.match_saves.denied() {
            return false;
        }
        self.0.player == crate::Player::FIRST && self.0.saves.allowed(TypeId::of::<T>())
    }

    /// Save this picture's committed world without advancing either clock.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn bank(saves: Saves) { saves.save::<Checkpoint>(Slot::AUTO); }
    /// ```
    pub fn save<T: SaveType>(&self, slot: Slot) {
        #[cfg(feature = "multiplayer")]
        if self.0.match_saves.refuse(slot, false) {
            return;
        }
        if self.can_save::<T>() {
            self.0
                .save_requests
                .borrow_mut()
                .push(SaveRequest::for_type::<T>(slot));
        }
    }

    /// Read the slot using the requested type's version chain.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn can_continue(saves: Saves) -> bool {
    ///     matches!(saves.peek::<Checkpoint>(Slot::AUTO), Loaded::Ready(_))
    /// }
    /// ```
    pub fn peek<T: SaveType>(&self, slot: Slot) -> Loaded<T> {
        match self.0.saves.slot_bytes(slot) {
            Ok(Some(bytes)) => bytes.read_at(
                self.0.save_content,
                Some(self.0.save_prefabs),
                self.0.frame.tick,
            ),
            Ok(None) => Loaded::Missing,
            Err(error) => Loaded::Failed(error.why()),
        }
    }

    /// Read the last write's status.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn written(saves: Saves) -> bool { matches!(saves.status(Slot::AUTO), SaveStatus::Written { .. }) }
    /// ```
    pub fn status(&self, slot: Slot) -> SaveStatus {
        self.0.saves.status(slot)
    }
}

impl FrameArgument for Saves<'_> {
    type Scratch = ();
    type Item<'a> = Saves<'a>;

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Self::Item<'a>> {
        Ok(Saves(context))
    }
}
