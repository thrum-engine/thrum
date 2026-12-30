//! Immutable registration products consumed by rule compilation and world binding.

pub(crate) mod camera;
pub(crate) mod clip;
pub(crate) mod column;
#[cfg(not(thrum_flat))]
pub(crate) mod door;
pub(crate) mod grade;
pub(crate) mod lens;
pub(crate) mod light;
#[cfg(feature = "multiplayer")]
pub(crate) mod lobby;
pub(crate) mod material;
pub(crate) mod model;
pub(crate) mod monitor;
#[cfg(not(thrum_flat))]
pub(crate) mod noises;
pub(crate) mod picture;
pub(crate) mod pose;
#[cfg(feature = "multiplayer")]
pub(crate) mod profile;
pub(crate) mod program;
pub(crate) mod rain;
pub(crate) mod registration;
pub(crate) mod rendering;
pub(crate) mod resources;
pub(crate) mod respawn;
pub(crate) mod restore;
pub(crate) mod save;
pub(crate) mod scene;
pub(crate) mod shader;
pub(crate) mod sky;
pub(crate) mod spot;
pub(crate) mod steps;
pub(crate) mod theme;
pub(crate) mod view;

#[cfg(any(not(target_arch = "wasm32"), feature = "sound", thrum_play))]
/// A catalog's layer list against a cooked track's: a track with no list has one unnamed layer.
pub(crate) fn layers_agree(catalog: &[String], cooked: &[String]) -> bool {
    if catalog.is_empty() {
        cooked.iter().all(String::is_empty) && cooked.len() <= 1
    } else {
        catalog == cooked
    }
}
