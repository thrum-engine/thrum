//! Interleaved source frames shared by the WAV and Vorbis readers.

pub(in crate::audio) struct Source {
    pub(in crate::audio) channels: u8,
    pub(super) rate: u32,
    pub(super) samples: Vec<f64>,
}

/// Frames beside a recording's ends that are compared with how it goes from its last to its first.
const BESIDE: usize = 128;

impl Source {
    /// Whether it sounds on at both of its ends, and its last frame leads to its first as one wave. A thing
    /// may play it round and round, though nothing in the file says so.
    pub(in crate::audio) fn goes_round(&self) -> bool {
        let width = usize::from(self.channels);
        let frames = self.samples.len() / width;
        if frames < BESIDE * 4 {
            return false;
        }
        let ends = || (0..BESIDE).chain(frames - BESIDE - 2..frames - 2);
        let frame = |channel: usize, place: usize| self.samples[place % frames * width + channel];
        let highest = |places: &mut dyn Iterator<Item = usize>| {
            places
                .flat_map(|place| (0..width).map(move |channel| (channel, place)))
                .map(|(channel, place)| frame(channel, place).abs())
                .fold(0.0, f64::max)
        };
        let heard = highest(&mut (0..frames)) * 0.02;
        let sounds =
            highest(&mut (0..BESIDE)) > heard && highest(&mut (frames - BESIDE..frames)) > heard;
        sounds
            && (0..width).all(|channel| {
                let bend = |place: usize| {
                    let [a, b, c] = [0, 1, 2].map(|step| frame(channel, place + step));
                    (a - 2.0 * b + c).abs()
                };
                let across = bend(frames - 2).max(bend(frames - 1));
                across <= ends().map(bend).fold(0.0, f64::max) * 1.5
            })
    }
}

pub(super) fn checked_channels(channels: u16) -> Result<u8, String> {
    match channels {
        1 => Ok(1),
        2 => Ok(2),
        _ => Err(format!("expected one or two channels, found {channels}")),
    }
}
