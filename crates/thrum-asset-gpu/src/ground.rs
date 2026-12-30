//! The drawn ground: the terrain faces a view selected, readable without a device.
//!
//! The cooked draw picks one placement for each selectable surface ([`crate::MeshLod`]) on every
//! recorded frame: a level by projected error and, at that level, a stitch for neighbours drawn
//! finer. [`GroundSelection`] is that choice, immutable and keyed per page, and the draw sets its
//! visible meshes from it. A client that must meet the ground the viewer sees, such as a twig on a
//! bank, pins the same selection against the [`GroundPages`] it holds and reads it with a
//! [`GroundReader`]: the covering face and interpolated point at an x/z position, or every face
//! a projected footprint crosses. Fine collision and gameplay ground stay with their owners; this
//! reader never falls back to them.
//!
//! A client replays the drawn ground in three steps: take the accepted selection from
//! [`crate::CookedStats::ground_selection`] (or make one with [`GroundSelection::from_levels`]),
//! admit the pages it names with [`GroundPages::admit`], and [`GroundReader::pin`] the two. The
//! reader answers [`Located::Missing`] and lists [`Footprint::pages`] with the required and
//! resident generation whenever a page is absent or at another generation, so a caller can defer
//! or count what it cannot place. The package's `tests/ground.rs` is a complete worked example on
//! a cooked four-tile fold.

mod pages;
mod reader;
mod selection;

use std::sync::Arc;

pub(crate) use selection::valid_layout;
pub use selection::{
    GroundLayout, GroundSelection, GroundSelector, PageKey, SelectedPage, Stitch, side,
};

pub use pages::{AdmitOutcome, GroundError, GroundPages, PageVariant, ResidentPage};
pub use reader::{
    FaceHit, FaceKey, Footprint, GroundHit, GroundReader, Located, MissingPage, PageGeneration,
    Visits,
};

/// The selections of one view across submissions: a recorded selection is accepted only when its
/// frame is submitted, and a discarded frame leaves the accepted selection where it was.
#[derive(Debug, Default)]
pub struct GroundHistory {
    accepted: Option<Arc<GroundSelection>>,
    recorded: Option<Arc<GroundSelection>>,
}

impl GroundHistory {
    /// The selection a frame now being recorded draws.
    pub fn record(&mut self, selection: Arc<GroundSelection>) {
        self.recorded = Some(selection);
    }

    /// The recorded frame was submitted: its selection becomes the accepted one.
    pub fn submitted(&mut self) {
        if let Some(recorded) = self.recorded.take() {
            self.accepted = Some(recorded);
        }
    }

    /// The recorded frame was discarded; the accepted selection is unchanged.
    pub fn discarded(&mut self) {
        self.recorded = None;
    }

    /// The selection of the last submitted frame.
    pub fn accepted(&self) -> Option<&Arc<GroundSelection>> {
        self.accepted.as_ref()
    }

    /// The selection recorded and not yet submitted or discarded.
    pub fn recorded(&self) -> Option<&Arc<GroundSelection>> {
        self.recorded.as_ref()
    }

    /// Whether the page drew the same surface on the accepted submission as in `selection`, so
    /// its rigid motion history may continue.
    pub fn continues(&self, key: &PageKey) -> bool {
        self.accepted
            .as_ref()
            .and_then(|accepted| accepted.page(key.page))
            .is_some_and(|accepted| accepted.key == *key)
    }
}

#[cfg(test)]
mod tests;
