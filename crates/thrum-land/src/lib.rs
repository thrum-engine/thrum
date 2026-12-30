//! The ground of a 3D world as numbers.
//!
//! A [`Land`] is a grid of heights with the [`Soil`]s that lie on it. It has no GPU and knows no
//! picture. Its heights come from a grid, or from a function that is asked only where somebody
//! needs an answer, a [`Tile`] of 64 by 64 cells at a time. Collision and the picture read the same
//! tiles, so what is drawn near a player is what they stand on.
//!
//! Everything a rule can ask is worked out in [`Number`]s, so every machine finds the same ground.
//! A [`Page`] is what the picture is painted from: the same heights and soils, at any stride.
#![forbid(unsafe_code)]

mod grid;
mod land;
mod map;
mod noise;
mod page;
mod soil;
mod spread;
mod whole;

pub use grid::{TILE_CELLS, TILE_SIDE};
pub use land::{Fault, HeightRule, Heights, Land, Tile};
pub use map::{Map, MapError};
pub use noise::Noise;
pub use page::{Page, PageKey, PageWork, Paint, Texel};
pub use soil::{Mix, Patches, Soil};
pub use spread::spread;
pub use thrum_core::profile::Number;
pub use whole::{from_bytes, name, to_bytes};

/// Fingerprint of this crate's sources, for a match to compare machines by.
pub const SIMULATION_BUILD: &str = env!("THRUM_SIMULATION_BUILD");
