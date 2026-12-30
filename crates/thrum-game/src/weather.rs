//! Weather that rules read and change: cloud, wind, rain, snow, fog, dust, temperature, ice,
//! lightning, and how wet or snow-covered the ground is.
//!
//! [`Weather`] holds where a turn comes from, where it goes and how far it is, and its present
//! value is worked out from those, so nothing drifts and a turn lands exactly. What must not jump
//! when a rule replaces the whole value is in [`Air`]: how far the wind has carried the clouds,
//! wetness, accumulated snowpack, water freezing, and active lightning. The world keeps one `Air`
//! across its scenes. Only the step moves it on, and every `Weather` a rule reads holds a copy. So
//! a game that saves its weather saves the air too, and [`Weather::join`] takes it back when that
//! save is restored.

#[cfg(not(thrum_flat))]
use crate::WaterAt;
use crate::{Angle, Data, Num, Seconds, Vec3, num, vec3};

mod cover;
mod moment;
use moment::{Moment, PARTS, along, in_rate, part};
mod lightning;
mod thunderhead;

pub use lightning::LightningStrike;
pub use thunderhead::Thunderhead;

/// Parts of a metre in which a gust's phase is counted. Three waves of whole cycles in
/// `GUST_TILE` metres keep every phase exact in a [`Num`].
const GUST_PARTS: i64 = 1024;
const GUST_TILE: i64 = 1024;
/// Whole cycles along x and z in one tile, and each wave's share of the gust.
const GUSTS: [([i64; 2], f32); 3] = [([7, 2], 0.2), ([-5, 13], 0.12), ([19, 11], 0.08)];
/// The most a rule may ask of the wind, in metres a second.
const WIND_LIMIT: f32 = 200.0;
/// Air temperature bounds, in degrees Celsius.
const TEMP_MIN: f32 = -50.0;
const TEMP_MAX: f32 = 50.0;
/// Surface state bits set explicitly by a caller before joining into a world's air.
const EXPLICIT_WETNESS: u8 = 1 << 0;
const EXPLICIT_SNOW: u8 = 1 << 1;
const EXPLICIT_ICE: u8 = 1 << 2;

/// What the air has done since the game's first weather.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::weather::Air", "weather")]
pub(crate) struct Air {
    /// How far the wind near the ground has carried the air along x and z, in `PARTS` of a metre.
    travel: [i64; 2],
    /// The same, one tick before.
    before: [i64; 2],
    age: u64,
    wetness: Num,
    snow_cover: Num,
    ice_cover: Num,
    /// Bitmask of surface fields set explicitly since the last join or step.
    explicit: u8,
    rate: u32,
    /// The thunderhead that a rule called up.
    tower: Option<thunderhead::Called>,
    /// Active lightning strike or sheet flash.
    strike: Option<lightning::ActiveStrike>,
    /// Next scheduled tick for an automatic thunderstorm strike.
    next_strike: u64,
}

impl Air {
    fn moment(&self) -> Moment {
        Moment {
            age: self.age,
            rate: self.rate,
            travel: self.travel,
        }
    }
    fn new(rate: u32) -> Self {
        Self {
            travel: [0; 2],
            before: [0; 2],
            age: 0,
            wetness: Num::ZERO,
            snow_cover: Num::ZERO,
            ice_cover: Num::ZERO,
            explicit: 0,
            rate,
            tower: None,
            strike: None,
            next_strike: 0,
        }
    }

    fn step(&mut self, now: Conditions) {
        self.before = self.travel;
        for (travel, speed) in self.travel.iter_mut().zip([now.wind.x, now.wind.z]) {
            let parts = (speed * num(65_536.0) / self.rate).round().to_i32();
            *travel = travel.wrapping_add(i64::from(parts));
        }
        self.age += 1;
        let minutes = Num::ONE / (60 * self.rate);

        // Snow accumulation (at or below 2 C) and thawing (above 0 C, accelerated by warm rain).
        let mut meltwater = Num::ZERO;
        if now.snow > Num::ZERO && now.temperature <= 2 {
            let cold_share = ((num(2.0) - now.temperature) / 3).clamp(num(0.25), Num::ONE);
            let gain = (now.snow / 12 * cold_share * minutes).min(Num::ONE);
            self.snow_cover = (self.snow_cover + (Num::ONE - self.snow_cover) * gain).min(Num::ONE);
        } else if self.snow_cover > Num::ZERO && now.temperature > Num::ZERO {
            let melt =
                ((now.temperature / 10 * num(0.45) + now.rain / 15) * minutes).min(self.snow_cover);
            self.snow_cover = (self.snow_cover - melt).max(Num::ZERO);
            meltwater += melt * num(1.8);
        }

        // Water & puddle freezing below 0 C and thawing above 0 C.
        if now.temperature < Num::ZERO {
            let freeze_rate = ((-now.temperature / 10) * num(0.55) * minutes).min(Num::ONE);
            self.ice_cover =
                (self.ice_cover + (Num::ONE - self.ice_cover) * freeze_rate).min(Num::ONE);
        } else if self.ice_cover > Num::ZERO && now.temperature > Num::ZERO {
            let thaw =
                ((now.temperature / 10 * num(0.50) + now.rain / 20) * minutes).min(self.ice_cover);
            self.ice_cover = (self.ice_cover - thaw).max(Num::ZERO);
            meltwater += thaw * num(0.8);
        }

        // Open ground wetness: rises with rain and snowmelt, dries slowly when warm and dry,
        // and holds steady while frozen.
        self.wetness = if now.rain > Num::ZERO {
            self.wetness + (Num::ONE - self.wetness) * (now.rain / 6 * minutes).min(Num::ONE)
        } else if meltwater > Num::ZERO {
            (self.wetness + (Num::ONE - self.wetness) * meltwater.min(Num::ONE)).min(Num::ONE)
        } else if now.temperature <= Num::ZERO {
            self.wetness
        } else {
            (self.wetness - num(0.1) * minutes).max(Num::ZERO)
        };

        self.explicit = 0;
        self.tower = self.tower.filter(|called| !called.is_gone(self.moment()));
        lightning::step(
            self.moment(),
            &mut self.strike,
            &mut self.next_strike,
            now.lightning,
        );
    }

