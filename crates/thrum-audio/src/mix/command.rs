//! Values carried from the game to the pulling mix and its snapshot.

use super::music::MusicChange;
use crate::{
    Outcome, Play, PlayNumber, SoundId, SpatialMode, VoiceSettings, Volumes, samples::Lease,
};

pub(crate) enum Command {
    Play(Play, Outcome, Lease, bool, i32),
    Stop(PlayNumber),
    State(u64, StateChange),
}

pub(crate) enum StateChange {
    Emitter(usize, Option<EmitterVoice>, Option<u64>),
    Listener(crate::types::Audience, [f32; 3], SpatialMode),
    Volumes(Volumes, crate::Buses),
    Echo(Option<crate::Echo>),
    Music(MusicChange),
}

pub(crate) struct EmitterVoice {
    pub(crate) identity: u64,
    pub(crate) sound: SoundId,
    pub(crate) settings: VoiceSettings,
    pub(crate) held: bool,
    pub(crate) start_phase: Option<f64>,
    pub(crate) samples: Lease,
}
