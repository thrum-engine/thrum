//! What rain sounds like where the listener is.
//!
//! Places round the ear are asked in turn what the rain lands on there and what stands between. What
//! falls on the ground, on roofs, on leaves and on water is then heard as four loops, each as loud as
//! its share of those places, from their side and as dull as the walls make it.

#[cfg(not(thrum_flat))]
use crate::Level3d;
use std::collections::BTreeMap;

#[cfg(not(thrum_flat))]
use super::acoustics::Place;
use super::voice::EntityVoice;
#[cfg(not(thrum_flat))]
use crate::definition::picture::SoundAsset;
use crate::definition::rain::RainOn;
#[cfg(not(thrum_flat))]
use crate::{Weather, num, vec3};

#[cfg(feature = "sound")]
pub(super) mod drops;

impl RainOn {
    pub(super) const ALL: [Self; 4] = [Self::Ground, Self::Roof, Self::Leaves, Self::Water];

    /// What the engine's own sound of it is called.
    const fn name(self) -> &'static str {
        match self {
            Self::Ground => "rain on the ground",
            Self::Roof => "rain on a roof",
            Self::Leaves => "rain on leaves",
            Self::Water => "rain on water",
        }
    }
}

/// The rings of places round the ear: how many are on each, and how far off, in metres.
const RINGS: [(u8, f32); 4] = [(1, 0.0), (5, 3.0), (5, 7.0), (5, 15.0)];
const PLACES: usize = 16;
/// The places asked in one picture.
const ASKED: usize = 3;
/// How far an ear jumps for every place to be asked again at once, in metres.
const JUMPED: f32 = 6.0;
/// How long a change takes to be heard, in seconds.
const EASES: f32 = 0.3;
/// How much of its own drumming a roof keeps from those under it.
const UNDER: f32 = 0.25;
/// The hardest rain that sounds louder than a lighter one, in millimetres an hour.
const HARDEST: f32 = 40.0;
/// How far off a loop is still heard. The places are all much nearer.
const REACH: f32 = 90.0;

/// What the rain lands on at one of the places.
#[derive(Clone, Copy)]
struct Landing {
    on: RainOn,
    at: [f32; 3],
    muffle: f32,
}

/// One loop on its way to what it should be.
#[derive(Clone, Copy, Default)]
struct Bed {
    volume: f32,
    muffle: f32,
    at: [f32; 3],
}

/// The mix computes each loop once. Each listener keeps the landings
/// and fades for their own ear through a change in split-screen order.
#[derive(Default)]
pub(super) struct RainMix {
    listeners: std::collections::HashMap<Option<crate::Player>, Listener>,
    #[cfg(all(feature = "sound", not(thrum_flat)))]
    next: u64,
    #[cfg(feature = "sound")]
    drops: drops::Drops,
}

struct Listener {
    #[cfg(feature = "sound")]
    id: u64,
    rain: Rain,
}

impl RainMix {
    #[cfg(not(thrum_flat))]
    pub(super) fn hear(
        &mut self,
        places: &[Place<'_>],
        weather: Option<&Weather>,
        held: bool,
        dt: f32,
    ) {
        if weather.is_none() {
            self.listeners.clear();
            return;
        }
        self.listeners.retain(|player, _| {
            places
                .iter()
                .any(|place| place.level.is_some() && place.player == *player)
        });
        for &place in places.iter().filter(|place| place.level.is_some()) {
            let listener = self.listeners.entry(place.player).or_insert_with(|| {
                // Starting a new stay must also start a new emitter, even
                // if both occupants used the same seat in adjacent pictures.
                #[cfg(feature = "sound")]
                let id = {
                    self.next += 1;
                    self.next
                };
                Listener {
                    #[cfg(feature = "sound")]
                    id,
                    rain: Rain::default(),
                }
            });
            listener.rain.hear(place, weather, held, dt);
        }
    }

    #[cfg(feature = "sound")]
    pub(super) fn more(&mut self) -> Option<super::output::Product> {
        self.drops.more()
    }

    #[cfg(feature = "sound")]
    pub(super) fn voices(
        &self,
    ) -> impl Iterator<Item = (super::voice::LoopSource, EntityVoice)> + '_ {
        self.listeners.values().flat_map(|listener| {
            listener.rain.voices.iter().map(move |(&bed, &voice)| {
                let source = super::voice::LoopSource::Ambient {
                    listener: listener.id,
                    bed,
                };
                (source, voice)
            })
        })
    }
}

/// The rain that one screen hears.
#[derive(Default)]
struct Rain {
    landings: [Option<Landing>; PLACES],
    next: usize,
    /// Where the ear was when the places were last asked, if it rained.
    ear: Option<[f32; 3]>,
    beds: [Bed; RainOn::ALL.len()],
    voices: BTreeMap<RainOn, EntityVoice>,
}