    /// The same air in a world that ticks at another rate.
    fn at(mut self, rate: u32) -> Self {
        self.age = in_rate(self.age, self.rate, rate);
        self.next_strike = in_rate(self.next_strike, self.rate, rate);
        self.tower = self.tower.map(|called| called.at_rate(self.rate, rate));
        self.strike = self.strike.map(|strike| strike.at_rate(self.rate, rate));
        self.rate = rate;
        self
    }

    /// The share of the mean wind that blows at a point, from 0.6 to 1.4.
    fn gust(&self, point: Vec3) -> Num {
        let at = [point.x, point.z].map(|axis| {
            let parts = GUST_PARTS as f32;
            i64::from((axis * parts).round().to_i32())
        });
        let from = |axis: usize| at[axis] - self.travel[axis] / (PARTS / GUST_PARTS);
        let [x, z] = [from(0), from(1)];
        let tile = GUST_TILE * GUST_PARTS;
        GUSTS
            .iter()
            .fold(Num::ONE, |gust, &([along_x, along_z], share)| {
                let phase = (along_x * x + along_z * z).rem_euclid(tile);
                gust + Angle::turns(Num::from(phase) / Num::from(tile)).sin() * share
            })
    }
}

/// The wind near the ground as a picture shows it.
#[cfg(thrum_play)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Breeze {
    /// The mean wind along x and z, in metres a second.
    pub(crate) wind: [f32; 2],
    /// How far it has carried the air, in metres.
    pub(crate) travel: [f64; 2],
}

/// Whole cycles of each gust along x and z in 1,024 m, and its share, as [`Air::gust`] has them.
#[cfg(thrum_play)]
pub(crate) fn gusts() -> [[f32; 3]; 3] {
    #[expect(clippy::cast_precision_loss, reason = "a few cycles")]
    GUSTS.map(|([x, z], share)| [x as f32, z as f32, share])
}

/// One state of the sky and air.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::weather::Conditions", "weather")]
struct Conditions {
    /// The share of the sky that is cloud.
    cover: Num,
    /// The kind of cloud: 0 is a storm's deck and 1 is separate heaps.
    kind: Num,
    wind: Vec3,
    rain: Num,
    snow: Num,
    fog: Num,
    dust: Num,
    temperature: Num,
    lightning: Num,
}

impl Conditions {
    const fn new(cover: f32, kind: f32, wind: f32, rain: f32) -> Self {
        Self {
            cover: num(cover),
            kind: num(kind),
            wind: Vec3::lit(wind, 0.0, 0.0),
            rain: num(rain),
            snow: Num::ZERO,
            fog: Num::ZERO,
            dust: Num::ZERO,
            temperature: num(15.0),
            lightning: Num::ZERO,
        }
    }

    /// The same sky, with a kind of cloud that can cover as much of it as is asked for.
    fn covering(self) -> Self {
        Self {
            kind: cover::covering(self.kind, self.cover),
            ..self
        }
    }

    /// The state `share` of the way through a turn.
    ///
    /// Out of a clear sky and into one, cloud keeps its kind and gathers or goes. Between two skies
    /// with cloud the kind moves so that the sky closes, or opens, at an even pace.
    fn turned(self, to: Self, share: Num) -> Self {
        let clear = |side: &Self| side.cover <= Num::ZERO;
        if share >= Num::ONE {
            return to;
        }
        if share <= Num::ZERO && !clear(&self) {
            return self;
        }
        let even = smooth(share);
        let (cover, kind) = if clear(&self) {
            // There is no cloud to show that the kind changes at once.
            (blend(self.cover, to.cover, even), to.kind)
        } else if clear(&to) {
            (blend(self.cover, to.cover, even), self.kind)
        } else if closed(self.kind) <= closed(to.kind) {
            self.closing(to, even)
        } else {
            to.closing(self, Num::ONE - even)
        };
        let rain = if to.rain > self.rain {
            part(share, 0.5, 1.0)
        } else {
            part(share, 0.0, 0.33)
        };
        let snow = if to.snow > self.snow {
            part(share, 0.4, 1.0)
        } else {
            part(share, 0.0, 0.4)
        };
        Self {
            cover,
            kind,
            wind: self.wind + (to.wind - self.wind) * share,
            rain: blend(self.rain, to.rain, rain),
            snow: blend(self.snow, to.snow, snow),
            fog: blend(self.fog, to.fog, even),
            dust: blend(self.dust, to.dust, even),
            temperature: blend(self.temperature, to.temperature, share),
            lightning: blend(self.lightning, to.lightning, even),
        }
    }

