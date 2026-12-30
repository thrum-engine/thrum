//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Validated 48 kHz sound and music products.
#![no_std]

mod frames;
mod header;
mod music;
pub mod qoa;

pub use header::{AudioProductError, SAMPLE_RATE};
use header::{HEADER, Header, SOUND, encode_header};
pub use music::{
    MAX_MUSIC_LAYERS, MusicLayout, MusicProduct, layered_music_header, layered_music_header_size,
    music_header,
};

/// Write the sound product header preceding little-endian interleaved PCM.
#[must_use]
pub fn sound_header(frames: u32, channels: u8) -> [u8; HEADER] {
    encode_header(
        SOUND,
        0,
        frames,
        channels,
        None,
        u64::from(frames) * u64::from(channels) * 2,
    )
}

/// A sound product holding interleaved, signed 16-bit PCM.
#[derive(Debug)]
pub struct SoundProduct<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl<'a> SoundProduct<'a> {
    /// Validates the complete product before exposing any sample.
    ///
    /// # Errors
    /// Returns the first format or length error.
    pub fn open(bytes: &'a [u8]) -> Result<Self, AudioProductError> {
        let header = Header::parse(bytes, SOUND, 0)?;
        if u64::from(header.frames) * u64::from(header.channels) * 2 != header.payload as u64
            || bytes.len().checked_sub(HEADER) != Some(header.payload)
        {
            return Err(AudioProductError::Length);
        }
        Ok(Self { bytes, header })
    }

    /// Interleaved samples in channel order.
    pub fn samples(&self) -> impl ExactSizeIterator<Item = i16> + '_ {
        self.pcm()
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
    }

    /// Interleaved PCM as little-endian bytes.
    pub fn pcm(&self) -> &[u8] {
        &self.bytes[HEADER..]
    }

    /// Number of 48 kHz frames.
    pub fn frames(&self) -> u32 {
        self.header.frames
    }

    /// Number of channels per frame.
    pub fn channels(&self) -> u8 {
        self.header.channels
    }
}