/// Where a place is from the ear, along x and z, and how much it counts.
fn place(index: usize) -> ([f32; 2], f32) {
    let mut first = 0;
    for (count, far) in RINGS {
        let count = usize::from(count);
        if index < first + count {
            #[expect(clippy::cast_precision_loss, reason = "a few places")]
            let turn = std::f32::consts::TAU * (index - first) as f32 / count as f32 + far;
            return (
                [far * turn.cos(), far * turn.sin()],
                1.0 / (1.0 + far / 5.0),
            );
        }
        first += count;
    }
    ([0.0; 2], 0.0)
}

#[cfg(not(thrum_flat))]
fn landing(level: Level3d<'_>, around: Place<'_>, [x, z]: [f32; 2]) -> Option<Landing> {
    let ear = around.ear.at;
    let [x, z] = [ear[0] + x, ear[2] + z];
    let (on, height) = level.rain_lands(vec3(num(x), num(ear[1]), num(z)))?;
    let at = [x, height.float() + 0.1, z];
    let muffle = if on == RainOn::Roof && at[1] > ear[1] {
        UNDER
    } else {
        around.muffles(at)
    };
    Some(Landing { on, at, muffle })
}

impl Rain {
    /// Hear the rain of this weather in one picture. `held` says that the game is paused.
    #[cfg(not(thrum_flat))]
    fn hear(&mut self, around: Place<'_>, weather: Option<&Weather>, held: bool, dt: f32) {
        self.voices.clear();
        let (Some((level, acoustics)), Some(weather)) = (around.level, weather) else {
            self.beds = <[Bed; 4]>::default();
            self.ear = None;
            return;
        };
        let ear = around.ear.at;
        if !around.ear.is_finite() {
            return;
        }
        let rain = weather.rain_at(vec3(num(ear[0]), 0, num(ear[2]))).float();
        // It comes in gusts, as the curtains do that a picture shows.
        let wind = weather.wind_now().length().float();
        let here = weather.wind_at(vec3(num(ear[0]), 0, num(ear[2])));
        let gust = if wind > 0.5 {
            here.length().float() / wind
        } else {
            1.0
        };
        let falls = (rain / HARDEST).clamp(0.0, 1.0).sqrt()
            * gust.clamp(0.6, 1.4).sqrt()
            * acoustics.rain_volume();
        let mut goals = [(0.0_f32, Bed::default()); 4];
        if falls > 0.0 {
            let jumped = self.ear.is_none_or(|before| {
                let far = |axis: usize| (before[axis] - ear[axis]).powi(2);
                far(0) + far(1) + far(2) > JUMPED * JUMPED
            });
            for _ in 0..if jumped { PLACES } else { ASKED } {
                let index = self.next;
                self.next = (index + 1) % PLACES;
                self.landings[index] = landing(level, around, place(index).0);
            }
            self.ear = Some(ear);
            goals = self.gather();
        } else {
            self.ear = None;
        }
        let step = if dt > 0.0 {
            1.0 - (-dt / EASES).exp()
        } else {
            1.0
        };
        for ((bed, (share, goal)), on) in self.beds.iter_mut().zip(goals).zip(RainOn::ALL) {
            let volume = falls * share.sqrt();
            // One that was silent begins where it is.
            let begins = bed.volume < 1e-3;
            bed.volume += (volume - bed.volume) * step;
            if share > 0.0 {
                let step = if begins { 1.0 } else { step };
                bed.muffle += (goal.muffle - bed.muffle) * step;
                for (at, goal) in bed.at.iter_mut().zip(goal.at) {
                    *at += (goal - *at) * step;
                }
            }
            if bed.volume < 1e-3 {
                continue;
            }
            let voice = EntityVoice {
                sound: acoustics
                    .rain_sound(on)
                    .unwrap_or(SoundAsset::new(on.name())),
                volume: bed.volume.min(1.0),
                pitch: 1.0,
                // What falls on the ground is all round.
                place: (on != RainOn::Ground).then_some((bed.at, REACH)),
                muffle: bed.muffle.clamp(0.0, 1.0),
                held,
            };
            self.voices.insert(on, voice);
        }
    }

    /// Each kind's share of the places, and what its loop should be.
    fn gather(&self) -> [(f32, Bed); 4] {
        let mut beds = [(0.0_f32, Bed::default()); 4];
        let mut all = 0.0;
        for (index, landing) in self.landings.iter().enumerate() {
            let counts = place(index).1;
            all += counts;
            let Some(landing) = landing else { continue };
            let (share, bed) = &mut beds[landing.on as usize];
            *share += counts;
            bed.muffle += counts * landing.muffle;
            for (sum, at) in bed.at.iter_mut().zip(landing.at) {
                *sum += counts * at;
            }
        }
        for (share, bed) in &mut beds {
            if *share > 0.0 {
                bed.muffle /= *share;
                for at in &mut bed.at {
                    *at /= *share;
                }
                *share /= all;
            }
        }
        beds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_counts_and_the_near_ones_more() {
        let counted: u8 = RINGS.iter().map(|(count, _)| count).sum();
        assert_eq!(usize::from(counted), PLACES);
        let counts: Vec<f32> = (0..PLACES).map(|index| place(index).1).collect();
        assert!(counts.windows(2).all(|pair| pair[0] >= pair[1]) && counts[PLACES - 1] > 0.0);
    }
}
