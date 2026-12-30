//! Controls accepted by the weather clock, before the field chooses its geometry.
use crate::{smooth, unit};

/// Game-supplied weather controls. Wind is horizontal X/Z metres per world second in the forest profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parameters {
    /// Fractional weather coverage.
    pub coverage: f64,
    /// Position along the game's type table.
    pub kind: f64,
    /// Horizontal wind.
    pub wind: [f64; 2],
    /// Weather seconds per simulation second, in 1..=60.
    pub time_scale: f64,
    /// A thunderhead that the game called up. Only a sky of plumes draws one.
    pub tower: Option<Tower>,
}

impl Parameters {
    /// Whether the model accepts these controls as a target.
    #[must_use]
    pub fn valid(self) -> bool {
        unit(self.coverage)
            && unit(self.kind)
            && self.wind.iter().all(|x| x.is_finite())
            && self.time_scale.is_finite()
            && (1.0..=60.0).contains(&self.time_scale)
            && self.tower.is_none_or(Tower::valid)
    }
}

/// A thunderhead in the air frame, at one moment of its life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tower {
    /// The middle of its base in the air frame, in metres.
    pub centre: [f64; 2],
    /// How far it has grown, 0..=1.
    pub grown: f64,
    /// How far it has thinned away, 0..=1.
    pub faded: f64,
    /// The way its anvil spreads, as a cosine and a sine.
    pub heading: [f64; 2],
}

impl Tower {
    pub(crate) fn valid(self) -> bool {
        self.centre.iter().all(|x| x.is_finite())
            && unit(self.grown)
            && unit(self.faded)
            && (self.heading[0].hypot(self.heading[1]) - 1.0).abs() < 1e-6
    }

    /// Its shade on a deck, which comes and goes with it. An eye this far over the base of the deck, in
    /// metres, comes out of the shade there: from above, the top of a deck has the Sun on it.
    #[must_use]
    pub fn shade(self, eye: f64) -> TowerShade {
        let under = (1.0 - eye / 300.0).clamp(0.0, 1.0);
        TowerShade {
            lost: SHADE * under * smooth(self.grown) * (1.0 - smooth(self.faded)),
            reach: SHADE_REACH,
        }
    }
}

/// The light that a deck under the middle of a grown tower has lost, as a share of what it has left.
const SHADE: f64 = 2.0;
/// How far from the middle that is half as much, in metres. The anvil spreads far past the tower.
const SHADE_REACH: f64 = 6000.0;

/// What a tower takes from the light of a deck that it stands over.
///
/// Its anvil hides the sky above the deck, so the deck dims by one share all through: what a view
/// finds in it, what reaches the ground under it, and what lights the air between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TowerShade {
    /// The light lost under its middle, as a share of the light that is left there.
    pub lost: f64,
    /// Where that is half as much, in metres from the middle.
    pub reach: f64,
}

impl TowerShade {
    /// The share of a deck's light that is left so many metres from the middle.
    #[must_use]
    pub fn leaves(self, away: f64) -> f64 {
        1.0 / (1.0 + self.lost / (1.0 + (away / self.reach).powi(2)))
    }
}

/// Half the width of a tower's base in metres.
pub const TOWER_RADIUS: f64 = 2600.0;
