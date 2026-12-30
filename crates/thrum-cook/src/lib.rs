//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Authoring-only side of Thrum's content-addressed asset loop. Shipping builds never link this
//! package; they read its output through `thrum-asset`.
//!
//! One cook cycle: a [`StatCache`] scan finds changed sources (hashing only files whose stamp
//! changed), each asset's action key (cooker version, profile, settings and exact input hashes)
//! is looked up in the action cache, misses are cooked in parallel into the BLAKE3 [`Cas`], and a
//! new manifest is published by atomically replacing `HEAD`. [`watch`] drives cycles from
//! filesystem events, and [`DevServer`] serves the store to browsers and remote devices.

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "a failed test names its own line"
    )
)]

mod error;
pub use error::{CookError, OriginError, TextureEncodeError, TripwireError};
#[expect(clippy::disallowed_methods, reason = "`InspectError` has the path")]
mod animation;
mod appraisal;
mod audio;
pub mod breakable;
mod cas;
mod cloth;
mod cooker;
pub mod demo;
mod document;
mod face;
mod figure;
mod font;
#[doc(hidden)]
pub mod fs;
#[expect(clippy::disallowed_methods, reason = "`InspectError` has the path")]
pub mod inspect;
mod level;
pub mod lightmap;
mod locomotion;
mod material;
mod mesh;
#[cfg(target_os = "macos")]
pub mod metallib;
mod nav;
pub mod pose;
mod ragdoll;
#[expect(clippy::disallowed_methods, reason = "`ReleaseError` has the path")]
mod release;
mod rig;
mod scenery;
mod server;
mod sheet;
mod soil;
mod solid;
mod stat_cache;
mod texture;
pub mod tripwire;
mod watch;
mod weld;
mod write;

pub use animation::AnimationCookReport;
pub use appraisal::{
    Appraisal, BodyPart, Brought, BroughtCamera, BroughtLamp, BroughtMark, BroughtModel, Facing,
    Finding, Picture, Plays, Solidity, Wears, appraise,
};
pub use audio::{AudioKind, cook_audio};
pub use cas::{Cas, Durability, Turn, wait_for};
pub use cloth::ClothFound;
pub use cooker::{
    CookConfig, CookReport, Cooker, CookerCapabilities, ProductSpec, SourceSpec,
    capabilities as cooker_capabilities, classify_source, supported_sources,
};
#[doc(hidden)]
pub use figure::report::{FigureClip, FigureReport, sdk_figure};
pub use mesh::PartName;
pub use nav::{NavCookReport, cook_nav, cook_nav_reaching};
pub use release::{ReleaseConfig, ReleaseError, ReleaseReport, release_folder};
#[doc(hidden)]
pub use scenery::{SceneryFound, same_scenery_constants, sdk_scenery};
pub use server::{AllowedOrigins, DevServer, Publications};
#[doc(hidden)]
pub use sheet::sdk::model::ListedModel;
pub use stat_cache::{MAX_BATCH, RACY_WINDOW_NS, ScanCounts, StatCache};
pub use texture::{Quality, encode_volume};
pub use watch::{DEBOUNCE, WatchEvent, watch, watch_when};

/// The soil a picture under `assets/` belongs to, as its folder: the one it is in, when that is in
/// a folder named `soils`.
#[must_use]
pub fn soil_folder(picture: &std::path::Path) -> Option<&std::path::Path> {
    soil::folder(picture)
}

/// Why the pictures of one folder are no soil, as their names have it.
#[must_use]
pub fn soil_fault<'a>(pictures: impl Iterator<Item = &'a std::path::Path>) -> Option<String> {
    soil::sort(pictures).err()
}

/// What the two pictures cooked from one soil's folder are called in the store.
#[must_use]
pub fn soil_products(soil: &str) -> [String; 2] {
    soil::Part::ALL.map(|part| format!("{soil}{}", part.suffix()))
}

/// Whether the game command lists a file as a model.
#[doc(hidden)]
#[must_use]
pub fn is_sdk_model(path: &std::path::Path) -> bool {
    document::is_model(path)
}

/// What a running game knows of one model, or `None` when the file cannot be read as one.
///
/// # Errors
/// Reports a file outside `root`.
#[doc(hidden)]
pub fn sdk_model(
    root: &std::path::Path,
    path: &std::path::Path,
) -> Result<Option<ListedModel>, std::path::StripPrefixError> {
    sheet::sdk::model::listed(root, path)
}

/// The parts of a model in the order that a picture's copies draw them.
///
/// # Errors
/// Reports a file that cannot be read as a model.
#[doc(hidden)]
pub fn sdk_parts(path: &std::path::Path) -> Result<Vec<PartName>, CookError> {
    mesh::names(path)
}

/// Render the typed SDK asset inventory as JSON for the game command.
///
/// # Errors
/// Reports an unreadable source folder or a failure to encode the inventory.
#[doc(hidden)]
pub fn sdk_catalog(root: &std::path::Path) -> Result<(String, bool), Box<dyn std::error::Error>> {
    sheet::sdk::catalog(root)
}
