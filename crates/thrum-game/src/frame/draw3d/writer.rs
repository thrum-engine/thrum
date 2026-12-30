//! The state lent to one frame. It has no dependency on the active presenter.
use super::{Drawings, Settling};
use crate::frame::{particle::ScreenParticles, sight::Shapes};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};
/// How a picture settles what `Draw3d` drew.
type Settle = fn(&mut Drawings, &mut ScreenParticles, &Settling<'_>);

/// A screen value whose presence says that a frame function takes `Draw3d`, with the code that only
/// such a game needs. No other mention of it is made, so that a game without one is built without.
pub(crate) struct UsesDraw3d {
    pub(crate) settle: Settle,
    /// The part of the asked particles that the device has room for, from its host.
    pub(crate) thrown: Cell<f32>,
    /// How tall the sprites are, from its host once that has read their sheets.
    pub(crate) shapes: RefCell<Arc<Shapes>>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    #[cfg(not(thrum_flat))]
    pub(crate) host: crate::game::adapters::Drawn3d<crate::frame::ViewerScreen>,
}

impl UsesDraw3d {
    pub(crate) fn new(
        #[cfg(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32"),
            not(thrum_flat)
        ))]
        host: crate::game::adapters::Drawn3d<crate::frame::ViewerScreen>,
    ) -> Self {
        Self {
            settle: Drawings::settle,
            thrown: Cell::new(1.0),
            shapes: RefCell::default(),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32"),
                not(thrum_flat)
            ))]
            host,
        }
    }
}
