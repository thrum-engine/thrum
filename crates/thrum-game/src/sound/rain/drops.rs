//! The engine's own sound of rain, computed as it is first wanted, a little in each picture.
//!
//! A drop strikes something, which rings for a moment at one of a few pitches, and thousands of others
//! further off are a rush. What is struck makes the difference: tin rings, leaves tick, and a drop on
//! water shuts a bubble in that sings as it closes.

use std::f32::consts::{FRAC_PI_2, TAU};

use thrum_audio::{SAMPLE_RATE, sound_header};

use super::{super::output::Product, RainOn};

const RATE: f32 = SAMPLE_RATE as f32;
/// The seconds a loop lasts, and those in which its end passes into its beginning.
const LONG: usize = 6 * SAMPLE_RATE as usize;
const JOIN: usize = SAMPLE_RATE as usize / 2;
/// The frames computed in one picture.
const FRAMES: usize = 12_000;

/// The loops that are not computed yet.
#[derive(Default)]
pub(in crate::sound) struct Drops {
    done: usize,
    making: Option<Making>,
}

impl Drops {
    /// Compute a little more, and give a loop that is whole. Rain is wanted from when the weather turns to
    /// it, which is a while before it is heard.
    pub(in crate::sound) fn more(&mut self) -> Option<Product> {
        let on = *RainOn::ALL.get(self.done)?;
        let making = self.making.get_or_insert_with(|| Making::new(on));
        if !making.more(FRAMES) {
            return None;
        }
        let bytes = self.making.take()?.product();
        self.done += 1;
        Some(Product {
            name: on.name().to_owned(),
            music: false,
            bytes,
        })
    }
}

struct Chance(u32);

impl Chance {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mixed = (self.0 ^ (self.0 >> 15)).wrapping_mul(0x2c1b_3c6d);
        ((mixed ^ (mixed >> 12)) >> 8) as f32 / 16_777_216.0
    }

    fn noise(&mut self) -> f32 {
        2.0 * self.next() - 1.0
    }
}

/// Takes away the treble over a pitch.
#[derive(Clone, Copy)]
struct Dull {
    share: f32,
    kept: [f32; 2],
}

impl Dull {
    fn new(hz: f32) -> Self {
        Self {
            share: 1.0 - (-TAU * hz / RATE).exp(),
            kept: [0.0; 2],
        }
    }

    fn pass(&mut self, sound: f32) -> f32 {
        self.kept[0] += (sound - self.kept[0]) * self.share;
        self.kept[1] += (self.kept[0] - self.kept[1]) * self.share;
        self.kept[1]
    }
}

/// Something that rings at one pitch when it is struck.
#[derive(Clone, Copy)]
struct Ring {
    back: [f32; 2],
    kept: [f32; 2],
    gain: f32,
}

impl Ring {
    /// Rings at `hz` and is 60 dB quieter after so many seconds.
    fn new(hz: f32, seconds: f32) -> Self {
        let fall = 0.001_f32.powf(1.0 / (seconds * RATE));
        let turn = TAU * hz / RATE;
        Self {
            back: [2.0 * fall * turn.cos(), -fall * fall],
            kept: [0.0; 2],
            gain: turn.sin(),
        }
    }

    fn pass(&mut self, struck: f32) -> f32 {
        let now = struck * self.gain + self.back[0] * self.kept[0] + self.back[1] * self.kept[1];
        self.kept = [now, self.kept[0]];
        now
    }
}

/// A bubble that a drop shut in: how far round it is, how much of a round a frame is, and how loud.
#[derive(Clone, Copy)]
struct Bubble {
    round: f32,
    step: f32,
    loud: f32,
}

/// What rain on one kind of thing sounds like.
struct Recipe {
    channels: u8,
    /// The rush of the drops further off: the pitches it lies between, and how loud it is.
    rush: [f32; 3],
    /// The low part of it.
    rumble: [f32; 2],
    /// The drops near by in a second, and what they strike: its lowest pitch, how many times that its
    /// highest is, and the seconds the lowest rings.
    often: f32,
    struck: [f32; 3],
    bubbles: bool,
    /// How loud it all is: the root of its mean square.
    level: f32,
}

const fn recipe(on: RainOn) -> Recipe {
    match on {
        RainOn::Ground => Recipe {
            channels: 2,
            rush: [900.0, 7_000.0, 1.0],
            rumble: [420.0, 0.8],
            often: 260.0,
            struck: [900.0, 7.0, 0.012],
            bubbles: false,
            level: 0.04,
        },
        RainOn::Roof => Recipe {
            channels: 1,
            rush: [500.0, 3_200.0, 0.32],
            rumble: [190.0, 1.5],
            often: 190.0,
            struck: [240.0, 14.0, 0.06],
            bubbles: false,
            level: 0.065,
        },
        RainOn::Leaves => Recipe {
            channels: 1,
            rush: [1_800.0, 6_000.0, 0.5],
            rumble: [500.0, 0.2],
            often: 380.0,
            struck: [1_100.0, 5.0, 0.007],
            bubbles: false,
            level: 0.04,
        },
        RainOn::Water => Recipe {
            channels: 1,
            rush: [1_400.0, 5_500.0, 0.6],
            rumble: [300.0, 0.2],
            often: 130.0,
            struck: [1_500.0, 4.0, 0.006],
            bubbles: true,
            level: 0.05,
        },
    }
}

/// The drops that ring together.
const RINGS: usize = 12;

/// One ear's part of a loop that is being computed.
struct Side {
    chance: Chance,
    high: Dull,
    low: Dull,
    deep: Dull,
    rings: [Ring; RINGS],
    next: usize,
    bubbles: Vec<Bubble>,
    samples: Vec<f32>,
}