    /// The cover and the kind on the way from this sky to one whose kind is more closed.
    ///
    /// Heaps grow until they are banks, and from there the cover follows what each kind can cover.
    fn closing(&self, shut: Self, even: Num) -> (Num, Num) {
        let [from, end] = [closed(self.kind), closed(shut.kind)];
        if from == end {
            let kind = blend(self.kind, shut.kind, even);
            return (blend(self.cover, shut.cover, even), kind);
        }
        let kind = kind_of(blend(from, end, even));
        let heaps = part(BANKS, from.float(), end.float());
        // What the first banks cover, and how far they have closed since.
        let first = kind_of(from.max(BANKS).min(end));
        let [least, now, most] = [first, kind, shut.kind].map(cover::most);
        let banks = if heaps > Num::ZERO {
            let share = shut.cover * least / most;
            share.clamp(self.cover.min(shut.cover), self.cover.max(shut.cover))
        } else {
            self.cover
        };
        let closed = if even <= heaps {
            Num::ZERO
        } else if most > least {
            ((now - least) / (most - least)).clamp(Num::ZERO, Num::ONE)
        } else {
            (even - heaps) / (Num::ONE - heaps)
        };
        // Heaps that are nearly banks still take a while to grow.
        let grown = if heaps > Num::ZERO {
            (even / heaps.max(num(0.2))).min(Num::ONE)
        } else {
            Num::ONE
        };
        let cover = blend(self.cover, blend(banks, shut.cover, closed), grown);
        (cover, kind)
    }
}

fn blend(from: Num, to: Num, share: Num) -> Num {
    from + (to - from) * share
}

/// How closed the sky looks under each kind of cloud, from heaps through banks to a storm's deck.
/// Nearly all of the closing happens between the kinds 0.55 and 0.42.
const CLOSED: [(f32, f32); 6] = [
    (0.0, 1.0),
    (0.3, 0.667),
    (0.4, 0.55),
    (0.6, 0.47),
    (0.75, 0.42),
    (1.0, 0.0),
];
/// How closed the sky looks where heaps have become banks.
const BANKS: Num = num(0.3);

fn closed(kind: Num) -> Num {
    along(&CLOSED.map(|(closed, kind)| (-kind, closed)), -kind)
}

fn kind_of(closed: Num) -> Num {
    along(&CLOSED, closed)
}

fn smooth(share: Num) -> Num {
    share * share * (num(3.0) - share * 2)
}

/// The weather of a scene: clouds, wind, rain, snow, fog, dust, temperature, lightning, wetness,
/// snowpack accumulation, and frozen water.
///
/// A scene has weather when its description says `scene.weather(..)`. Rules then read it as
/// `Res<Weather>` and change it as `ResMut<Weather>`.
/// ```
/// use thrum::prelude::*;
/// #[derive(Resource)] struct Boss { angry: bool }
/// fn field(scene: &mut Scene) {
///     scene.weather(Weather::fair());
///     scene.rules(mood);
/// }
/// fn mood(mut weather: ResMut<Weather>, boss: Res<Boss>) {
///     let next = if boss.angry { Weather::storm() } else { Weather::fair() };
///     weather.turn_to(next, seconds(40));
/// }
/// let mut game = Game::new("Field").resource(Boss { angry: true }).scene(field).test().unwrap();
/// game.step_for(seconds(41)).unwrap();
/// assert_eq!(game.resource::<Weather>().unwrap().rain_now(), 30);
/// ```
#[derive(crate::Resource, Copy)]
#[thrum_schema("thrum::Weather", "weather")]
pub struct Weather {
    from: Conditions,
    to: Conditions,
    /// What the last turn was asked for. A setter moves `from` and `to` away from it, and asking
    /// for the same weather again must still change nothing.
    asked: Conditions,
    /// The turn's length, and how many ticks of it have gone. Both are zero between turns. A weather
    /// that is in no world yet cannot know how long a tick is, so the length is a time.
    length: Seconds,
    gone: u64,
    air: Air,
}

impl Weather {
    fn of(cover: f32, kind: f32, wind: f32, rain: f32) -> Self {
        let now = Conditions::new(cover, kind, wind, rain);
        Self {
            from: now,
            to: now,
            asked: now,
            length: Seconds::ZERO,
            gone: 0,
            // The rate of the world replaces this one in `join`.
            air: Air::new(60),
        }
    }

    /// No cloud, and a wind of 2 metres a second.
    /// ```
    /// assert_eq!(thrum::Weather::clear().cover_now(), 0);
    /// ```
    pub fn clear() -> Self {
        Self::of(0.0, 1.0, 2.0, 0.0).temperature(18)
    }

    /// Scattered heaps of cloud, and a wind of 4 metres a second.
    /// ```
    /// use thrum::prelude::*;
    /// assert_eq!(Weather::fair().wind_now(), vec3(4, 0, 0));
    /// ```
    pub fn fair() -> Self {
        Self::of(0.42, 1.0, 4.0, 0.0).temperature(17)
    }

    /// Broken banks of cloud, and a wind of 6 metres a second.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::cloudy().cover_now() > Weather::fair().cover_now());
    /// ```
    pub fn cloudy() -> Self {
        Self::of(0.6, 0.667, 6.0, 0.0).temperature(15)
    }

    /// A closed grey deck, and a wind of 5 metres a second.
    /// ```
    /// assert_eq!(thrum::Weather::overcast().cover_now(), 1);
    /// ```
    pub fn overcast() -> Self {
        Self::of(1.0, 0.33, 5.0, 0.0).temperature(11)
    }

