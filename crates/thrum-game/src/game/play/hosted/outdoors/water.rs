//! The lakes and rivers that a 3D level holds.
//!
//! The level's survey says where water stands and how it moves; this only shows it. All of a level's
//! water is one chart over the terrain's own heights, whatever its lakes and rivers are, so one short
//! path of the surface shader draws it and a new level changes textures alone.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use thrum_render::contribution::FeatureQuality as _;

use thrum_app::GameError;
use thrum_render::{
    contribution::{FeatureEntry, FeaturePlace},
    runtime::FrameError,
    synthetic::SyntheticScene,
};
use thrum_sea_model::{Forcing, Spectrum};
use thrum_water::{Optics, quality::Preset};
use thrum_water_model::{
    Bed, Body, BodyKind, Chart, ChartSamples, Chop, FlowBands, FlowBandsProfile, FlowSample, Gauge,
    Map, River, Stage,
};

use crate::{TestGame, WaterDetail, Weather, level3d::Flooded};

/// The wind that the waves are made for. A calmer one is a share of them, so that a turn of the
/// weather makes no new waves.
const STORM: f64 = 22.0;
/// The wind over water in a scene without weather, in metres a second.
const BREEZE: f64 = 2.5;
/// Wind speed above which gale chop, steepness, and whitecaps intensify strongly.
const GALE_ONSET: f64 = 9.5;
/// Wind speed where gale-force lake chop reaches full prepared amplitude.
const GALE_FULL: f64 = 16.5;
/// How rough a bed is, for the ripples its current raises.
const MANNING: f64 = 0.04;
/// What a river's fall must pass before its water turns white, over the distance.
const WHITE: f64 = 1.0 / 25.0;

/// The renderer's settings for the detail a game asks for. They are the same on every device, and a
/// device that is late with its pictures gives way from there.
const fn quality(detail: WaterDetail) -> Preset {
    match detail {
        WaterDetail::Simple => Preset::Low,
        WaterDetail::Standard => Preset::Medium,
        WaterDetail::Fine => Preset::High,
    }
}

/// The water that a picture shows, and where the next is put.
pub(in super::super) struct Lakes {
    place: FeaturePlace,
    shown: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    land: Option<Arc<Flooded>>,
    map: Option<Arc<Mutex<Map>>>,
    waves: Option<Waves>,
    foam: Option<thrum_water::foam::Input>,
    caustics_sun: Option<Arc<AtomicBool>>,
    notice: Option<String>,
}

/// Instantaneous weather inputs read by the water surface and caustic ladder each frame.
#[derive(Clone, Copy, Debug)]
struct WaterWeather {
    wind: [f64; 2],
    ice: f64,
    direct_sun: bool,
}

/// How high each layer of the prepared waves stands in winds up to a storm.
struct Waves {
    /// The metres a second between the entries.
    step: f64,
    shares: Vec<[f64; 4]>,
}

/// Make the water that stands in the level already, and a place for what is poured later.
pub(super) fn prepare(
    game: &TestGame,
    scene: &mut SyntheticScene,
) -> Result<(Lakes, FeaturePlace), GameError> {
    scene.sun_path = Some(thrum_water::dormant_sun_path());
    let lakes = Lakes {
        place: FeaturePlace::named(thrum_render::contribution::FeatureSlot::Water),
        shown: Mutex::default(),
    };
    let level = &game.session.world.authority.state.environment.level3d;
    if let Some(land) = level.flooded() {
        let mut shown = lakes.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let weather = water_weather(game);
        let water = shown
            .pour(land, weather, game.presentation.look.water)
            .map_err(FrameError::Scene)?;
        shown.heights(level).map_err(FrameError::Scene)?;
        scene.sun_path = water.sun_path_provider().or(scene.sun_path);
        drop(shown);
        lakes.place.put(Some(Box::new(water)));
    }
    let place = lakes.place.clone();
    Ok((lakes, place))
}

/// Whether direct sunbeams reach the water bed clearly enough to form focused caustics.
/// Thick overcast, heavy precipitation, dust storms, dense fog, or solid lake ice extinguish
/// riverbed sunbeams, allowing the caustic ladder to sleep at zero GPU cost.
fn direct_sun_visible(weather: Option<&Weather>) -> bool {
    let Some(weather) = weather else {
        return true;
    };
    let cover = weather.cover_now().float();
    let rain = weather.rain_now().float();
    let snow = weather.snow_now().float();
    let dust = weather.dust_now().float();
    let ice = weather.ice_now().float();
    let fog = weather.fog_now().float();
    !(cover >= 0.72 || rain >= 6.0 || snow >= 5.0 || dust >= 0.35 || ice >= 0.72 || fog >= 0.60)
}

/// The wind over the water in x and z, ice cover from 0 to 1, and whether direct sun reaches the bed.
fn water_weather(game: &TestGame) -> WaterWeather {
    let weather = game
        .session
        .world
        .authority
        .state
        .resources
        .get::<Weather>();
    let direct_sun = direct_sun_visible(weather);
    weather.map_or(
        WaterWeather {
            wind: [BREEZE, 0.0],
            ice: 0.0,
            direct_sun,
        },
        |weather| {
            let wind = weather.wind_now();
            let speed = [wind.x, wind.z].map(|axis| f64::from(axis.float()));
            WaterWeather {
                wind: speed,
                ice: f64::from(weather.ice_now().float()),
                direct_sun,
            }
        },
    )
}

