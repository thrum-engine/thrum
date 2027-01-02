//! What a listener would say of a stereo mix at 48 kHz.
//!
//! A [`Recorder`] is given each frame of a mix with its sources apart. Its [`Report`] says how loud
//! the mix was as the broadcast standard measures it, where it was limited or silent, and of each
//! sound how loud it was, on which side, and how much of it came through what else was sounding.
//! [`wav`] keeps the sound and the report in one file. Nothing here opens a device, knows a game or
//! draws a picture.

mod level;
pub mod meter;
mod recorder;
pub mod recording;
mod report;
mod spectrum;
mod track;
pub mod wav;
mod words;

pub use level::{RATE, SILENCE, decibels};
pub use recorder::{Recorder, Soundless};
pub use report::{Group, Limited, Loudest, Played, Report, Sound, Span};
pub use spectrum::{Columns, columns};

pub use track::{Cue, Fact, Kind, Layer, Missed, Told, Where};