    /// A closed deck, a wind of 8 metres a second and 6 mm of rain an hour.
    /// ```
    /// assert_eq!(thrum::Weather::rainy().rain_now(), 6);
    /// ```
    pub fn rainy() -> Self {
        Self::of(1.0, 0.17, 8.0, 6.0).temperature(9)
    }

    /// A low dark deck, a wind of 16 metres a second and 30 mm of rain an hour.
    /// ```
    /// assert_eq!(thrum::Weather::storm().rain_now(), 30);
    /// ```
    pub fn storm() -> Self {
        Self::of(1.0, 0.0, 16.0, 30.0).temperature(12)
    }

    /// A dark brooding storm with heavy rain, fierce gusts, mist, and active lightning strikes.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::thunderstorm().rain_now() >= 30);
    /// ```
    pub fn thunderstorm() -> Self {
        Self::of(1.0, 0.0, 19.0, 36.0)
            .fog(0.18)
            .lightning(1.0)
            .temperature(11)
    }

    /// Cool air with soft ground mist pooling in hollows and along water, catching sun shafts.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::misty().fog_now() > 0);
    /// ```
    pub fn misty() -> Self {
        Self::of(0.55, 0.52, 2.5, 0.0).fog(0.42).temperature(9)
    }

    /// Thick layered fog shrouding the landscape with drifting wisps and glowing lamp cones.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::foggy().fog_now() > Weather::misty().fog_now());
    /// ```
    pub fn foggy() -> Self {
        Self::of(0.88, 0.34, 2.0, 0.0).fog(0.85).temperature(7)
    }

    /// Strong gusting wind driving leaves, sand, grass waves, and choppy water.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::windy().wind_now().length() >= 14);
    /// ```
    pub fn windy() -> Self {
        Self::of(0.58, 0.62, 15.0, 0.0).dust(0.22).temperature(14)
    }

    /// A howling wind-driven sand and dust storm with ochre dust veils and saltating ground streamers.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::dust_storm().dust_now() > 0.7);
    /// ```
    pub fn dust_storm() -> Self {
        Self::of(0.72, 0.38, 21.0, 0.0).dust(0.92).temperature(31)
    }

    /// Steady snowfall under a winter deck at sub-zero temperature that accumulates snow on open surfaces.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::snowy().snow_now() > 0 && Weather::snowy().temperature_now() < 0);
    /// ```
    pub fn snowy() -> Self {
        Self::of(0.96, 0.28, 7.5, 0.0)
            .snow(14)
            .fog(0.16)
            .temperature(-3)
    }

    /// A fierce blizzard with blinding wind-driven snow, drifting spindrift, and deep cold.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::blizzard().snow_now() > Weather::snowy().snow_now());
    /// ```
    pub fn blizzard() -> Self {
        Self::of(1.0, 0.06, 18.0, 0.0)
            .snow(36)
            .fog(0.42)
            .temperature(-11)
    }

    /// Crisp sub-zero winter air with frozen lakes, frosted ground, and light snow cover.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::freezing().ice_now() > 0.5 && Weather::freezing().temperature_now() < 0);
    /// ```
    pub fn freezing() -> Self {
        Self::of(0.35, 0.80, 5.0, 0.0)
            .temperature(-9)
            .ice(0.85)
            .snow_cover(0.35)
    }

    /// This weather with another wind: the way the air moves, in metres a second. Its height is ignored.
    /// ```
    /// use thrum::prelude::*;
    /// assert_eq!(Weather::fair().wind(vec3(0, 0, -8)).wind_now(), vec3(0, 0, -8));
    /// ```
    #[must_use]
    pub fn wind(mut self, wind: Vec3) -> Self {
        self.set_wind(wind);
        self.asked = self.to;
        self
    }

    /// This weather with this much rain, in millimetres an hour.
    /// ```
    /// use thrum::Weather;
    /// assert_eq!(Weather::storm().rain(0).rain_now(), 0);
    /// ```
    #[must_use]
    pub fn rain(mut self, mm_an_hour: impl Into<Num>) -> Self {
        self.set_rain(mm_an_hour);
        self.asked = self.to;
        self
    }

    /// This weather with this much snowfall, in millimetres water-equivalent an hour.
    /// ```
    /// use thrum::Weather;
    /// assert_eq!(Weather::overcast().snow(12).snow_now(), 12);
    /// ```
    #[must_use]
    pub fn snow(mut self, mm_an_hour: impl Into<Num>) -> Self {
        self.set_snow(mm_an_hour);
        self.asked = self.to;
        self
    }

    /// This weather with ground fog and mist density from 0 (clear) to 1 (dense fog).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::fair().fog(0.5).fog_now(), num(0.5));
    /// ```
    #[must_use]
    pub fn fog(mut self, density: impl Into<Num>) -> Self {
        self.set_fog(density);
        self.asked = self.to;
        self
    }

    /// This weather with airborne sand and dust intensity from 0 (none) to 1 (sandstorm).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::windy().dust(0.6).dust_now(), num(0.6));
    /// ```
    #[must_use]
    pub fn dust(mut self, intensity: impl Into<Num>) -> Self {
        self.set_dust(intensity);
        self.asked = self.to;
        self
    }

    /// This weather at this air temperature in degrees Celsius (`-50` to `50`).
    /// Below zero snow accumulates and water freezes; above zero snow and ice melt.
    /// ```
    /// use thrum::Weather;
    /// assert_eq!(Weather::clear().temperature(-5).temperature_now(), -5);
    /// ```
    #[must_use]
    pub fn temperature(mut self, celsius: impl Into<Num>) -> Self {
        self.set_temperature(celsius);
        self.asked = self.to;
        self
    }