impl Lakes {
    /// Bring the water to the level and the weather of the picture.
    pub(in super::super) fn show(&self, game: &TestGame) {
        let shown = &mut *self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let level = &game.session.world.authority.state.environment.level3d;
        let land = level.flooded();
        let same = match (&shown.land, land) {
            (Some(shown), Some(land)) => Arc::ptr_eq(shown, land) || shown.id() == land.id(),
            (None, None) => true,
            _ => false,
        };
        let weather = water_weather(game);
        if same {
            if let Err(why) = shown.heights(level) {
                shown.notice = Some(why);
            }
            shown.blow(weather);
            return;
        }
        let Some(land) = land else {
            *shown = Shown::default();
            self.place.put(None);
            return;
        };
        let water: Option<Box<dyn FeatureEntry>> =
            match shown.pour(land, weather, game.presentation.look.water) {
                Ok(water) => {
                    if let Err(why) = shown.heights(level) {
                        shown.notice = Some(why);
                    }
                    Some(Box::new(water))
                }
                Err(why) => {
                    shown.notice = Some(format!("the level's water cannot be drawn: {why}"));
                    None
                }
            };
        self.place.put(water);
    }

    pub(in super::super) fn take_notice(&self) -> Option<String> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .notice
            .take()
    }
}

impl Shown {
    fn pour(
        &mut self,
        land: &Arc<Flooded>,
        weather: WaterWeather,
        detail: WaterDetail,
    ) -> Result<thrum_water::Water, String> {
        // Whatever comes of it, this land is not tried again.
        *self = Self {
            land: Some(Arc::clone(land)),
            ..Self::default()
        };
        let [x, z] = weather.wind;
        let speed = x.hypot(z);
        let breadth = f64::from(land.lattice().breadth).max(4.0);
        let forcing = Forcing {
            wind_speed: STORM,
            wind_direction: z.atan2(x),
            fetch: storm_fetch(breadth),
            swells: Vec::new(),
        };
        let mut spectrum = storm_spectrum(&forcing)?;
        if matches!(detail, WaterDetail::Simple) {
            // On Performance/Balanced (`WaterDetail::Simple`), omit sub-5 cm long-wave ocean
            // swell on fetch-limited lakes so `thrum-water` skips `sea long waves` and its
            // filtered cache mips altogether while keeping all three wind-chop cascades active.
            let long_variance: f64 = spectrum
                .long
                .iter()
                .map(|mode| 0.5 * mode.amplitude * mode.amplitude)
                .sum();
            if 4.0 * long_variance.sqrt() < 0.05 {
                spectrum.long.clear();
            }
        }
        let waves = Waves::of(&forcing, breadth, &spectrum)?;
        let mut map = chart(land)?;
        let gains = damped_gains(&waves, speed, weather.ice);
        map.set_wave_gains(0, gains).map_err(|error| said(&error))?;
        let map = Arc::new(Mutex::new(map));
        let steepness =
            thrum_sea_model::contraction_bound(&spectrum.long, 1.0).unwrap_or(f64::INFINITY);
        let mut profile = thrum_water::Profile {
            // Hosted SDK water has no body-force queries (`query: None`), so all three wind
            // cascades are display-only and honor `water.visual_cascade_cadence` on Low/Medium.
            smallest_force_wavelength_m: Some(1_000.0),
            deep_scatter: [0.010, 0.038, 0.030],
            optics: Some(Optics {
                extinction: [0.52, 0.24, 0.32],
                downwelling: [0.30, 0.15, 0.20],
                reflection_reach: 145.0,
                ..Optics::default()
            }),
            scene_mirror: true,
            caustics: true,
            // Simple water omits the underwater lens cut/coverage passes (whose dry-camera proof
            // falls back on cadence-2 wave caches), saving ~0.5–0.9 ms per frame on Performance.
            underwater: !matches!(detail, WaterDetail::Simple),
            ..thrum_water::Profile::default()
        };
        profile.waves.choppiness = (0.88 / steepness).min(4.0);
        let mut water = thrum_water::Water::mapped(Arc::clone(&map), spectrum, profile)
            .map_err(|error| error.to_string())?
            .with_quality(quality(detail));
        if matches!(detail, WaterDetail::Simple) {
            // On Performance/Balanced (`Preset::Low`), ease river flow-band compute cadence
            // (smoothly time-extrapolated between refreshes) and use play-mode depth refinement.
            drop(water.set_quality_knob("river.flow_band_cadence", 4));
            drop(water.set_quality_knob("river.depth_refinement", 0));
            let _ = water.commit_quality_knobs();
        }
        self.foam = Some(water.enable_foam(foam_drift(weather.wind))?);
        let caustics_sun = water.caustics_direct_sun();
        caustics_sun.store(weather.direct_sun, Ordering::Relaxed);
        self.map = Some(map);
        self.waves = Some(waves);
        self.caustics_sun = Some(caustics_sun);
        Ok(water)
    }

    fn heights(&self, level: &crate::level3d::Held) -> Result<(), String> {
        if let Some(map) = &self.map {
            let (changed, heights) = level.stage_heights();
            map.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .set_lake_stages(changed, heights)
                .map_err(|why| said(&why))?;
        }
        Ok(())
    }

    /// Raise or lower the waves with the wind, damp them smoothly toward glass-still as ice
    /// freezes, and sleep underwater caustics when weather blocks direct sunbeams.
    fn blow(&self, weather: WaterWeather) {
        if let Some(sun) = &self.caustics_sun {
            sun.store(weather.direct_sun, Ordering::Relaxed);
        }
        if let (Some(map), Some(waves)) = (&self.map, &self.waves) {
            let [x, z] = weather.wind;
            let mut map = map.lock().unwrap_or_else(PoisonError::into_inner);
            let gains = damped_gains(waves, x.hypot(z), weather.ice);
            // Gains between none and all are always taken, and the same ones write nothing.
            drop(map.set_wave_gains(0, gains));
            if let Some(foam) = &self.foam {
                let changed = foam.set_wind(foam_drift(weather.wind));
                debug_assert!(changed, "the weather always gives a finite wind");
            }
        }
    }
}

/// Effective storm fetch so modest scenic lakes still build steep wind chop and whitecaps in gales.
fn storm_fetch(breadth: f64) -> f64 {
    (breadth * 20.0).clamp(140.0, 2600.0).max(breadth)
}

