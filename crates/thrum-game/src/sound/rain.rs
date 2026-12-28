//! What rain sounds like where the listener is.
//!
//! Places round the ear are asked in turn what the rain lands on there and what stands between. What
//! falls on the ground, on roofs, on leaves and on water is then heard as four loops, each as loud as
//! its share of those places, from their side and as dull as the walls make it.

#[cfg(not(thrum_flat))]
use crate::Level3d;
use std::collections::BTreeMap;

use super::EntityVoice;
#[cfg(not(thrum_flat))]
use super::{SoundAsset, acoustics::Place};
use crate::Entity;
#[cfg(not(thrum_flat))]
use crate::{Weather, num, vec3};

#[cfg(feature = "sound")]
pub(super) mod drops;

/// What rain falls on, for its sound: [`Acoustics::rain_on`](crate::Acoustics::rain_on) gives each a
/// recording of the game's own.
///
/// ```
/// use thrum::{RainOn, SoundAsset, prelude::*};
/// const TIN: SoundAsset = SoundAsset::new("sounds/rain_on_tin");
/// fn barn(scene: &mut Scene) { scene.acoustics(Acoustics::room().rain_on(RainOn::Roof, TIN)); }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RainOn {
    /// Earth, grass and stone, and whatever else lies lower than the listener's head.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Ground, SoundAsset::new("sounds/rain_earth"));
    /// ```
    Ground,
    /// A solid piece of the level over the listener or as high: a roof, an awning, a wall's top.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::room().rain_on(RainOn::Roof, SoundAsset::new("sounds/rain_tin"));
    /// ```
    Roof,
    /// The crowns of planted trees.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Leaves, SoundAsset::new("sounds/rain_leaves"));
    /// ```
    Leaves,
    /// A lake or a river.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Water, SoundAsset::new("sounds/rain_lake"));
    /// ```
    Water,
}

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

    /// The loop's key among those of entities, which no entity has.
    const fn key(self) -> Entity {
        Entity(u128::MAX - self as u128)
    }

    /// Whether a loop is one of these, and no entity's.
    #[cfg(feature = "sound")]
    pub(super) fn is_key(entity: Entity) -> bool {
        Self::ALL.iter().any(|on| on.key() == entity)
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

/// The rain that one screen hears.
#[derive(Default)]
pub(super) struct Rain {
    landings: [Option<Landing>; PLACES],
    next: usize,
    /// Where the ear was when the places were last asked, if it rained.
    ear: Option<[f32; 3]>,
    beds: [Bed; RainOn::ALL.len()],
    voices: BTreeMap<Entity, EntityVoice>,
    #[cfg(feature = "sound")]
    pub(super) drops: drops::Drops,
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
    pub(super) fn hear(
        &mut self,
        around: Place<'_>,
        weather: Option<&Weather>,
        held: bool,
        dt: f32,
    ) {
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
            self.voices.insert(on.key(), voice);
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

    /// The loops of the rain in this picture, by keys that no entity has.
    #[cfg(feature = "sound")]
    pub(super) const fn voices(&self) -> &BTreeMap<Entity, EntityVoice> {
        &self.voices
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