    /// This weather with electrical storm activity from 0 (none) to 1 (frequent strikes).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::storm().lightning(0.8).lightning_activity_now(), num(0.8));
    /// ```
    #[must_use]
    pub fn lightning(mut self, activity: impl Into<Num>) -> Self {
        self.set_lightning(activity);
        self.asked = self.to;
        self
    }

    /// Start with this share of open-ground snow cover, from 0 (bare) to 1 (deep snowpack).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::snowy().snow_cover(0.75).snow_cover_now(), num(0.75));
    /// ```
    #[must_use]
    pub fn snow_cover(mut self, amount: impl Into<Num>) -> Self {
        self.set_snow_cover(amount);
        self
    }

    /// Start with this share of water and puddle freezing, from 0 (liquid) to 1 (frozen solid).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::clear().temperature(-6).ice(0.6).ice_now(), num(0.6));
    /// ```
    #[must_use]
    pub fn ice(mut self, amount: impl Into<Num>) -> Self {
        self.set_ice(amount);
        self
    }

    /// Start with this share of open-ground wetness, from 0 (dry) to 1 (soaked with puddles).
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::rainy().wetness(0.9).wetness_now(), num(0.9));
    /// ```
    #[must_use]
    pub fn wetness(mut self, amount: impl Into<Num>) -> Self {
        self.set_wetness(amount);
        self
    }

    /// This weather with this share of the sky in cloud, from 0 to 1. Banks and decks close the sky at 1,
    /// and the heaps of a fair sky stand apart at any share.
    /// ```
    /// use thrum::{Weather, num};
    /// assert_eq!(Weather::fair().cover(0.25).cover_now(), num(0.25));
    /// ```
    #[must_use]
    pub fn cover(mut self, share: impl Into<Num>) -> Self {
        self.set_cover(share);
        self.asked = self.to;
        self
    }

    /// Turn to another weather over a time. Asking again for the weather it was last asked for
    /// changes nothing, so a rule may say this every tick, and what a setter changed stays changed.
    /// ```
    /// use thrum::prelude::*;
    /// fn worsen(mut weather: ResMut<Weather>) { weather.turn_to(Weather::storm(), seconds(40)); }
    /// ```
    pub fn turn_to(&mut self, next: Self, over: Seconds) {
        if next.asked == self.asked {
            return;
        }
        let from = self.now();
        *self = Self {
            from,
            to: next.to,
            asked: next.asked,
            length: over,
            gone: 0,
            air: self.air,
        };
        self.settle();
    }

    /// Change the wind from this tick, and leave the rest of a turn alone.
    /// ```
    /// use thrum::prelude::*;
    /// fn call_wind(mut weather: ResMut<Weather>, tick: Tick) {
    ///     let raised = weather.wind_now() + vec3(3, 0, 0) * tick.dt();
    ///     weather.set_wind(raised);
    /// }
    /// ```
    pub fn set_wind(&mut self, wind: Vec3) {
        let limit = |axis: Num| axis.clamp(-WIND_LIMIT, WIND_LIMIT);
        let wind = vec3(limit(wind.x), 0, limit(wind.z));
        self.from.wind = wind;
        self.to.wind = wind;
    }

    /// Change the rain from this tick, in millimetres an hour, and leave the rest of a turn alone.
    /// ```
    /// fn stop(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_rain(0); }
    /// ```
    pub fn set_rain(&mut self, mm_an_hour: impl Into<Num>) {
        let rain = mm_an_hour.into().max(Num::ZERO);
        self.from.rain = rain;
        self.to.rain = rain;
    }

    /// Change the snowfall from this tick, in millimetres water-equivalent an hour.
    /// ```
    /// fn blizzard(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_snow(25); }
    /// ```
    pub fn set_snow(&mut self, mm_an_hour: impl Into<Num>) {
        let snow = mm_an_hour.into().max(Num::ZERO);
        self.from.snow = snow;
        self.to.snow = snow;
    }

    /// Change the ground fog and mist density from this tick, from 0 to 1.
    /// ```
    /// fn roll_in(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_fog(0.6); }
    /// ```
    pub fn set_fog(&mut self, density: impl Into<Num>) {
        let fog = density.into().clamp(Num::ZERO, Num::ONE);
        self.from.fog = fog;
        self.to.fog = fog;
    }

    /// Change the airborne sand and dust intensity from this tick, from 0 to 1.
    /// ```
    /// fn gust(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_dust(0.8); }
    /// ```
    pub fn set_dust(&mut self, intensity: impl Into<Num>) {
        let dust = intensity.into().clamp(Num::ZERO, Num::ONE);
        self.from.dust = dust;
        self.to.dust = dust;
    }

    /// Change the air temperature from this tick, in degrees Celsius (`-50` to `50`).
    /// ```
    /// fn chill(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_temperature(-6); }
    /// ```
    pub fn set_temperature(&mut self, celsius: impl Into<Num>) {
        let temp = celsius.into().clamp(TEMP_MIN, TEMP_MAX);
        self.from.temperature = temp;
        self.to.temperature = temp;
    }

    /// Change electrical storm activity from this tick, from 0 to 1.
    /// ```
    /// fn charge(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_lightning(1); }
    /// ```
    pub fn set_lightning(&mut self, activity: impl Into<Num>) {
        let lightning = activity.into().clamp(Num::ZERO, Num::ONE);
        self.from.lightning = lightning;
        self.to.lightning = lightning;
    }

    /// Set accumulated open-ground snow cover directly, from 0 to 1.
    /// ```
    /// fn blanket(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_snow_cover(0.8); }
    /// ```
    pub fn set_snow_cover(&mut self, amount: impl Into<Num>) {
        self.air.snow_cover = amount.into().clamp(Num::ZERO, Num::ONE);
        self.air.explicit |= EXPLICIT_SNOW;
    }

    /// Set water and puddle freezing progression directly, from 0 to 1.
    /// ```
    /// fn freeze(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_ice(0.7); }
    /// ```
    pub fn set_ice(&mut self, amount: impl Into<Num>) {
        self.air.ice_cover = amount.into().clamp(Num::ZERO, Num::ONE);
        self.air.explicit |= EXPLICIT_ICE;
    }

    /// Set open-ground wetness directly, from 0 to 1.
    /// ```
    /// fn soak(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_wetness(1); }
    /// ```
    pub fn set_wetness(&mut self, amount: impl Into<Num>) {
        self.air.wetness = amount.into().clamp(Num::ZERO, Num::ONE);
        self.air.explicit |= EXPLICIT_WETNESS;
    }

    /// Change the share of the sky in cloud from this tick, and leave the rest of a turn alone.
    /// ```
    /// fn part(mut weather: thrum::ResMut<'_, thrum::Weather>) { weather.set_cover(0.3); }
    /// ```
    pub fn set_cover(&mut self, share: impl Into<Num>) {
        let cover = share.into().clamp(Num::ZERO, Num::ONE);
        self.from.cover = cover;
        self.to.cover = cover;
    }

    /// How hard it rains, in millimetres an hour.
    /// ```
    /// fn wet(weather: thrum::Res<'_, thrum::Weather>) -> bool { weather.rain_now() > 0 }
    /// ```
    pub fn rain_now(&self) -> Num {
        self.now().rain
    }

    /// How hard it snows, in millimetres water-equivalent an hour.
    /// ```
    /// fn snowing(weather: thrum::Res<'_, thrum::Weather>) -> bool { weather.snow_now() > 0 }
    /// ```
    pub fn snow_now(&self) -> Num {
        self.now().snow
    }

    /// Present ground fog and mist density, from 0 to 1.
    /// ```
    /// fn misty(weather: thrum::Res<'_, thrum::Weather>) -> bool { weather.fog_now() > 0.2 }
    /// ```
    pub fn fog_now(&self) -> Num {
        self.now().fog
    }

    /// Present airborne sand and dust intensity, from 0 to 1.
    /// ```
    /// fn dusty(weather: thrum::Res<'_, thrum::Weather>) -> bool { weather.dust_now() > 0.2 }
    /// ```
    pub fn dust_now(&self) -> Num {
        self.now().dust
    }

    /// Present air temperature in degrees Celsius.
    /// ```
    /// fn frosty(weather: thrum::Res<'_, thrum::Weather>) -> bool { weather.temperature_now() < 0 }
    /// ```
    pub fn temperature_now(&self) -> Num {
        self.now().temperature
    }

    /// Present thunderstorm lightning activity, from 0 to 1.
    /// ```
    /// assert!(thrum::Weather::thunderstorm().lightning_activity_now() > 0);
    /// ```
    pub fn lightning_activity_now(&self) -> Num {
        self.now().lightning
    }

    /// Accumulated snowpack on open ground, from 0 (bare) to 1 (deep snow).
    /// ```
    /// assert!(thrum::Weather::freezing().snow_cover_now() > 0);
    /// ```
    pub fn snow_cover_now(&self) -> Num {
        self.air.snow_cover
    }

    /// Water and puddle freezing progression, from 0 (liquid) to 1 (frozen solid).
    /// ```
    /// assert!(thrum::Weather::freezing().ice_now() > 0.5);
    /// ```
    pub fn ice_now(&self) -> Num {
        self.air.ice_cover
    }

    /// How frozen a sampled point of water is, from 0 (liquid) to 1 (solid ice), matching the
    /// renderer's shoreline-first and flow-resisting freeze rule.
    /// ```
    /// use thrum::{WaterAt, Weather, Vec3, num};
    /// let shallow = WaterAt { height: num(0.0), depth: num(0.2), flow: Vec3::ZERO };
    /// let rapids = WaterAt { height: num(0.0), depth: num(1.5), flow: thrum::vec3(1.5, 0, 0) };
    /// let cold = Weather::clear().temperature(-8).ice(0.5);
    /// assert!(cold.surface_ice_at(shallow) > cold.surface_ice_at(rapids));
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn surface_ice_at(&self, water: WaterAt) -> Num {
        if self.air.ice_cover <= Num::ZERO {
            return Num::ZERO;
        }
        let depth_resist = (water.depth / num(2.5)).clamp(Num::ZERO, Num::ONE) * num(0.52);
        let flow_resist = (water.flow.length() / num(1.4)).clamp(Num::ZERO, Num::ONE) * num(0.44);
        let resist = depth_resist + flow_resist;
        let reach = self.air.ice_cover * num(1.08) - num(0.04);
        ((reach - (resist - num(0.09))) / num(0.15)).clamp(Num::ZERO, Num::ONE)
    }

    /// Effective horizontal visibility distance in metres from fog, rain, snow, and dust.
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::foggy().visibility_now() < Weather::clear().visibility_now());
    /// ```
    pub fn visibility_now(&self) -> Num {
        let now = self.now();
        let extinction = num(0.0001)
            + now.fog * num(0.045)
            + now.dust * num(0.038)
            + (now.snow / 40).min(Num::ONE) * num(0.025)
            + (now.rain / 40).min(Num::ONE) * num(0.012);
        (num(3.0) / extinction).clamp(num(12.0), num(30_000.0))
    }

    /// The mean wind in metres a second, without its gusts.
    /// ```
    /// use thrum::prelude::*;
    /// assert_eq!(Weather::storm().wind_now(), vec3(16, 0, 0));
    /// ```
    pub fn wind_now(&self) -> Vec3 {
        self.now().wind
    }

    /// The wind at a place in metres a second, with its gusts, from 0.6 to 1.4 of the mean.
    /// A gust rides with the air. The height of the place is ignored.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Kite;
    /// fn fly(weather: Res<Weather>, mut kites: Query<&mut Transform3d, With<Kite>>, tick: Tick) {
    ///     for at in &mut kites {
    ///         let wind = weather.wind_at(at.position);
    ///         at.position += wind * tick.dt();
    ///     }
    /// }
    /// ```
    pub fn wind_at(&self, point: Vec3) -> Vec3 {
        self.wind_now() * self.air.gust(point)
    }

    /// How much of the sky is cloud, from 0 to 1.
    /// ```
    /// assert_eq!(thrum::Weather::storm().cover_now(), 1);
    /// ```
    pub fn cover_now(&self) -> Num {
        self.now().cover
    }

    /// How wet open ground is, from 0 to 1. It rises in minutes of the weather's rain and snowmelt
    /// and takes longer to dry. A thunderhead's own rain falls at one place, and is not in it.
    /// ```
    /// use thrum::prelude::*;
    /// fn grip(weather: Res<Weather>) -> Num { Num::ONE - weather.wetness_now() * 0.4 }
    /// ```
    pub fn wetness_now(&self) -> Num {
        self.air.wetness
    }

    fn now(&self) -> Conditions {
        let length = self.ticks();
        if self.gone >= length {
            self.to.covering()
        } else {
            let share = Num::ratio(self.gone, length);
            self.from.turned(self.to.covering(), share)
        }
    }

    /// The turn's length in ticks of the world.
    fn ticks(&self) -> u64 {
        self.length.ticks(self.air.rate)
    }

    /// Forget a turn that has ended, so that two weathers that are the same compare the same.
    fn settle(&mut self) {
        if self.gone >= self.ticks() {
            self.from = self.to;
            self.length = Seconds::ZERO;
            self.gone = 0;
        }
    }

    fn step(&mut self) {
        if self.length > Seconds::ZERO {
            self.gone += 1;
            self.settle();
        }
        let now = self.now();
        self.air.step(now);
    }

    /// The wind of a picture `share` of the way from the last tick but one to the last.
    #[cfg(thrum_play)]
    pub(crate) fn breeze(&self, share: f64) -> Breeze {
        let air = &self.air;
        let wind = self.wind_now();
        Breeze {
            wind: [wind.x, wind.z].map(Num::float),
            travel: [0, 1].map(|axis| {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "2^53 parts are 137 million kilometres"
                )]
                let [from, to] = [air.before, air.travel].map(|at| at[axis] as f64 / PARTS as f64);
                from + (to - from) * share
            }),
        }
    }

    /// Whether it rains, snows, blows dust, has fog, lightning, snowpack, or will by the end of a turn.
    #[cfg(any(feature = "weather", feature = "sound"))]
    pub(crate) fn may_rain(&self) -> bool {
        self.from.rain.max(self.to.rain) > Num::ZERO
            || self.from.snow.max(self.to.snow) > Num::ZERO
            || self.from.fog.max(self.to.fog) > Num::ZERO
            || self.from.dust.max(self.to.dust) > Num::ZERO
            || self.from.lightning.max(self.to.lightning) > Num::ZERO
            || self.air.snow_cover > Num::ZERO
            || self.air.tower.is_some()
            || self.air.strike.is_some()
    }

    /// The sky a picture shows. A paused game shows its last tick, and the clouds stand still.
    #[cfg(feature = "weather")]
    pub(crate) fn shown(&self, paused: bool) -> Shown {
        let now = self.now();
        let number = |value: Num| f64::from(value.float());
        let metres = |parts: [i64; 2]| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "2^53 parts are 137 million kilometres"
            )]
            parts.map(|axis| 2.0 * axis as f64 / PARTS as f64)
        };
        let air = &self.air;
        Shown {
            coverage: number(cover::coverage(now.kind, now.cover)),
            kind: number(now.kind),
            wind: [now.wind.x, now.wind.z].map(|axis| 2.0 * number(axis)),
            travel: metres(air.travel),
            before: metres(if paused { air.travel } else { air.before }),
            #[expect(clippy::cast_precision_loss, reason = "a tick count fits")]
            age: air.age as f64 / f64::from(air.rate),
            tower: air.tower.map(|called| called.drawn(air.moment())),
        }
    }

    /// Take on the air of the world that a rule or a scene brings this weather to.
    ///
    /// The air that has blown for longer stays. A weather just made, or one that a rule kept from
    /// earlier, takes the world's, so no cloud jumps. A world that a save is restored to starts with
    /// new air, so the weather from the save brings its own. Explicit surface settings on a fresh
    /// weather (`age == 0`) or an in-place rule update (`age == world.age`) are preserved.
    pub(crate) fn join(&mut self, world: Air) {
        self.gone = in_rate(self.gone, self.air.rate, world.rate);
        let mut own = self.air.at(world.rate);
        let explicit = own.explicit;
        own.explicit = 0;
        self.air = if own.age > world.age {
            own
        } else {
            let called = || {
                own.tower
                    .and_then(|called| called.just_called(own.moment(), world.moment()))
            };
            let struck = || {
                own.strike
                    .and_then(|strike| strike.just_struck(own.age, world.age))
            };
            let surface = |bit: u8, own_val: Num, world_val: Num| {
                if ((explicit & bit) != 0 && (own.age == 0 || own.age == world.age))
                    || (own.age == 0 && own_val > Num::ZERO)
                {
                    own_val
                } else {
                    world_val
                }
            };
            Air {
                wetness: surface(EXPLICIT_WETNESS, own.wetness, world.wetness),
                snow_cover: surface(EXPLICIT_SNOW, own.snow_cover, world.snow_cover),
                ice_cover: surface(EXPLICIT_ICE, own.ice_cover, world.ice_cover),
                explicit: 0,
                tower: world.tower.or_else(called),
                strike: world.strike.or_else(struck),
                ..world
            }
        };
    }

    pub(crate) fn air(&self) -> Air {
        self.air
    }
}

