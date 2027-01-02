//! Frame-owned loops. A blend holds only the neighbours of the current control value.
use super::{
    place::{HEARD_WITHIN, SoundSpot, Spot},
    voice::{EntityVoice, LoopSource},
};
use crate::definition::picture::SoundAsset;
use std::collections::BTreeMap;

/// One continuous sound, identified by its name and source across pictures. Copy settings
/// across layers or pass a name alone to [`crate::Audio::layer`].
///
/// ```
/// use thrum::prelude::*;
/// let wind = SoundLayer::new("wind").volume(0.3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct SoundLayer {
    name: &'static str,
    source: u64,
    at: Option<Spot>,
    radius: f32,
    volume: f32,
    pitch: f32,
    doppler: f32,
    muffle: Option<f32>,
}

impl From<&'static str> for SoundLayer {
    fn from(name: &'static str) -> Self {
        Self::new(name)
    }
}

impl SoundLayer {
    /// Start with full volume, normal pitch and no position.
    ///
    /// ```
    /// let room = thrum::SoundLayer::new("room");
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            source: 0,
            at: None,
            radius: HEARD_WITHIN,
            volume: 1.0,
            pitch: 1.0,
            doppler: 1.0,
            muffle: None,
        }
    }

    /// Keep a separate instance for each stable source number. Defaults to zero.
    ///
    /// ```
    /// let left = thrum::SoundLayer::new("drive").source(1);
    /// ```
    pub const fn source(mut self, source: u64) -> Self {
        self.source = source;
        self
    }

    /// Position this layer in the world. A missing model spot silences it.
    ///
    /// ```
    /// let fan = thrum::SoundLayer::new("fan").at([2.0, 1.0, -3.0]);
    /// ```
    pub fn at(mut self, at: impl Into<SoundSpot>) -> Self {
        self.at = Some(at.into().0);
        self
    }

    /// Carry this far in world units. Infinity keeps the level at any distance.
    ///
    /// ```
    /// let fan = thrum::SoundLayer::new("fan").radius(8.0);
    /// ```
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    /// Set the whole layer's gain, from zero to one.
    ///
    /// ```
    /// let quiet = thrum::SoundLayer::new("street").volume(0.2);
    /// ```
    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = share(volume);
        self
    }

    /// Multiply playback speed. Each resulting pitch stays between 0.5 and 2.
    ///
    /// ```
    /// let high = thrum::SoundLayer::new("wind").pitch(1.2);
    /// ```
    pub fn pitch(mut self, pitch: f32) -> Self {
        self.pitch = if pitch.is_finite() {
            pitch.clamp(0.5, 2.0)
        } else {
            1.0
        };
        self
    }

    /// Shift pitch for a pass at the given closing speed in metres per second.
    /// Positive approaches, negative recedes. Uses the relative radial speed supplied by
    /// the game so a camera cut or a change of nearest player cannot cause a pitch jump.
    ///
    /// ```
    /// let incoming = thrum::SoundLayer::new("flyby").doppler(25.0);
    /// ```
    pub fn doppler(mut self, closing: f32) -> Self {
        let speed = super::place::SPEED;
        self.doppler = if closing.is_finite() {
            speed / (speed - closing).max(speed * 0.5)
        } else {
            1.0
        };
        self
    }

    /// Override automatic wall muffling, from zero for clear to one for blocked.
    ///
    /// ```
    /// let cabin = thrum::SoundLayer::new("road").muffled(0.4);
    /// ```
    pub fn muffled(mut self, amount: f32) -> Self {
        self.muffle = Some(share(amount));
        self
    }
}

#[derive(Clone, Copy)]
struct Band {
    index: usize,
    sound: SoundAsset,
    gain: f32,
    rate: f32,
}

pub(super) struct Request {
    pub(super) layer: SoundLayer,
    pub(super) seat: usize,
    order: std::cmp::Reverse<usize>,
    bands: [Option<Band>; 2],
}

impl Request {
    pub(super) fn new(
        order: usize,
        layer: SoundLayer,
        value: f32,
        bank: &[(f32, SoundAsset)],
        tune: bool,
    ) -> Self {
        assert!(
            !bank.is_empty(),
            "a sound blend needs at least one recording"
        );
        assert!(
            bank.iter()
                .all(|&(at, _)| at.is_finite() && (!tune || at > 0.0))
                && bank.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "sound anchors must be finite and increasing, and positive for pitched_blend"
        );
        let value = if value.is_finite() { value } else { bank[0].0 };
        let lo = bank
            .partition_point(|&(at, _)| at <= value)
            .saturating_sub(1);
        let hi = (lo + 1).min(bank.len() - 1);
        let t = if lo == hi {
            0.0
        } else {
            let left = f64::from(bank[lo].0);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a unit fraction, with wide subtraction for distant anchors"
            )]
            let fraction = ((f64::from(value) - left) / (f64::from(bank[hi].0) - left)) as f32;
            fraction.clamp(0.0, 1.0)
        };
        let band = |index: usize, power: f32| {
            let (anchor, sound) = bank[index];
            let rate = if tune { value / anchor } else { 1.0 };
            (power > 0.0).then_some(Band {
                index,
                sound,
                gain: power.sqrt(),
                rate,
            })
        };
        Self {
            order: std::cmp::Reverse(order),
            layer,
            seat: 0,
            bands: [band(lo, 1.0 - t), band(hi, t)],
        }
    }
}

pub(super) fn gather(
    requests: &mut [Request],
    held: bool,
    loops: &mut BTreeMap<LoopSource, EntityVoice>,
) {
    // Latest request in the first seat. Resolve the whole bank before inserting either band.
    requests.sort_unstable_by_key(|r| (r.layer.name, r.layer.source, r.seat, r.order));
    for group in
        requests.chunk_by(|a, b| (a.layer.name, a.layer.source) == (b.layer.name, b.layer.source))
    {
        let request = &group[0];
        let layer = request.layer;
        let place = match layer.at {
            Some(spot) => {
                let Some(position) = spot.position() else {
                    continue;
                };
                Some((position, layer.radius))
            }
            None => None,
        };
        for band in request.bands.iter().flatten() {
            loops.insert(
                LoopSource::Layer(layer.name, layer.source, band.index),
                EntityVoice {
                    sound: band.sound,
                    place,
                    held,
                    volume: layer.volume * band.gain,
                    pitch: (layer.pitch * layer.doppler * band.rate).clamp(0.5, 2.0),
                    muffle: layer.muffle.unwrap_or_default(),
                },
            );
        }
    }
}

impl Request {
    pub(super) fn resolve(&mut self, find: &dyn Fn(crate::Spot3d) -> Option<([f32; 3], bool)>) {
        super::place::resolve(&mut self.layer.at, &mut self.layer.muffle, find);
    }
}

#[cfg(not(thrum_flat))]
pub(super) fn overridden(requests: &[Request], name: &str, source: u64) -> bool {
    let index = requests.partition_point(|r| (r.layer.name, r.layer.source) < (name, source));
    requests[index].layer.muffle.is_some()
}

pub(super) fn share(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
