//! A tool's press, waiting for the same display and release as a player.
//! Carry only the pending events and timing through the link.
use super::ScreenEvent as Raw;
use crate::input::pad::PadId;
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;
/// What a request does to the screen. An empty one reads it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Hand {
    pub(in crate::game) click: Option<String>,
    pub(in crate::game) choose: Option<String>,
    pub(in crate::game) key: Vec<String>,
    pub(in crate::game) pad: Vec<String>,
    /// Which of the tool's pads, where more than one person may play. The first is 1.
    pub(in crate::game) with_pad: Option<u32>,
    pub(in crate::game) left_stick: Option<[f32; 2]>,
    pub(in crate::game) right_stick: Option<[f32; 2]>,
    /// How far the left and the right one are pulled.
    pub(in crate::game) triggers: Option<[f32; 2]>,
    pub(in crate::game) pointer: Option<[f64; 2]>,
    pub(in crate::game) ticks: Option<u32>,
}

/// One request on its way through the pictures.
pub(crate) struct Hands {
    pub(in crate::game) id: u64,
    pub(in crate::game) downs: Vec<Raw>,
    pub(in crate::game) ups: Vec<Raw>,
    pub(in crate::game) asked: u32,
    pub(in crate::game) stage: Stage,
    /// A picture was submitted since the stage began.
    pub(in crate::game) shown: bool,
    /// The tool holds the clock, so the ticks are run here.
    pub(in crate::game) held: bool,
    pub(in crate::game) from: u64,
    pub(in crate::game) pressed: Vec<Value>,
    /// Which of the tool's pads it works.
    pub(in crate::game) pad: PadId,
}

#[derive(Clone, Copy)]
pub(in crate::game) enum Stage {
    Press,
    Pass { until: Option<Duration> },
    Settle(u32),
}

impl Hands {
    /// A picture whose frame functions could read the last press has reached the screen.
    pub(crate) const fn picture_shown(&mut self) {
        self.shown = true;
    }
}