/// The clouds of one tick, in the numbers that draw them.
#[cfg(feature = "weather")]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct Shown {
    /// The coverage of the cloud model, which is not the share of the sky.
    pub(crate) coverage: f64,
    pub(crate) kind: f64,
    /// The clouds' own wind and travel, in metres.
    pub(crate) wind: [f64; 2],
    pub(crate) travel: [f64; 2],
    pub(crate) before: [f64; 2],
    pub(crate) age: f64,
    pub(crate) tower: Option<thrum_cloud_model::Tower>,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl Weather {
    pub(crate) fn sky_cover(&self) -> [f32; 2] {
        let now = self.now();
        [now.cover, now.kind].map(Num::float)
    }
}

/// Give the weather of a scene that opens the world's air. A restored world starts with new air.
pub(crate) fn enter(
    resources: &mut crate::definition::resources::Resources,
    air: &mut Option<Air>,
    rate: u32,
    restored: bool,
) {
    if restored {
        *air = None;
    }
    if let Some(weather) = resources.get_mut::<Weather>() {
        let air = *air.get_or_insert_with(|| Air {
            explicit: 0,
            ..weather.air.at(rate)
        });
        weather.join(air);
    }
}

/// Move the weather and its air one tick on. A predicted tick moves its own copy the same way.
pub(crate) fn step(resources: &mut crate::definition::resources::Resources) -> Option<Air> {
    let weather = resources.get_mut::<Weather>()?;
    weather.step();
    Some(weather.air)
}

