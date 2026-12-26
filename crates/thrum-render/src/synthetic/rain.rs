//! Weather on a picture: precipitation, wetness, snow accumulation, surface ice, wind, and lightning.
//!
//! The scene is drawn once more, along the falling precipitation, from what stands still in the level
//! ([`shadow::rained`](super::shadow)). A surface that this view sees is out in the open and any other
//! is under shelter, so a floor under a roof stays dry and bare of snow up to where wind drives
//! precipitation in, and nothing has to be said of the roof.

use std::ops::Range;

use glam::Vec3;

/// The surface weather over one picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rain {
    /// Which way precipitation comes from: straight up in still air, and leaning into the wind.
    pub from: [f32; 3],
    /// How wet open ground is, from 0 to 1.
    pub wet: f32,
    /// How hard rain falls, from 0 for none to 1 for a cloudburst.
    pub falling: f32,
    /// A clock for animated rings, rivulets, and drifts, in seconds.
    pub seconds: f32,
    /// Air temperature in degrees Celsius.
    pub temperature: f32,
    /// Accumulated snowpack on open ground, from 0 to 1.
    pub snow: f32,
    /// Water and puddle freezing progression, from 0 to 1.
    pub ice: f32,
    /// Active snow/ice thawing intensity, from 0 to 1.
    pub melt: f32,
    /// Airborne and settled dry dust intensity, from 0 to 1.
    pub dust: f32,
    /// Weather detail tier (0 = Low, 1 = Medium, 2 = High, 3 = Ultra).
    pub detail: f32,
    /// Mean horizontal wind in metres a second (`[x, z]`).
    pub wind: [f32; 2],
    /// Cumulative wind travel wrapped in metres (`[x, z]`).
    pub travel: [f32; 2],
    /// Active lightning flash `[world_x, world_y, world_z, intensity]`.
    pub flash: [f32; 4],
    /// Whether the slanted shelter map should stay active even when surfaces are dry (e.g. falling snow or dust).
    pub shelter_active: bool,
}

impl Default for Rain {
    fn default() -> Self {
        Self {
            from: [0.0, 1.0, 0.0],
            wet: 0.0,
            falling: 0.0,
            seconds: 0.0,
            temperature: 15.0,
            snow: 0.0,
            ice: 0.0,
            melt: 0.0,
            dust: 0.0,
            detail: 2.0,
            wind: [0.0; 2],
            travel: [0.0; 2],
            flash: [0.0; 4],
            shelter_active: false,
        }
    }
}

/// The least height of a unit vector toward the precipitation. Rain or snow that came in flatter
/// would be drawn from too far off.
const LEAST_RISE: f32 = 0.35;
/// How far the wind turns the precipitation before what stands in its way is drawn again.
const LEAN_STEP: f32 = 0.02;

impl Rain {
    pub(super) fn valid(self) -> bool {
        let part = |value: f32| (0.0..=1.0).contains(&value);
        self.from.iter().all(|lane| lane.is_finite())
            && self.from[1] > 0.0
            && part(self.wet)
            && part(self.falling)
            && self.seconds.is_finite()
            && self.temperature.is_finite()
            && part(self.snow)
            && part(self.ice)
            && part(self.melt)
            && part(self.dust)
            && (0.0..=3.0).contains(&self.detail)
            && self.wind.iter().all(|lane| lane.is_finite())
            && self.travel.iter().all(|lane| lane.is_finite())
            && self.flash.iter().all(|lane| lane.is_finite())
            && self.flash[3] >= 0.0
    }

    pub(super) fn shows(&self) -> bool {
        self.wet > 0.0
            || self.falling > 0.0
            || self.snow > 0.0
            || self.ice > 0.0
            || self.dust > 0.0
            || self.flash[3] > 0.0
            || self.shelter_active
    }

    /// The way precipitation comes from, in steps, so that a wind that never rests moves nothing.
    pub(super) fn toward(self) -> Vec3 {
        let [x, y, z] = self.from;
        let lean = glam::Vec2::new(x, z) / y;
        // The slope at which the unit vector rises by the least height.
        let most = (LEAST_RISE.powi(-2) - 1.0).sqrt();
        let lean = (lean.clamp_length_max(most) / LEAN_STEP).round() * LEAN_STEP;
        Vec3::new(lean.x, 1.0, lean.y).normalize()
    }
}

/// The slots of what stands still in the level, from the first of each pair to before the second. As
/// a shader reads them, a last one of zero is every slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Standing([u32; 4]);

impl Standing {
    pub(super) fn new([one, other]: &[Range<u32>; 2]) -> Self {
        let pair = |range: &Range<u32>| [range.start, range.end.max(range.start)];
        let ([a, b], [c, d]) = (pair(one), pair(other));
        Self(match (b, d) {
            (0, 0) => [0, 0, u32::MAX, u32::MAX],
            (_, 0) => [c, d, a, b],
            _ => [a, b, c, d],
        })
    }

    pub(super) const fn lanes(self) -> [u32; 4] {
        self.0
    }

    pub(super) fn holds(self, slot: u32) -> bool {
        let [a, b, c, d] = self.0;
        (a..b).contains(&slot) || (c..d).contains(&slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wind_turns_the_rain_in_steps_and_never_lays_it_flat() {
        let rain = |x: f32| Rain {
            from: [x, 1.0, 0.0],
            wet: 1.0,
            falling: 0.5,
            seconds: 0.0,
            ..Rain::default()
        };
        assert_eq!(rain(0.0).toward(), Vec3::Y);
        assert_eq!(rain(0.301).toward(), rain(0.299).toward());
        assert_ne!(rain(0.301).toward(), rain(0.33).toward());
        assert!(rain(40.0).toward().y > LEAST_RISE - 0.01);
        assert!(
            !Rain {
                from: [0.0, -1.0, 0.0],
                ..rain(0.0)
            }
            .valid()
        );
        assert!(!Rain::default().shows());
        assert!(
            Rain {
                snow: 0.4,
                ..Rain::default()
            }
            .shows()
        );
        assert!(
            Rain {
                ice: 0.5,
                ..Rain::default()
            }
            .shows()
        );
    }

    #[test]
    fn only_the_named_slots_stand() {
        for ranges in [[0..1, 8..12], [8..12, 0..1]] {
            let standing = Standing::new(&ranges);
            let held: Vec<_> = (0..20).filter(|&slot| standing.holds(slot)).collect();
            assert_eq!(held, [0, 8, 9, 10, 11]);
        }
        let one = Standing::new(&[3..5, 0..0]);
        assert!(one.holds(4) && !one.holds(0) && one.lanes()[3] != 0);
        let none = Standing::new(&[0..0, 0..0]);
        assert!((0..9).all(|slot| !none.holds(slot)) && none.lanes()[3] != 0);
    }
}