/// Build the storm spectrum with crisp short-wave steepness so gale crests break cleanly into whitecaps.
fn storm_spectrum(forcing: &Forcing) -> Result<Spectrum, String> {
    const MIN_LONG_AMPLITUDE_M: f64 = 1.0e-4;
    const LONG_DIRECTIONS: usize = 8;
    let base = chop(forcing, STORM)?;
    let mut amplitudes = Vec::with_capacity(
        base.long.len()
            + base
                .cascades
                .iter()
                .map(|band| band.components().len())
                .sum::<usize>(),
    );
    amplitudes.extend(base.long.iter().map(|mode| mode.amplitude));
    // Emphasize steep mid/short chop cascades for vivid gale whitecaps without overtopping lake piers.
    let cascade_boost = [1.18, 1.55, 1.45];
    for (band, boost) in base.cascades.iter().zip(cascade_boost) {
        amplitudes.extend(band.components().iter().map(|mode| mode.amplitude * boost));
    }
    let tail = base.tail_slope_variance * 1.55;
    let mut spectrum = base
        .with_amplitudes(&amplitudes, tail)
        .map_err(|error| format!("storm waves: {error:?}"))?;
    // Fetch-limited scenic lakes concentrate wind energy in the three short-wave cascades
    // (wavelengths < 20 m); most of the 192 ocean-scale long-wave bins (>= 20 m) carry zero
    // or sub-0.1 mm amplitude yet still execute full 192-mode loops per cache texel in
    // `sea long waves`. Retain whole 8-direction radial bands that carry visible energy.
    let mut kept = Vec::with_capacity(spectrum.long.len());
    for band in spectrum.long.as_chunks::<LONG_DIRECTIONS>().0 {
        if band
            .iter()
            .any(|mode| mode.amplitude >= MIN_LONG_AMPLITUDE_M)
        {
            kept.extend_from_slice(band);
        }
    }
    spectrum.long = kept;
    Ok(spectrum)
}

/// Wind vector fed to transported foam so strong winds (`>= 10 m/s`) trigger responsive whitecaps.
fn foam_drift(wind: [f64; 2]) -> [f32; 2] {
    let [x, z] = wind;
    let speed = x.hypot(z);
    let scale = if speed >= 10.0 {
        (speed * 1.25).max(18.0) / speed
    } else {
        1.0
    };
    #[expect(clippy::cast_possible_truncation, reason = "a wind is a few metres")]
    [x * scale, z * scale].map(|axis| axis as f32)
}

/// Smooth Hermite interpolation over `[edge0, edge1]`.
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Combine wind-driven wave gains with smooth ice damping. Long-wave and coarse-cascade
/// displacement damp out faster once an ice shelf forms (`ice >= 0.35`) so the frozen shore
/// shelf stays rigid while open deep water retains crisp wind ripples.
fn damped_gains(waves: &Waves, speed: f64, ice: f64) -> [f64; 4] {
    let ice = ice.clamp(0.0, 1.0);
    let damp = (1.0 - ice).clamp(0.0, 1.0);
    let long_damp = damp * (1.0 - 0.85 * smoothstep(0.20, 0.58, ice));
    let coarse_damp = damp * (1.0 - 0.65 * smoothstep(0.25, 0.68, ice));
    let factors = [long_damp, coarse_damp, damp, damp];
    let raw = waves.in_wind(speed);
    std::array::from_fn(|layer| (raw[layer] * factors[layer] * 64.0).round() / 64.0)
}

fn said(error: &thrum_water_model::WaterError) -> String {
    format!("{}: {}", error.name, error.reason)
}

fn chop(forcing: &Forcing, speed: f64) -> Result<Spectrum, String> {
    thrum_water_model::wind_chop(&Forcing {
        wind_speed: speed,
        ..forcing.clone()
    })
    .map_err(|error| format!("waves: {error:?}"))
}

impl Waves {
    fn of(forcing: &Forcing, calm_fetch: f64, storm: &Spectrum) -> Result<Self, String> {
        const STEPS: u32 = 8;
        let energy = |spectrum: &Spectrum| {
            let of = |waves: &[thrum_sea_model::Component]| -> f64 {
                waves
                    .iter()
                    .map(|wave| wave.amplitude * wave.amplitude)
                    .sum()
            };
            let [a, b, c] = spectrum
                .cascades
                .each_ref()
                .map(|band| of(band.components()));
            [of(&spectrum.long), a, b, c]
        };
        let full = energy(storm);
        let step = STORM / f64::from(STEPS);
        let mut shares = vec![[0.0; 4]];
        for index in 1..=STEPS {
            let speed = step * f64::from(index);
            let gale = smoothstep(GALE_ONSET, GALE_FULL, speed);
            let fetch = calm_fetch + (forcing.fetch - calm_fetch) * gale;
            let here = energy(&chop(
                &Forcing {
                    fetch,
                    ..forcing.clone()
                },
                speed,
            )?);
            // Gentle breezes keep small physical ripples; strong winds surge smoothly into storm chop.
            let breeze_tame = 0.45 + 0.55 * smoothstep(3.0, GALE_ONSET, speed);
            shares.push(std::array::from_fn(|layer| {
                if full[layer] > 0.0 {
                    ((here[layer] / full[layer]).sqrt() * breeze_tame).min(1.0)
                } else {
                    0.0
                }
            }));
        }
        Ok(Self { step, shares })
    }

    /// The gains in a wind, in steps that nobody sees and that write the map a few times in a turn
    /// of the weather. Gentle breezes (`2..4 m/s`) keep calm ripples, while gales (`>= 10 m/s`)
    /// surge responsively into full steep chop.
    fn in_wind(&self, speed: f64) -> [f64; 4] {
        let at = (speed / self.step).min((self.shares.len() - 1) as f64);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a wind is not negative"
        )]
        let first = (at as usize).min(self.shares.len() - 2);
        let part = at - first as f64;
        let gale = smoothstep(GALE_ONSET, GALE_FULL, speed);
        std::array::from_fn(|layer| {
            let [low, high] = [first, first + 1].map(|index| self.shares[index][layer]);
            let base = low + (high - low) * part;
            let responsive = if base > 0.0 {
                (base + (1.0 - base) * gale).min(1.0)
            } else {
                0.0
            };
            (responsive * 64.0).round() / 64.0
        })
    }
}

