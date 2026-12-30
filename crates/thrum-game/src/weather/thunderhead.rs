//! A thunderhead that a rule calls up: where it stands, how far it has grown and where it rains.

use super::moment::{Moment, PARTS, in_rate, part};
use crate::{Data, Num, Seconds, Vec3, num, vec3};

/// How long a thunderhead stands once it has grown, and how long it takes to thin away.
const STANDS: Seconds = Seconds::lit(600.0);
const THINS: Seconds = Seconds::lit(300.0);
/// Its rain in mm an hour, and how far from its middle the rain begins to end and is gone, in metres.
const RAIN: f32 = 40.0;
const REACH: [f32; 2] = [1400.0, 2600.0];

/// The thunderhead that a rule called up, as it is now.
/// ```
/// use thrum::{Thunderhead, prelude::*};
/// let mut weather = Weather::fair();
/// assert!(weather.thunderhead().is_none());
/// weather.call_thunderhead(vec3(900, 0, 0), seconds(60));
/// let thunderhead: Thunderhead = weather.thunderhead().expect("one was called");
/// assert!(thunderhead.grown < 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thunderhead {
    /// The place on the ground under its middle. The height is zero.
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::fair();
    /// weather.call_thunderhead(vec3(900, 40, 0), seconds(60));
    /// assert_eq!(weather.thunderhead().expect("one was called").position.y, 0);
    /// ```
    pub position: Vec3,
    /// How far it has grown, from 0 to 1. It falls again as the cloud thins away.
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::fair();
    /// weather.call_thunderhead(vec3(900, 0, 0), seconds(60));
    /// assert_eq!(weather.thunderhead().expect("one was called").grown, 0);
    /// ```
    pub grown: Num,
}

/// What the world's air holds of a thunderhead. All else follows from how old the air is.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::weather::Called", "weather::thunderhead")]
pub(super) struct Called {
    /// Its middle in the air that the clouds ride in, in `PARTS` of a metre.
    at: [i64; 2],
    /// The way the wind blew.
    heading: [Num; 2],
    /// The age of the air when it was called, in ticks.
    since: u64,
    over: Seconds,
}

impl Called {
    pub(super) fn at_rate(mut self, from: u32, to: u32) -> Self {
        self.since = in_rate(self.since, from, to);
        self
    }

    /// The same thunderhead in the world's air, over the same place, if a rule has only now called it
    /// up. One that has aged in the air of a weather that a rule kept is not the world's any more.
    pub(super) fn just_called(mut self, own: Moment, world: Moment) -> Option<Self> {
        if self.since != own.age {
            return None;
        }
        let place = self.place(own);
        self.at = [0, 1].map(|axis| place[axis].wrapping_sub(world.carried()[axis]));
        self.since = world.age;
        Some(self)
    }

    /// How far it has grown and how far it has thinned.
    fn life(&self, air: Moment) -> (Num, Num) {
        let past = |start: Seconds, over: Seconds| {
            let start = self.since + start.ticks(air.rate);
            let length = over.ticks(air.rate).max(1);
            Num::ratio(air.age.saturating_sub(start).min(length), length)
        };
        let thins = self.over + STANDS;
        (past(Seconds::ZERO, self.over), past(thins, THINS))
    }

    pub(super) fn is_gone(&self, air: Moment) -> bool {
        self.life(air).1 >= Num::ONE
    }

    /// Where the clouds' wind has carried it, in `PARTS` of a metre.
    fn place(&self, air: Moment) -> [i64; 2] {
        [0, 1].map(|axis| self.at[axis].wrapping_add(air.carried()[axis]))
    }

    pub(super) fn now(&self, air: Moment) -> Thunderhead {
        let [x, z] = self.place(air).map(|parts| {
            Num::from(parts.div_euclid(PARTS))
                + Num::ratio(parts.rem_euclid(PARTS).unsigned_abs(), PARTS.unsigned_abs())
        });
        let (grown, thinned) = self.life(air);
        Thunderhead {
            position: vec3(x, 0, z),
            grown: grown * (Num::ONE - thinned),
        }
    }

    /// The cloud that a picture shows.
    #[cfg(feature = "weather")]
    pub(super) fn drawn(&self, air: Moment) -> thrum_cloud_model::Tower {
        let (grown, faded) = self.life(air);
        let [x, z] = self.heading.map(|axis| f64::from(axis.float()));
        let length = x.hypot(z);
        thrum_cloud_model::Tower {
            #[expect(
                clippy::cast_precision_loss,
                reason = "2^53 parts are 137 million kilometres"
            )]
            centre: self.at.map(|parts| parts as f64 / PARTS as f64),
            grown: f64::from(grown.float()).clamp(0.0, 1.0),
            faded: f64::from(faded.float()).clamp(0.0, 1.0),
            heading: [x / length, z / length],
        }
    }
}

impl Called {
    pub(super) fn at(over: Vec3, grows: Seconds, air: Moment, wind: Vec3) -> Self {
        let carried = air.carried();
        let parts = |metres: Num| {
            let whole = metres.floor();
            i64::from(whole.to_i32()) * PARTS
                + i64::from(((metres - whole) * num(65_536.0)).round().to_i32())
        };
        let wind = wind.normalized_or_zero();
        let heading = if wind == Vec3::ZERO {
            [Num::ONE, Num::ZERO]
        } else {
            [wind.x, wind.z]
        };
        Self {
            at: [
                parts(over.x).wrapping_sub(carried[0]),
                parts(over.z).wrapping_sub(carried[1]),
            ],
            heading,
            since: air.age,
            over: grows,
        }
    }
}
impl Thunderhead {
    pub(super) fn rain_at(self, point: Vec3, all: Num) -> Num {
        let away = vec3(point.x - self.position.x, 0, point.z - self.position.z).length();
        let [near, far] = REACH;
        let falls = part(self.grown, 0.7, 1.0) * (Num::ONE - part(away, near, far));
        all.max(falls * num(RAIN))
    }
}