impl Weather {
    /// Call up a thunderhead over a place: a cloud four kilometres high that grows there over a
    /// time, rides away on the clouds' wind, stands ten minutes and thins away in five. It is there
    /// in any weather, for every player, and under it it is dark and it rains. A closed deck hides the
    /// cloud and goes dark where it stands.
    ///
    /// The clouds' wind is twice the wind at the ground, so one that is to come overhead is called
    /// up against the wind. There is one at a time: while it is in the sky, calling another changes
    /// nothing, so a rule may say this every tick.
    /// ```
    /// use thrum::prelude::*;
    /// fn omen(mut weather: ResMut<Weather>) {
    ///     weather.call_thunderhead(vec3(-6000, 0, -3000), seconds(90));
    /// }
    /// ```
    pub fn call_thunderhead(&mut self, over: Vec3, grows: Seconds) {
        if self.air.tower.is_some() {
            return;
        }
        self.air.tower = Some(thunderhead::Called::at(
            over,
            grows,
            self.air.moment(),
            self.wind_now(),
        ));
    }

    /// The thunderhead in the sky, if a rule called one up and it has not thinned away.
    /// ```
    /// use thrum::prelude::*;
    /// fn near(weather: Res<Weather>) -> bool {
    ///     weather.thunderhead().is_some_and(|cloud| cloud.position.length() < 4000)
    /// }
    /// ```
    pub fn thunderhead(&self) -> Option<Thunderhead> {
        self.air.tower.map(|called| called.now(self.air.moment()))
    }