/// Smooth abrupt river-to-lake mouth drops in visual current and whitewater dissipation along the
/// flow direction across wet cells, preserving mid-river velocity and dry banks while replacing
/// single-cell cutoffs at a mouth with a broad organic estuary plume.
fn feather_mouth_transition(
    wet: &[bool],
    width: usize,
    depth: usize,
    currents: &mut [[f64; 2]],
    loss: &mut [f64],
) {
    const PASSES: usize = 16;
    const OFFSETS: [(isize, isize, f64); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, std::f64::consts::SQRT_2),
        (1, -1, std::f64::consts::SQRT_2),
        (-1, 1, std::f64::consts::SQRT_2),
        (1, 1, std::f64::consts::SQRT_2),
    ];
    let count = width * depth;
    let mut next_currents = vec![[0.0; 2]; count];
    let mut next_loss = vec![0.0; count];
    for _ in 0..PASSES {
        for row in 1..depth.saturating_sub(1) {
            for col in 1..width.saturating_sub(1) {
                let index = row * width + col;
                if !wet[index] {
                    continue;
                }
                let center_c = currents[index];
                let center_l = loss[index];
                let mut sum_c = [center_c[0] * 1.5, center_c[1] * 1.5];
                let mut sum_l = center_l * 1.5;
                let mut weight = 1.5;
                let mut active = center_c[0] != 0.0 || center_c[1] != 0.0 || center_l > 0.0;
                for (dx, dz, dist) in OFFSETS {
                    let nb = row.wrapping_add_signed(dz) * width + col.wrapping_add_signed(dx);
                    if !wet[nb] {
                        continue;
                    }
                    let nb_c = currents[nb];
                    let nb_l = loss[nb];
                    if !active && nb_c[0] == 0.0 && nb_c[1] == 0.0 && nb_l == 0.0 {
                        continue;
                    }
                    active = true;
                    let fx = center_c[0] + nb_c[0];
                    let fz = center_c[1] + nb_c[1];
                    let fmag = fx.hypot(fz);
                    let (align, downstream) = if fmag > 1e-6 {
                        let dot_dir = (dx as f64 * fx + dz as f64 * fz) / (dist * fmag);
                        // Prefer carrying upstream river momentum gently outward into the still
                        // lake bay (`dot_dir < 0` means neighbor sits upstream of `index`).
                        (dot_dir.abs(), if dot_dir < 0.0 { 1.35 } else { 0.85 })
                    } else {
                        (0.0, 1.0)
                    };
                    // Couple strongly along the flow axis with gentle lateral spreading so the
                    // estuary plume flares smoothly into the lake while channels keep their speed.
                    let w = (0.28 + 0.72 * align * align) * downstream / dist;
                    sum_c[0] += nb_c[0] * w;
                    sum_c[1] += nb_c[1] * w;
                    sum_l += nb_l * w;
                    weight += w;
                }
                if active {
                    next_currents[index] = [sum_c[0] / weight, sum_c[1] / weight];
                    next_loss[index] = sum_l / weight;
                } else {
                    next_currents[index] = [0.0; 2];
                    next_loss[index] = 0.0;
                }
            }
        }
        currents.copy_from_slice(&next_currents);
        loss.copy_from_slice(&next_loss);
    }
    // Taper weak numerical tails smoothly down to exact zero across the far lake bay
    // instead of snapping at a sharp contour.
    for index in 0..count {
        let speed = currents[index][0].hypot(currents[index][1]);
        if speed < 0.015 {
            currents[index] = [0.0; 2];
        } else if speed < 0.14 {
            let fade = smoothstep(0.015, 0.14, speed);
            currents[index][0] *= fade;
            currents[index][1] *= fade;
        }
        if loss[index] < 0.5 {
            loss[index] = 0.0;
        } else if loss[index] < 4.0 {
            loss[index] *= smoothstep(0.5, 4.0, loss[index]);
        }
    }
}

/// Smooth flow-band ripple gains gently across wet estuary cells so depth-driven short/long
/// flow ripples blend organically into lake wind chop without a crescent step or mirror-cutoff
/// cliff at the mouth.
fn feather_flow_gains(wet: &[bool], width: usize, depth: usize, gains: &mut [[f64; 2]]) {
    const PASSES: usize = 18;
    const OFFSETS: [(isize, isize, f64); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, std::f64::consts::SQRT_2),
        (1, -1, std::f64::consts::SQRT_2),
        (-1, 1, std::f64::consts::SQRT_2),
        (1, 1, std::f64::consts::SQRT_2),
    ];
    let count = width * depth;
    let mut next = vec![[0.0; 2]; count];
    for _ in 0..PASSES {
        for row in 1..depth.saturating_sub(1) {
            for col in 1..width.saturating_sub(1) {
                let index = row * width + col;
                if !wet[index] {
                    continue;
                }
                let center = gains[index];
                let mut sum = [center[0] * 2.0, center[1] * 2.0];
                let mut weight = 2.0;
                let mut active = center[0] > 0.0 || center[1] > 0.0;
                for (dx, dz, dist) in OFFSETS {
                    let nb = row.wrapping_add_signed(dz) * width + col.wrapping_add_signed(dx);
                    if !wet[nb] {
                        continue;
                    }
                    let nb_g = gains[nb];
                    if !active && nb_g[0] == 0.0 && nb_g[1] == 0.0 {
                        continue;
                    }
                    active = true;
                    let w = 0.5 / dist;
                    sum[0] += nb_g[0] * w;
                    sum[1] += nb_g[1] * w;
                    weight += w;
                }
                next[index] = if active {
                    [sum[0] / weight, sum[1] / weight]
                } else {
                    [0.0; 2]
                };
            }
        }
        gains.copy_from_slice(&next);
    }
    for gain in gains.iter_mut() {
        for band in gain.iter_mut() {
            if *band < 1e-3 {
                *band = 0.0;
            }
        }
    }
}