struct Making {
    recipe: Recipe,
    sides: Vec<Side>,
}

impl Making {
    fn new(on: RainOn) -> Self {
        let recipe = recipe(on);
        let side = |ear: u8| Side {
            chance: Chance(7 + 100 * on as u32 + u32::from(ear)),
            high: Dull::new(recipe.rush[1]),
            low: Dull::new(recipe.rush[0]),
            deep: Dull::new(recipe.rumble[0]),
            rings: [Ring::new(recipe.struck[0], recipe.struck[2]); RINGS],
            next: 0,
            bubbles: Vec::new(),
            samples: Vec::with_capacity(LONG + JOIN),
        };
        let sides = (0..recipe.channels).map(side).collect();
        Self { recipe, sides }
    }

    /// Compute so many frames more, and say whether all are there.
    fn more(&mut self, frames: usize) -> bool {
        let recipe = &self.recipe;
        let Some(side) = self
            .sides
            .iter_mut()
            .find(|side| side.samples.len() < LONG + JOIN)
        else {
            return true;
        };
        for _ in 0..frames.min(LONG + JOIN - side.samples.len()) {
            let sample = side.next(recipe);
            side.samples.push(sample);
        }
        false
    }

    /// The loop as a cooked sound is.
    fn product(self) -> Box<[u8]> {
        let looped: Vec<Vec<f32>> = self
            .sides
            .iter()
            .map(|side| joined(&side.samples))
            .collect();
        let sum: f64 = looped
            .iter()
            .flatten()
            .map(|own| f64::from(own * own))
            .sum();
        let count = looped.len() * LONG;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "a loudness"
        )]
        let gain = f64::from(self.recipe.level) / (sum / count as f64).sqrt().max(1e-9);
        let mut bytes = Vec::with_capacity(32 + count * 2);
        bytes.extend(sound_header(6 * SAMPLE_RATE, self.recipe.channels));
        for frame in 0..LONG {
            for side in &looped {
                #[expect(clippy::cast_possible_truncation, reason = "a sample within 16 bits")]
                // The hardest drops are rounded off, not cut.
                let sample = ((f64::from(side[frame]) * gain).tanh() * 32_767.0) as i16;
                bytes.extend(sample.to_le_bytes());
            }
        }
        bytes.into()
    }
}

/// A part whose end passes into its beginning.
fn joined(samples: &[f32]) -> Vec<f32> {
    let mut joined = samples[..LONG].to_vec();
    for (at, own) in joined.iter_mut().take(JOIN).enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "half a second of frames")]
        let turn = FRAC_PI_2 * at as f32 / JOIN as f32;
        // What went on after the end fades as the beginning comes.
        *own = *own * turn.sin() + samples[LONG + at] * turn.cos();
    }
    joined
}

impl Side {
    fn next(&mut self, recipe: &Recipe) -> f32 {
        let noise = self.chance.noise();
        let rush = self.high.pass(noise) - self.low.pass(noise);
        let mut sound = rush * recipe.rush[2] + self.deep.pass(noise) * recipe.rumble[1];
        if self.chance.next() < recipe.often / RATE {
            // Most are small or far, and a few are neither. No two ring at one pitch.
            let loud = 0.25 + 2.4 * self.chance.next().powi(5);
            let [hz, highest, seconds] = recipe.struck;
            let higher = highest.powf(self.chance.next());
            let mut ring = Ring::new(hz * higher, seconds / higher.sqrt());
            sound += ring.pass(loud);
            self.next = (self.next + 1) % RINGS;
            self.rings[self.next] = ring;
            if recipe.bubbles && self.bubbles.len() < 24 {
                self.bubbles.push(Bubble {
                    round: 0.0,
                    step: (700.0 + 2_600.0 * self.chance.next()) / RATE,
                    loud: 0.5 * loud,
                });
            }
        }
        for ring in &mut self.rings {
            sound += ring.pass(0.0);
        }
        self.bubbles.retain_mut(|bubble| {
            sound += (TAU * bubble.round).sin() * bubble.loud;
            bubble.round = (bubble.round + bubble.step).fract();
            // It sings higher as it closes.
            bubble.step *= 1.000_12;
            bubble.loud *= 0.996_5;
            bubble.loud > 0.002
        });
        sound
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_loop_is_heard_does_not_clip_and_joins_its_end_to_its_beginning() {
        let mut drops = Drops::default();
        let mut pictures = 0;
        let mut made = Vec::new();
        while made.len() < RainOn::ALL.len() {
            made.extend(drops.more());
            pictures += 1;
            assert!(pictures < 400);
        }
        assert!(drops.more().is_none());
        for (product, on) in made.iter().zip(RainOn::ALL) {
            assert_eq!(product.name, on.name());
            let channels = usize::from(recipe(on).channels);
            assert_eq!(product.bytes.len(), 32 + LONG * 2 * channels);
            let samples: Vec<i32> = product.bytes[32..]
                .chunks_exact(2 * channels)
                .map(|frame| i32::from(i16::from_le_bytes([frame[0], frame[1]])))
                .collect();
            let steps = samples.windows(2).map(|pair| pair[0].abs_diff(pair[1]));
            let largest = steps.max().unwrap_or(0);
            let seam = samples[0].abs_diff(samples[LONG - 1]);
            assert!(seam <= largest, "{on:?} has a seam of {seam}");
            let loud = samples.iter().filter(|own| own.abs() > 32_000).count();
            assert!(loud < 60, "{on:?} clips {loud} times");
        }
    }
}
