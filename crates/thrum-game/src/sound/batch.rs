//! All the voices for a single submission, borrowed until the output has consumed them.
use super::{
    acoustics,
    place::Ear,
    track::MusicAsset,
    voice::{EntityVoice, Line, LoopSource, PlayedSound},
};
use std::collections::BTreeMap;
/// What one picture says should be heard.
#[cfg(feature = "sound")]
pub(crate) struct Said<'a> {
    pub(crate) plays: &'a [(u64, PlayedSound, Line)],
    pub(crate) entities: &'a BTreeMap<LoopSource, EntityVoice>,
    pub(crate) music: (MusicAsset, [f32; 4], f32),
    pub(crate) listeners: &'a [(Ear, Option<acoustics::Echo>)],
    pub(crate) volumes: [f32; 3],
    pub(crate) seconds: f64,
    pub(crate) tick: u64,
}