/// The level's water as one chart on the lattice of its terrain.
fn chart(land: &Flooded) -> Result<Map, String> {
    /// Cells of bank round the lattice: a chart may not lie on its bed's edge, and water that runs
    /// off the terrain has to end there. It stands a little above what is beside it.
    const WALL: usize = 2;
    let lattice = land.lattice();
    let ground = land.ground();
    let cell = f64::from(ground.cell().float());
    let origin = ground.origin();
    let (across, _) = ground.size();
    let [width, depth] = [lattice.width, lattice.depth].map(|count| count + 2 * WALL);
    let count = width * depth;
    let heights = ground.heights();
    let nearest = |at: usize, last: usize| at.saturating_sub(WALL).min(last);
    let mut bed = vec![0.0; count];
    let mut levels = vec![0.0; count];
    let mut currents = vec![[0.0; 2]; count];
    let mut footprint = vec![false; count];
    let mut gains = vec![[0.0; 2]; count];
    let mut loss = vec![0.0; count];
    let bands = FlowBands::new(FlowBandsProfile::default()).map_err(|error| said(&error))?;
    let ripples = Chop {
        band_rms: bands.variances().map(f64::sqrt),
        ..Chop::default()
    };
    let mut wet = vec![false; count];
    let mut runs = false;
    for index in 0..count {
        let column = nearest(index % width, lattice.width - 1);
        let row = nearest(index / width, lattice.depth - 1);
        let here = row * lattice.width + column;
        let height = heights[(row + lattice.first[1]) * across + column + lattice.first[0]];
        bed[index] = f64::from(crate::Num(height).float());
        let level = f64::from(lattice.level[here]);
        if (row + WALL) * width + column + WALL != index {
            bed[index] = bed[index].max(level) + 1.0;
            levels[index] = if level.is_nan() {
                bed[index] - 1.0
            } else {
                level
            };
            continue;
        }
        footprint[index] = !level.is_nan();
        levels[index] = if level.is_nan() {
            bed[index] - 1.0
        } else {
            level
        };
        if !lattice.wet[here] {
            continue;
        }
        wet[index] = true;
        let flow = lattice.flow[here].map(f64::from);
        let speed = flow[0].hypot(flow[1]);
        if speed == 0.0 {
            continue;
        }
        runs = true;
        currents[index] = flow;
        let deep = level - bed[index];
        let slope = f64::from(lattice.slope[here]);
        if slope > WHITE {
            let excess = smoothstep(WHITE, WHITE * 1.45, slope);
            let bank_gate = smoothstep(0.06, 0.24, deep);
            loss[index] = 0.4 * 9_810.0 * deep * speed * slope * excess * bank_gate;
        }
    }
    if runs {
        feather_mouth_transition(&wet, width, depth, &mut currents, &mut loss);
        for index in 0..count {
            if !wet[index] {
                continue;
            }
            let deep = (levels[index] - bed[index]).max(0.0);
            loss[index] *= smoothstep(0.06, 0.24, deep);
            let speed = currents[index][0].hypot(currents[index][1]);
            if speed > 0.0 {
                let raw = ripples.gains(deep, speed, MANNING);
                // Keep river flow ripples lively in calm weather while soft-capping peak short-band
                // slope variance so storm wind chop and planar lake reflections merge across the
                // estuary without snapping off at the mouth.
                let bank_gate = smoothstep(0.06, 0.24, deep);
                gains[index] = [
                    (raw[0] / (1.0 + raw[0] * 1.15)) * bank_gate,
                    (raw[1] / (1.0 + raw[1] * 0.85)) * bank_gate,
                ];
            }
        }
        feather_flow_gains(&wet, width, depth, &mut gains);
    }
    // Ground just past the shore may fall away again, as behind a narrow bank. The map asks that
    // whatever stands beside the chart holds its water, and nothing there is drawn from this bed.
    for index in 0..count {
        if footprint[index] {
            for beside in [index - 1, index + 1, index - width, index + width]
                .into_iter()
                .flat_map(|at| [at - 1, at, at + 1])
            {
                if !footprint[beside] {
                    bed[beside] = bed[beside].max(levels[index] + 0.01);
                }
            }
        }
    }
    let first = |axis: usize, from: crate::Num| {
        f64::from(from.float()) + (lattice.first[axis] as f64 - WALL as f64) * cell
    };
    let bed = Bed::new(
        [first(0, origin.x), first(1, origin.z)],
        cell,
        [width, depth],
        bed,
    )
    .map_err(|error| said(&error))?;
    let still = Stage {
        min: 0.0,
        max: 0.0,
        value: 0.0,
    };
    let name = "the level's water";
    let body = Body {
        name: name.into(),
        kind: BodyKind::Chart(Chart {
            levels: levels.clone(),
            currents: currents.clone(),
            footprint,
            ends: Vec::new(),
        }),
        level: 0.0,
        stage: still,
        fetch: f64::from(lattice.breadth),
        gains: [1.0; 4],
    };
    let limits = thrum_water_model::Profile {
        margin_height: 0.5,
        swash_ratio: 0.6,
    };
    let mut map = Map::prepare(bed, vec![body], limits).map_err(|error| said(&error))?;
    // Still water is a river too, whose current is none, so that a lake that gains one draws with
    // the shaders there are.
    map.set_flow_bands(Some(bands));
    map.add_river(River {
        name: name.into(),
        gauge: Gauge::Stage(still),
        gauges: vec![0.0],
        charts: vec![ChartSamples {
            body: 0,
            samples: vec![FlowSample {
                levels,
                currents,
                loss,
                gains,
            }],
            wetting: Vec::new(),
        }],
    })
    .map_err(|error| said(&error))?;
    if !lattice.lakes.is_empty() {
        let blank = thrum_water_model::LakeCut {
            id: 0,
            sill: f32::MAX,
            margin: f32::MAX,
            river: f32::NEG_INFINITY,
        };
        let mut cuts = vec![blank; count];
        for (i, cell) in lattice.lakes.iter().enumerate() {
            let index = (i / lattice.width + WALL) * width + i % lattice.width + WALL;
            cuts[index] = thrum_water_model::LakeCut {
                id: cell.id,
                sill: cell.sill,
                margin: cell.margin,
                river: cell.river,
            };
        }
        map.install_lakes(cuts).map_err(|why| said(&why))?;
    }
    map.set_flow_bands_enabled(runs);
    Ok(map)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::{Game, Layer, Level3d, LevelMut3d, Num, Result, Scene, Terrain, Water, WaterAt};

    type Height = fn(Num, Num) -> Num;

    /// A pond in level ground, a stream that ends in a tarn, and a steep one that leaves the terrain.
    fn poured(level: &mut LevelMut3d<'_>, which: usize) {
        let ground = Layer::new("ground");
        if which == 0 {
            level.load(&Terrain::flat(96), ground);
            level.pour(Water::lake((4, -6)).dug(20, 3));
            return;
        }
        if which == 3 {
            level.load(
                &Terrain::shaped(96, crate::num(0.5), |x, z| {
                    let along = x.abs() - 22;
                    (along * along + z * z) / 300
                }),
                ground,
            );
            let one = level.pour(Water::lake((-22, 0)).height(0.25));
            let two = level.pour(Water::lake((22, 0)).height(0.75));
            level.set_height(one, 1.05);
            level.set_height(two, 0.32);
            return;
        }
        let shapes: [(i32, Height); 2] = [
            (192, |x, z| x * x / 200 + (Num::from(96) - z) / 100),
            (128, |x, z| x * x / 80 + (Num::from(64) - z) / 14),
        ];
        let (size, shape) = shapes[which - 1];
        level.load(&Terrain::shaped(size, 1, shape), ground);
        let end = if which == 1 {
            level.pour(Water::lake((0, 48)).dug(18, 4));
            48
        } else {
            size / 2
        };
        level.pour(Water::river([
            (5, -size / 2 + 6),
            (-7, -size / 4),
            (0, end),
        ]));
    }

    #[test]
    fn scenic_weather_turns_the_same_stock_of_foam_and_changes_spray() -> Result {
        let game = Game::new("Wind")
            .scene(|scene: &mut Scene| {
                scene.on_enter(|mut level: LevelMut3d<'_>| poured(&mut level, 0));
            })
            .test()?;
        let land = game
            .session
            .world
            .authority
            .state
            .environment
            .level3d
            .flooded()
            .expect("water");
        let air = |wind| super::WaterWeather {
            wind,
            ice: 0.0,
            direct_sun: true,
        };
        let mut shown = super::Shown::default();
        let _water = shown
            .pour(land, air([3., 0.]), super::WaterDetail::Simple)
            .expect("a lake");
        let input = shown.foam.clone().unwrap();
        let revision = || {
            shown
                .map
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .spatial_revision()
        };
        let mut last_speed = 3.0_f64;
        for wind in [[3., 0.], [0., 3.], [0., 15.], [-15., 0.], [0., 0.]] {
            let before = revision();
            shown.blow(air(wind));
            let speed = wind[0].hypot(wind[1]);
            if (speed - last_speed).abs() < f64::EPSILON {
                assert_eq!(before, revision());
            }
            last_speed = speed;
            assert_eq!(input.wind(), super::foam_drift(wind));
        }
        assert!(!input.set_wind([f32::NAN, 0.0]));
        assert_eq!(input.wind(), [0.0, 0.0]);
        Ok(())
    }

    #[test]
    fn the_water_that_is_drawn_is_the_water_that_rules_read() -> Result {
        for which in 0..4 {
            let mut game = Game::new("Water")
                .scene(move |scene: &mut Scene| {
                    scene.on_enter(move |mut level: LevelMut3d<'_>| poured(&mut level, which));
                })
                .test()?;
            let land = game
                .session
                .world
                .authority
                .state
                .environment
                .level3d
                .flooded()
                .expect("water");
            let land = Arc::clone(land);
            let mut map = super::chart(&land).expect("a map");
            let (changed, levels) = game
                .session
                .world
                .authority
                .state
                .environment
                .level3d
                .stage_heights();
            map.set_lake_stages(changed, levels).expect("levels");
            let lattice = land.lattice();
            let (origin, cell) = (land.ground().origin(), land.ground().cell());
            let mut places = Vec::new();
            for row in 0..(lattice.depth - 1) * 3 {
                for column in 0..(lattice.width - 1) * 3 {
                    let at =
                        |first: usize, step: usize| (first as f32) + (step as f32 + 0.37) / 3.0;
                    places.push([
                        origin.x + cell * Num::from(at(lattice.first[0], column)),
                        origin.z + cell * Num::from(at(lattice.first[1], row)),
                    ]);
                }
            }
            let asked = places.clone();
            let read: Vec<Option<WaterAt>> = game.run(move |level: Level3d<'_>| {
                asked.iter().map(|&[x, z]| level.water((x, z))).collect()
            })?;
            let mut wet = 0;
            for (at, read) in places.iter().zip(read) {
                let at = at.map(|axis| f64::from(axis.float()));
                let drawn = map.wet_sample(at);
                wet += usize::from(read.is_some());
                let (height, depth) =
                    drawn.map_or((f64::NAN, 0.0), |water| (water.row.level, water.depth));
                if which == 3 {
                    let expected = read.map_or(0., |sample| f64::from(sample.depth.float()));
                    assert!(
                        (depth - expected).abs() < 0.05,
                        "{at:?} drew {depth}, rule read {expected}"
                    );
                }
                match read {
                    // The map's ground is curved within a cell, where the level's is two triangles.
                    None => assert!(depth < 0.1, "{which}: only drawn at {at:?}, {depth} deep"),
                    Some(read) if drawn.is_none() => {
                        assert!(read.depth < 0.1, "{which}: not drawn at {at:?}, {read:?}");
                    }
                    Some(read) => {
                        let off = (height - f64::from(read.height.float())).abs();
                        assert!(off < 0.05, "{which}: {off} m apart at {at:?}");
                    }
                }
            }
            assert!(wet > 1000, "{which}: {wet}");
        }
        Ok(())
    }

    #[test]
    fn gale_waves_surge_while_calm_stays_gentle_and_ice_damps_to_still() {
        let breadth = 37.2;
        let forcing = super::Forcing {
            wind_speed: super::STORM,
            wind_direction: 0.25,
            fetch: super::storm_fetch(breadth),
            swells: Vec::new(),
        };
        let spectrum = super::storm_spectrum(&forcing).expect("storm spectrum");
        let waves = super::Waves::of(&forcing, breadth, &spectrum).expect("wave shares");

        let hs = 4.0 * spectrum.variance().sqrt();
        let jac_var: f64 = spectrum
            .cascades
            .iter()
            .flat_map(thrum_sea_model::Cascade::components)
            .map(|mode| {
                let [kx, kz] = mode.wave_vector;
                0.5 * mode.amplitude.powi(2) * (kx * kx + kz * kz)
            })
            .sum();
        let steepness =
            thrum_sea_model::contraction_bound(&spectrum.long, 1.0).unwrap_or(f64::INFINITY);
        let choppiness = (0.88 / steepness).min(4.0);
        assert!(
            thrum_sea_model::contraction_bound(&spectrum.long, choppiness)
                .is_ok_and(|bound| bound < 0.9),
            "long-wave contraction must stay strictly below 0.9"
        );
        let calm = super::damped_gains(&waves, 3.0, 0.0);
        let gale15 = super::damped_gains(&waves, 15.0, 0.0);
        let gale18 = super::damped_gains(&waves, 18.0, 0.0);

        // Calm breeze (2..4 m/s) remains gentle and rippled rather than stormy.
        for layer in 1..4 {
            assert!(
                calm[layer] < 0.35,
                "calm breeze layer {layer} should stay gentle: {calm:?}"
            );
            assert!(
                gale15[layer] > 0.85,
                "15 m/s gale layer {layer} should be choppy: {gale15:?}"
            );
            assert!(
                gale18[layer] >= gale15[layer] && gale18[layer] > 0.95,
                "18 m/s gale layer {layer} should reach full chop: {gale18:?}"
            );
        }

        // Ice cover damps waves monotonically down to glass-still at ice = 1.0.
        let half_ice = super::damped_gains(&waves, 16.0, 0.5);
        let deep_ice = super::damped_gains(&waves, 16.0, 0.92);
        let solid_ice = super::damped_gains(&waves, 16.0, 1.0);
        for layer in 1..4 {
            assert!(half_ice[layer] < gale15[layer] * 0.65);
            assert!(deep_ice[layer] <= 0.12);
            assert_eq!(solid_ice[layer], 0.0);
        }

        // Pruned storm spectrum omits zero/sub-0.1 mm ocean-scale long modes while keeping
        // 8-direction bands intact for crest extraction and leaving Hs / whitecap steepness exact.
        assert!(
            spectrum.long.len().is_multiple_of(8) && spectrum.long.len() <= 16,
            "lake fetch should prune negligible long-wave modes, got {}",
            spectrum.long.len()
        );
        // Verify significant wave height stays energetic yet safely below the pier deck (+0.37 m).
        assert!(
            (0.26..=0.48).contains(&hs),
            "storm Hs should be visibly choppy without overtopping piers: {hs:.3} m"
        );
        // Verify cascade Jacobian variance is strong enough for gale whitecaps.
        assert!(
            jac_var > 0.06,
            "gale Jacobian variance should trigger whitecaps: {jac_var:.4}"
        );
        // Foam wind vector boosts strong winds into full whitecap regime while leaving calm untouched.
        assert!(super::foam_drift([15.0, 0.0])[0] >= 18.0);
        assert!((super::foam_drift([3.0, 0.0])[0] - 3.0).abs() < 1e-4);

        // Partial freeze damps long-wave displacement more strongly than short open-water ripples.
        let partial = super::damped_gains(&waves, 6.0, 0.52);
        let open = super::damped_gains(&waves, 6.0, 0.0);
        assert!(
            partial[0] <= open[0] * 0.25 + 1.0 / 64.0,
            "partial freeze should nearly zero long-wave ice-edge sway: open={open:?}, partial={partial:?}"
        );
    }

    #[test]
    fn caustics_sleep_under_occluding_weather_and_wake_in_sunlit_modes() {
        use crate::{Weather, num};

        assert!(super::direct_sun_visible(None));
        assert!(super::direct_sun_visible(Some(&Weather::clear())));
        assert!(super::direct_sun_visible(Some(&Weather::fair())));
        assert!(super::direct_sun_visible(Some(&Weather::cloudy())));
        assert!(super::direct_sun_visible(Some(&Weather::misty())));
        assert!(super::direct_sun_visible(Some(&Weather::windy())));

        // Sunlit partial freeze & warm thaw keep riverbed caustics active in open water.
        let partial_freeze = Weather::clear().temperature(-6).ice(num(0.52));
        let sunlit_thaw = Weather::fair()
            .cover(num(0.25))
            .temperature(14)
            .ice(num(0.54));
        assert!(super::direct_sun_visible(Some(&partial_freeze)));
        assert!(super::direct_sun_visible(Some(&sunlit_thaw)));

        // Overcast, rain, storms, snow, blizzard, sandstorm, thick fog, and deep ice sleep caustics.
        assert!(!super::direct_sun_visible(Some(&Weather::overcast())));
        assert!(!super::direct_sun_visible(Some(&Weather::rainy())));
        assert!(!super::direct_sun_visible(Some(&Weather::storm())));
        assert!(!super::direct_sun_visible(Some(&Weather::thunderstorm())));
        assert!(!super::direct_sun_visible(Some(&Weather::snowy())));
        assert!(!super::direct_sun_visible(Some(&Weather::blizzard())));
        assert!(!super::direct_sun_visible(Some(&Weather::dust_storm())));
        assert!(!super::direct_sun_visible(Some(&Weather::foggy())));
        assert!(!super::direct_sun_visible(Some(&Weather::freezing())));
        let deep_ice = Weather::clear().temperature(-12).ice(num(0.92));
        assert!(!super::direct_sun_visible(Some(&deep_ice)));
        let heavy_ice = Weather::clear().temperature(-8).ice(num(0.74));
        assert!(!super::direct_sun_visible(Some(&heavy_ice)));
        let dusty_gale = Weather::windy().dust(num(0.45));
        assert!(!super::direct_sun_visible(Some(&dusty_gale)));
        let dense_mist = Weather::misty().cover(num(0.06)).fog(num(0.68));
        assert!(!super::direct_sun_visible(Some(&dense_mist)));
        let heavy_clouds = Weather::cloudy().cover(num(0.74));
        assert!(!super::direct_sun_visible(Some(&heavy_clouds)));
        let thick_fog = Weather::foggy().cover(num(0.35)).fog(num(0.88));
        assert!(!super::direct_sun_visible(Some(&thick_fog)));
    }

    #[test]
    fn river_to_lake_mouth_transitions_smoothly_without_cliff() -> Result {
        use crate::{Angle, num};
        let game = Game::new("Mouth")
            .scene(|scene: &mut Scene| {
                scene.on_enter(|mut level: LevelMut3d<'_>| {
                    let ground = Layer::new("ground");
                    level.load(
                        &Terrain::shaped(256, 1, |x, z| {
                            let valley_z = (num(22.0) - z).max(Num::ZERO);
                            let fall = valley_z / 38;
                            let dx_east = (x - 26).max(Num::ZERO);
                            let east_rise = dx_east * dx_east / 110;
                            let dx_west = (-x - 15).max(Num::ZERO);
                            let west_rise = dx_west * dx_west / 68;
                            let dz_south = (z - 54).max(Num::ZERO);
                            let south_rise = dz_south * dz_south / 130;
                            let wave = |at: Num, period: f32| Angle::turns(at / num(period)).sin();
                            let hollows = wave(x + z / 3, 7.5) * wave(z - x / 4, 9.0) * num(0.045);
                            fall + east_rise + west_rise + south_rise + hollows
                        }),
                        ground,
                    );
                    level.pour(Water::lake((6, 36)).dug(21, 2.5));
                    let course = [(14, -84), (9, -48), (15, -18), (11, 2), (8, 22)];
                    level.pour(Water::river(course).width(5).depth(0.65));
                });
            })
            .test()?;
        let land = game
            .session
            .world
            .authority
            .state
            .environment
            .level3d
            .flooded()
            .expect("water");
        let map = super::chart(land).expect("chart");
        let river = map.river(0).expect("river");
        let sample = &river.charts[0].samples[0];
        let (origin, cell, [width, _]) = map.bed().lattice();
        let at = |x: f64, z: f64| -> usize {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "sampled points lie inside the water chart lattice"
            )]
            let col = ((x - origin[0]) / cell).round() as usize;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "sampled points lie inside the water chart lattice"
            )]
            let row = ((z - origin[1]) / cell).round() as usize;
            row * width + col
        };
        let mut prev_speed: Option<f64> = None;
        let mut prev_loss: Option<f64> = None;
        let mut prev_gain: Option<f64> = None;
        let mut max_speed_step = 0.0_f64;
        let mut max_loss_step = 0.0_f64;
        let mut max_gain_step = 0.0_f64;
        for z in 12..=28 {
            let idx = at(8.0, f64::from(z));
            let spd = sample.currents[idx][0].hypot(sample.currents[idx][1]);
            let ls = sample.loss[idx];
            let gn = sample.gains[idx][0].max(sample.gains[idx][1]);
            if let (Some(ps), Some(pl), Some(pg)) = (prev_speed, prev_loss, prev_gain) {
                max_speed_step = max_speed_step.max((ps - spd).abs());
                max_loss_step = max_loss_step.max((pl - ls).abs());
                max_gain_step = max_gain_step.max((pg - gn).abs());
            }
            prev_speed = Some(spd);
            prev_loss = Some(ls);
            prev_gain = Some(gn);
        }
        // Before feathering, z=19->20 dropped speed by 2.61 m/s and loss by 369 W/m² in one metre.
        assert!(
            max_speed_step < 0.75,
            "mouth current should taper smoothly across cells, got max step {max_speed_step:.3} m/s"
        );
        assert!(
            max_loss_step < 140.0,
            "mouth whitewater loss should taper smoothly across cells, got max step {max_loss_step:.1} W/m²"
        );
        assert!(
            max_gain_step < 0.25,
            "mouth flow-band gains should taper smoothly across cells, got max step {max_gain_step:.3}"
        );
        // Grazing wet bank cells (`depth <= 0.06 m`) stay free of whitewater foam smear.
        let bed_heights = map.bed().heights();
        for idx in 0..sample.levels.len() {
            let deep = sample.levels[idx] - bed_heights[idx];
            if (0.0..=0.06).contains(&deep) {
                assert_eq!(
                    sample.loss[idx], 0.0,
                    "grazing bank cell (depth {deep:.3} m) must not carry mouth foam loss"
                );
            }
        }
        // Mid-river speed and foam upstream stay energetic while far lake water remains still.
        let upstream = at(8.0, 16.0);
        let far_lake = at(6.0, 44.0);
        let up_speed = sample.currents[upstream][0].hypot(sample.currents[upstream][1]);
        let far_speed = sample.currents[far_lake][0].hypot(sample.currents[far_lake][1]);
        assert!(
            up_speed > 2.2,
            "upstream river should keep energetic current: {up_speed:.3} m/s"
        );
        assert_eq!(far_speed, 0.0, "far lake water must remain still");
        Ok(())
    }
}