    /// How hard it rains at a place, in millimetres an hour: the weather's rain, and a
    /// thunderhead's under its middle once it has nearly grown.
    /// ```
    /// use thrum::prelude::*;
    /// fn soaked(weather: Res<Weather>, at: Vec3) -> bool { weather.rain_at(at) > 20 }
    /// ```
    pub fn rain_at(&self, point: Vec3) -> Num {
        let all = self.rain_now();
        let Some(cloud) = self.thunderhead() else {
            return all;
        };
        cloud.rain_at(point, all)
    }
}

impl Weather {
    /// Trigger an immediate deterministic cloud-to-ground lightning strike at `at`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(15, 0, -50));
    /// assert!(weather.lightning_now().is_some());
    /// ```
    pub fn strike_lightning(&mut self, at: Vec3) {
        self.air.strike = Some(lightning::ActiveStrike::at(self.air.moment(), at));
    }

    /// The active lightning strike or sheet flash at this tick, if one is flashing.
    ///
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::fair().lightning_now().is_none());
    /// ```
    pub fn lightning_now(&self) -> Option<LightningStrike> {
        self.air
            .strike
            .filter(|strike| !strike.is_gone(self.air.moment()))
            .map(|strike| strike.now(self.air.moment()))
    }
}

#[cfg(test)]
mod tests;
