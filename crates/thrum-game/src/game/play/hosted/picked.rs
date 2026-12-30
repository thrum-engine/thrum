//! What an outstanding pixel query has to retain. The answer may arrive
//! after the presentation has advanced to another publication.
use crate::{Entity, ids::location::Made};
use std::sync::Arc;
use thrum_core::sim::PublicationPage;

/// What one thing that a frame function drew is.
#[derive(Clone, Debug)]
pub(super) struct Named {
    pub(super) kind: &'static str,
    /// Which shape, of those that a frame function draws in 2D.
    pub(super) shape: Option<&'static str>,
    pub(super) asset: Option<String>,
    /// The entity it was drawn on.
    pub(super) on: Option<Entity>,
    pub(super) made: Made,
}

impl Named {
    pub(super) fn plain(kind: &'static str) -> Self {
        Self {
            kind,
            shape: None,
            asset: None,
            on: None,
            made: Made::default(),
        }
    }
}

/// A light of the picture, in its own scene's units.
pub(super) struct Lamp {
    pub(super) entity: Option<Entity>,
    pub(super) made: Made,
    pub(super) at: [f32; 3],
    /// How strong it is where it stands, for an order among them.
    pub(super) strength: f32,
    pub(super) reach: f32,
}

/// What a picture was drawn from, while a question about it is out.
pub(super) struct Names {
    pub(super) assets: Arc<std::collections::BTreeMap<u128, String>>,
    pub(super) page: Arc<PublicationPage>,
    pub(super) level: Arc<crate::level3d::Recipe>,
    pub(super) tiles: Arc<crate::level::Recipe>,
    /// The rows of a 2D picture that are drawn anew for every picture: how many, and what they are.
    pub(super) listed: Vec<(usize, Named)>,
    pub(super) bursts: Vec<Named>,
    pub(super) ribbons: Vec<Named>,
    pub(super) decals: Vec<Named>,
    /// The interface's rows, in the same way.
    #[cfg(thrum_ui)]
    pub(super) interface: Vec<(usize, super::interface::Painted)>,
    pub(super) lamps: Vec<Lamp>,
    /// The middle of a 2D picture in the world, and its pixels to a unit.
    pub(super) view: Option<([f64; 2], f64)>,
}

impl Names {
    /// The rows of the interface that are the game's. After them come the marks that tools have in
    /// the window, which a question looks through.
    #[cfg(thrum_ui)]
    pub(super) fn interface_rows(&self) -> Option<u32> {
        u32::try_from(self.interface.iter().map(|(rows, _)| rows).sum::<usize>()).ok()
    }

    #[cfg(not(thrum_ui))]
    #[expect(
        clippy::unused_self,
        reason = "a game with an interface counts its rows"
    )]
    pub(super) fn interface_rows(&self) -> Option<u32> {
        None
    }
}
