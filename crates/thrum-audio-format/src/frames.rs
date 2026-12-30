//! QOA frame geometry used both to validate a music product and to decode it.

use super::header::SAMPLE_RATE;

/// Maximum samples per channel in one QOA frame.
pub const FRAME_SAMPLES: u32 = 5120;
/// Samples per channel encoded by a QOA slice.
pub const SLICE_SAMPLES: u32 = 20;

pub(super) fn frame_size(samples: u32, channels: u8) -> u32 {
    8 + u32::from(channels) * (16 + 8 * samples.div_ceil(SLICE_SAMPLES))
}

/// Byte count of the standalone QOA file inside a cooked track.
pub(super) fn file_size(frames: u32, channels: u8) -> u64 {
    let tail = frames % FRAME_SAMPLES;
    8 + u64::from(frames / FRAME_SAMPLES) * u64::from(frame_size(FRAME_SAMPLES, channels))
        + u64::from(if tail == 0 {
            0
        } else {
            frame_size(tail, channels)
        })
}

pub(super) fn frame_offset(frame: u32, channels: u8) -> usize {
    // The product's layout already checked that the total file size fits usize.
    (frame / FRAME_SAMPLES) as usize * frame_size(FRAME_SAMPLES, channels) as usize
}

/// Build the big-endian header of a 48 kHz QOA frame.
pub fn frame_header(samples: u32, channels: u8) -> [u8; 8] {
    (u64::from(channels) << 56
        | u64::from(SAMPLE_RATE) << 32
        | u64::from(samples) << 16
        | u64::from(frame_size(samples, channels)))
    .to_be_bytes()
}
