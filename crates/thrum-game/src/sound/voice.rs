//! Source identity and the final values of each voice.
use crate::Entity;
#[cfg(feature = "sound")]
use crate::definition::rain::RainOn;
use crate::{Vec2, Vec3, definition::picture::SoundAsset};
use std::panic::Location;
/// A sound a test screen's pictures started, with its place and volume.
///
/// ```
/// fn place(sound: &thrum::PlayedSound) -> Option<thrum::Vec2> { sound.at }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PlayedSound {
    /// The cue name and source, if requested as a named event.
    ///
    /// ```
    /// fn is_step(play: thrum::PlayedSound) -> bool { play.cue == Some(("step", 0)) }
    /// ```
    pub cue: Option<(&'static str, u64)>,
    /// The sound played.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> thrum::SoundAsset { value.sound }
    /// ```
    pub sound: SoundAsset,
    /// Its place in a 2D scene, or `None` for a sound heard as it is.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> Option<thrum::Vec2> { value.at }
    /// ```
    pub at: Option<Vec2>,
    /// Its place in a 3D scene, or `None` for a sound heard as it is.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> Option<thrum::Vec3> { value.at3d }
    /// ```
    pub at3d: Option<Vec3>,
    /// How far it carries from its place.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> f32 { value.radius }
    /// ```
    pub radius: f32,
    /// Its volume as said, from 0 to 1.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> f32 { value.volume }
    /// ```
    pub volume: f32,
    /// Its pitch as said, from 0.5 to 2.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> f32 { value.pitch }
    /// ```
    pub pitch: f32,
    /// How many voices of it may sound at once, if said.
    ///
    /// ```
    /// fn read(value: &thrum::PlayedSound) -> Option<u16> { value.limit }
    /// ```
    pub limit: Option<u16>,
    /// How much of it something solid takes, from 0 for none to 1 for a wall.
    ///
    /// ```
    /// fn behind_a_wall(value: &thrum::PlayedSound) -> bool { value.muffle > 0.5 }
    /// ```
    pub muffle: f32,
}

impl PlayedSound {
    pub(super) fn place(&self) -> Option<[f32; 3]> {
        let deep = self
            .at3d
            .map(|at| [at.x.float(), at.y.float(), at.z.float()]);
        deep.or_else(|| self.at.map(|at| [at.x.float(), at.y.float(), 0.0]))
    }
}

/// What said a play.
#[derive(Clone, Copy)]
pub(crate) struct Line {
    /// The frame function.
    pub(super) function: &'static str,
    pub(super) at: &'static Location<'static>,
    /// The thing nearest to where it was played, for the tools.
    #[cfg(feature = "sound")]
    pub(super) by: Option<Entity>,
}

impl std::fmt::Display for Line {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.function.rsplit("::").next().unwrap_or_default();
        if !name.is_empty() && !name.contains('{') {
            write!(out, "{name}, ")?;
        }
        write!(out, "{}:{}", self.at.file(), self.at.line())
    }
}

/// What the world gives one sounding entity this picture.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct EntityVoice {
    pub(crate) sound: SoundAsset,
    pub(crate) volume: f32,
    pub(crate) pitch: f32,
    pub(crate) place: Option<([f32; 3], f32)>,
    pub(crate) muffle: f32,
    pub(crate) held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LoopSource {
    Entity(Entity),
    Layer(&'static str, u64, usize),
    #[cfg(feature = "sound")]
    Ambient {
        listener: u64,
        bed: RainOn,
    },
}
