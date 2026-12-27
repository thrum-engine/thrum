//! The weather battery's valley, shelter shed, river, lake, material yard, and live rules.

use thrum::prelude::*;

/// Solid terrain, buildings, and props.
pub const GROUND: Layer = Layer::new("ground");
/// Solid tree trunks.
pub const TREES: Layer = Layer::new("trees");

/// Parameterized scene covering all nine weather battery modes and close-up POIs.
#[derive(Scene)]
pub struct Battery {
    /// Scenario index `0..=13`:
    /// 0=Clear, 1=Overcast, 2=WindSand, 3=FogMist, 4=Rain, 5=Thunderstorm, 6=Snow, 7=FreezeMelt,
    /// 8=Transitions, 9=CloudTransit, 10=IndoorCloudLight, 11=NightThunderstorm,
    /// 12=GoldenSunbreakRain, 13=SnowAlbedoLight.
    pub mode: u32,
    /// Camera angle: `0` = holistic wide view, `1` = POI A close-up, `2` = POI B close-up.
    pub view: u32,
    /// Sub-phase for stateful modes (e.g. Snow fresh/blizzard/sunlit, FreezeMelt partial/deep/thaw).
    pub phase: u32,
    /// Optional explicit Sun elevation in degrees (`0` uses each mode's default).
    pub sun: i32,
    /// Whether to gently pan the camera and run dynamic weather evolution.
    pub animate: bool,
}

impl Default for Battery {
    fn default() -> Self {
        Self {
            mode: 0,
            view: 0,
            phase: 0,
            sun: 0,
            animate: true,
        }
    }
}

/// A campfire whose heat is doused by open-sky rain or snow.
#[derive(Component)]
pub struct Fire {
    /// Remaining heat from `0` (out) to `1` (blazing).
    pub heat: Num,
}

/// Shadow-free offset point light paired with a campfire (`0` = shed hearth, `1` = yard firepit).
#[derive(Component)]
pub struct FireLight {
    /// Fire slot index matching [`FIRES`].
    pub index: u32,
    /// Remaining heat mirrored from the paired [`Fire`] (`0` = out, `1` = blazing).
    pub heat: Num,
}

/// A pale rising wisp of steam or smoke drifting off a rain-quenched campfire.
#[derive(Component)]
pub struct SteamWisp {
    /// Staggered phase slot `0..3` along the rising plume.
    pub slot: u32,
    /// Visibility/size factor from `0` (hidden) to `1` (active plume).
    pub active: Num,
}

/// A street or porch lamp light source (placed clear of its bulb housing for clean shadows).
#[derive(Component)]
pub struct Lamp {
    /// Whether this lamp hangs under the shed porch eave (versus a tall outdoor streetlamp).
    pub is_porch: bool,
}

/// The glowing glass bulb mesh paired with a street or porch [`Lamp`].
#[derive(Component)]
pub struct LampBulb;

/// Warm indoor tungsten table lamp inside the windowed weather cabin (on at night, off by day).
#[derive(Component)]
pub struct CabinLamp;

/// The glowing shade mesh paired with [`CabinLamp`].
#[derive(Component)]
pub struct CabinLampBulb;

/// A leaf or wooden marker drifting on the river that freezes solid in lake/river ice.
#[derive(Component)]
pub struct RiverLeaf;

/// One articulated segment of the orange-and-white striped windsock reacting to `weather.wind_at`.
#[derive(Component)]
pub struct WindSock {
    /// Normalized wind deflection `0..=1`.
    pub strain: Num,
    /// Segment index from wide mast mouth (`0`) to tapered downwind tail (`3`).
    pub segment: u32,
}

/// A thin interior lining panel inside the shed walls and floor used to preserve warm dark-wood
/// sky-occlusion parity on `Look` presets with ray-traced bounce disabled.
#[derive(Component)]
pub struct ShedInterior {
    /// Whether this panel lines the north brick wall (versus timber planks).
    pub is_brick: bool,
}

/// Sheltered fire inside the shed (seated flush on the y = 1.02 stone hearth pad) and exposed
/// fire in the open yard (seated flush on the y = 0.8604 dark slate terrace lane).
pub const FIRES: [Vec3; 2] = [Vec3::lit(-7.4, 1.02, -5.0), Vec3::lit(0.8, 0.861, -4.6)];

/// Swivel pivot at the top of the windsock mast beside the shed.
pub const WINDSOCK_PIVOT: Vec3 = Vec3::lit(-3.8, 4.02, -7.8);

/// Sculpted valley height: gentle southward slope toward a natural lake basin, flanking ridges,
/// a natural downhill grade beneath the stone runoff ramp, a gently carved river estuary channel
/// easing smoothly down to lake level, and shallow micro-hollows for puddles and wind-drifted snow.
pub fn height(x: Num, z: Num) -> Num {
    let smooth = |t: Num| {
        let u = t.clamp(Num::ZERO, Num::ONE);
        u * u * (Num::from(3) - u * 2)
    };
    let valley_z = (num(22.0) - z).max(Num::ZERO);
    let fall = valley_z / 38;
    let dx_east = (x - 26).max(Num::ZERO);
    let east_rise = dx_east * dx_east / 110;
    let dx_west = (-x - 15).max(Num::ZERO);
    let west_rise = dx_west * dx_west / 115;
    let dz_south = (z - 54).max(Num::ZERO);
    let south_rise = dz_south * dz_south / 210;
    // Steep alpine rock escarpment band on the western and southern valley walls so the
    // `SoilAsset::ROCK` cliff face reaches true 45-58 deg steepness and sheds winter snow
    // cleanly, while `ridge_cap` strictly preserves the upper saddle silhouette and sun
    // clearance across Clear, Fog sun shafts, and sunlit Snow views. Taper the western cliff
    // smoothly north of the shed so the northern terrain boundary has no abrupt cliff dropoff.
    let west_cliff_z = smooth((z + 24) / 32);
    let cliff_west = (-x - 34).max(Num::ZERO);
    let cliff_south = (z - 78).max(Num::ZERO);
    let cliff_band = cliff_west * cliff_west * west_cliff_z / 13 + cliff_south * cliff_south / 16;
    let wave = |at: Num, period: f32| Angle::turns(at / num(period)).sin();
    let hollows = wave(x + z / 3, 7.5) * wave(z - x / 4, 9.0) * num(0.045);
    // Gentle downhill drainage apron beneath the stone runoff ramp (x ~ -2.6, z > 0.2)
    // so the sloped stone face extends cleanly toward the lake while staying above lake level.
    let ramp_x = (Num::ONE - (x + num(2.6)).abs() / num(3.4)).clamp(Num::ZERO, Num::ONE);
    let ramp_in = ((z - num(0.2)) / num(1.6)).clamp(Num::ZERO, Num::ONE);
    let ramp_out = ((num(17.0) - z) / num(11.0)).clamp(Num::ZERO, Num::ONE);
    let ramp_grade = ramp_x * ramp_in * ramp_out * num(0.32);
    let ldx = x - 6;
    let ldz = z - 36;
    // Match the valley amphitheatre's 0.5 ridge slope so western/southern hills keep crisp sun
    // clearance across Clear afternoon, Fog sun shafts, and sunlit Snow scenes.
    let lake_far = vec2(ldx, ldz).length();
    let ridge_cap = (lake_far - num(18.6)).max(Num::ZERO) * num(0.5) - num(0.044);
    let base = (fall - ramp_grade + east_rise + west_rise + south_rise + cliff_band + hollows)
        .min(ridge_cap);
    // Smooth concave lake basin centered at (6, 36) with organic wandering shoreline and gentle
    // sandy beach grade (~0.12-0.16 m/m) so the shoreline has no abrupt rim cliff at the pier or
    // river mouth.
    let shore_wobble = Angle::turns(ldx * num(0.065) + ldz * num(0.04)).sin() * num(1.3)
        + Angle::turns(ldx * num(0.035) - ldz * num(0.075)).sin() * num(1.0);
    let r_outer = num(21.5) + shore_wobble;
    let lake_u = (Num::ONE - (ldx * ldx + ldz * ldz) / (r_outer * r_outer)).max(Num::ZERO);
    let lake_bowl = lake_u * lake_u * num(2.55);
    // Gently carved lower river valley and flared estuary channel from z = -24..34 overlapping
    // smoothly into the lake basin so the visible river stays below the whitewater cliff
    // threshold and the submerged bed grades monotonically into deep water with no mouth sill.
    let rx_center = num(11.0) - num(0.175) * (z - 2).clamp(num(-28.0), num(28.0));
    let mouth_flare = smooth((z - 8) / 14);
    let half_w = num(4.6) + num(2.2) * mouth_flare;
    let cross = Num::ONE - smooth((x - rx_center).abs() / half_w);
    let along_in = smooth((z + 24) / 38);
    let along_out = Num::ONE - smooth((z - 24) / 10);
    let river_inlet = cross * along_in * along_out * num(0.44);
    base - lake_bowl - river_inlet
}

/// The valley's terrain with grass meadow, sandy beach shore, and steep rocky cliffs.
pub fn land() -> Terrain {
    Terrain::shaped(256, 1, height)
        .material(SoilAsset::GRASS)
        .shore(SoilAsset::SAND)
        .steep(SoilAsset::ROCK)
}

/// Configure each mode's initial weather cleanly on scene entry.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn setup_weather(place: Res<'_, Battery>, mut weather: ResMut<'_, Weather>) {
    *weather = match place.mode {
        1 => Weather::overcast(),
        2 => match place.phase {
            0 => Weather::dust_storm().wind(vec3(18, 0, 4)),
            _ => Weather::windy().wind(vec3(16, 0, 4)).dust(0.45),
        },
        3 => {
            if place.view == 2 || place.phase >= 1 {
                Weather::foggy().cover(0.35).fog(0.88).wind(vec3(2, 0, 1))
            } else if place.view == 1 {
                Weather::misty().cover(0.06).fog(0.68).wind(vec3(3, 0, 1))
            } else {
                Weather::misty().cover(0.18).fog(0.62).wind(vec3(3, 0, 1))
            }
        }
        4 => Weather::storm().rain(32).wind(vec3(11, 0, 4)).wetness(0.92),
        5 => {
            // Scripted in-frustum bolts in `drive_weather` keep every flash and bolt in 1:1 sync.
            Weather::thunderstorm()
                .lightning(0)
                .wind(vec3(16, 0, 5))
                .wetness(0.95)
        }
        6 => {
            if place.phase == 2 || (place.view == 2 && place.phase == 0) {
                Weather::fair()
                    .cover(0.15)
                    .temperature(-5)
                    .wind(vec3(5, 0, 1))
                    .snow_cover(0.92)
                    .ice(0.55)
            } else if place.phase == 1 {
                Weather::blizzard()
                    .snow(36)
                    .wind(vec3(18, 0, 5))
                    .snow_cover(0.92)
                    .ice(0.60)
            } else {
                Weather::snowy()
                    .snow(18)
                    .wind(vec3(9, 0, 3))
                    .snow_cover(0.60)
                    .ice(0.25)
            }
        }
        7 => match place.phase {
            0 => Weather::clear()
                .temperature(-6)
                .wind(vec3(5, 0, 1))
                .ice(0.52)
                .snow_cover(0.28)
                .wetness(0.55),
            1 => Weather::freezing()
                .temperature(-12)
                .wind(vec3(6, 0, 2))
                .ice(0.92)
                .snow_cover(0.52)
                .wetness(0.75),
            _ => Weather::fair()
                .temperature(14)
                .wind(vec3(3, 0, -2))
                .ice(0.54)
                .snow_cover(0.32)
                .wetness(0.92),
        },
        // Mode 9: Sun through fast-moving broken cumulus clouds (cloud-shadow transit over valley & wet/dry materials).
        9 => Weather::cloudy()
            .cover(0.46)
            .wind(vec3(11, 0, 5))
            .wetness(if place.phase >= 1 { 0.78 } else { 0.35 }),
        // Mode 10: Indoors inside windowed cabin under moving clouds (`phase 0`) vs steady overcast (`phase 1`).
        10 => match place.phase {
            0 => Weather::cloudy().cover(0.42).wind(vec3(10, 0, 5)),
            _ => Weather::overcast().cover(0.94).wind(vec3(5, 0, 2)),
        },
        // Mode 11: Nocturnal thunderstorm & lightning illuminating pitch-dark night (outdoors & through cabin windows).
        11 => Weather::thunderstorm()
            .lightning(0)
            .rain(36)
            .fog(0.16)
            .wind(vec3(15, 0, 5))
            .wetness(0.96),
        // Mode 12: Golden-hour low-sun sunbreak cutting under dark storm clouds onto rain-soaked materials.
        12 => {
            let mut w = Weather::fair()
                .cover(0.46)
                .rain(6)
                .fog(0.0)
                .wind(vec3(7, 0, 2))
                .wetness(0.94);
            // Place a departing cumulonimbus storm cell off to the northwest behind the shed and
            // western valley hills so brooding dark slate storm clouds tower across the backdrop
            // while broken fair-sky gaps let the low 17.5 deg golden-hour sunbreak at 165 deg (SSE)
            // shine unobstructed across the wet stone terrace, puddles, shed front, river, and cabin.
            w.call_thunderhead(vec3(-2200, 0, -1800), Seconds::ZERO);
            w
        }
        // Mode 13: Snow albedo bounce & winter light (`phase 0` low-sun blue shadows + snow ceiling bounce;
        // `phase 1` overcast snow flat-light whiteout).
        13 => match place.phase {
            0 => Weather::fair()
                .cover(0.14)
                .temperature(-8)
                .wind(vec3(4, 0, 1))
                .snow_cover(0.94)
                .ice(0.65),
            _ => Weather::overcast()
                .cover(0.96)
                .snow(6)
                .temperature(-6)
                .wind(vec3(5, 0, 2))
                .snow_cover(0.96)
                .ice(0.70),
        },
        _ => Weather::clear(),
    };
}

/// Drive dynamic weather behaviour: scripted in-frustum thunderstorm bolts and Mode 8's smooth
/// 20-second transition cycle.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drive_weather(place: Res<'_, Battery>, mut weather: ResMut<'_, Weather>, tick: Tick) {
    let gone = tick.in_scene();
    if place.mode == 5 {
        // Trigger crisp deterministic cloud-to-ground lightning bolts prominently over the lake
        // and far shore inside both (5, 0) and (5, 1) camera frustums, with bolt and flash in sync.
        if gone == seconds(0.25) {
            weather.strike_lightning(vec3(5, 0, 36));
        } else if gone == seconds(0.70) {
            weather.strike_lightning(vec3(3, 0, 38));
        } else if gone == seconds(1.65) {
            weather.strike_lightning(vec3(-6, 0, 32));
        } else if gone == seconds(2.60) {
            weather.strike_lightning(vec3(9, 0, 34));
        }
        return;
    }
    if place.mode == 11 {
        // Nocturnal thunderstorm: start in deep night darkness so pre-strike night baseline reads
        // clearly, then fire deterministic in-frustum bolts visible both outdoors and straight
        // through the windowed cabin's south picture window.
        if place.view == 2 {
            if gone == seconds(0.85) {
                weather.strike_lightning(vec3(-6, 0, 18));
            } else if gone == seconds(2.05) {
                weather.strike_lightning(vec3(-8, 0, 24));
            }
        } else if gone == seconds(0.75) {
            weather.strike_lightning(vec3(3, 0, 34));
        } else if gone == seconds(1.90) {
            weather.strike_lightning(vec3(-5, 0, 30));
        } else if gone == seconds(2.85) {
            weather.strike_lightning(vec3(8, 0, 32));
        }
        return;
    }
    if (place.mode == 9 || (place.mode == 10 && place.phase == 0)) && place.animate {
        // Drive a realistic passing cumulus bank across the Sun over 6.5 seconds:
        //   0.0-1.3 s : open sunlit break (direct window/valley sunbeams & warm bounce)
        //   1.3-2.3 s : cloud deck rolls over the Sun (`overcast 0.95` in 1.0 s)
        //   2.3-4.4 s : full 2.1 s overcast shadow hold (indoor bounce cools completely to overcast)
        //   4.4-6.5 s : sunbreak recovery back into warm broken-cumulus light
        let t = gone.num();
        if t < num(1.3) {
            // Hold open sunlit break at start so direct beam & warm shadows establish cleanly.
        } else if t < num(4.4) {
            weather.turn_to(
                Weather::overcast()
                    .cover(0.95)
                    .wind(vec3(11, 0, 5))
                    .wetness(if place.mode == 9 && place.phase >= 1 {
                        0.78
                    } else if place.mode == 9 {
                        0.35
                    } else {
                        0.0
                    }),
                seconds(1.0),
            );
        } else {
            weather.turn_to(
                Weather::fair().cover(0.32).wind(vec3(11, 0, 5)).wetness(
                    if place.mode == 9 && place.phase >= 1 {
                        0.78
                    } else if place.mode == 9 {
                        0.35
                    } else {
                        0.0
                    },
                ),
                seconds(1.2),
            );
        }
        return;
    }
    if place.mode == 7 && place.animate && place.phase == 0 {
        // Gently progress freezing from shore inward during partial-freeze animation.
        let ice = (num(0.38) + gone.num() * num(0.08)).min(num(0.76));
        weather.set_ice(ice);
        return;
    }
    if place.mode != 8 {
        return;
    }
    // Mode 8: smooth 20-second weather showcase cycle with monotonic continuous `turn_to` ramps:
    //   0.0-1.8 s : Crisp sunny Clear baseline (0% cloud/fog/rain/snow/wet)
    //   1.8-4.8 s : Gradual Overcast build (softens sun shadows smoothly & monotonically)
    //   4.8-7.6 s : Rain + Thunderstorm (bolts at 6.10 s & 6.95 s, smooth wetness build)
    //   7.6-11.8 s: Snow + Freeze (sub-zero blizzard, smooth snowpack & shoreline ice)
    //  11.8-16.0 s: Warm Thaw + Mist clearing (clouds thin, shafts peek through mist, active melt)
    //  16.0-20.0 s: Full dry Clear recovery (all wetness, snowpack & ice drained cleanly by 18.6 s)
    let t = gone.num();
    if t < num(1.8) {
        return;
    }
    if t < num(3.3) {
        weather.turn_to(
            Weather::cloudy()
                .cover(0.55)
                .wind(vec3(6, 0, 1))
                .temperature(15),
            seconds(1.6),
        );
    } else if t < num(4.8) {
        weather.turn_to(
            Weather::overcast()
                .cover(0.78)
                .wind(vec3(7, 0, 2))
                .temperature(13),
            seconds(1.8),
        );
    } else if t < num(7.2) {
        weather.turn_to(
            Weather::thunderstorm()
                .lightning(0)
                .rain(32)
                .fog(0.18)
                .wind(vec3(11, 0, 3))
                .temperature(3),
            seconds(2.2),
        );
        let rain_share = (weather.rain_now() / 32).clamp(Num::ZERO, Num::ONE);
        let wet = (weather.wetness_now() + rain_share * tick.dt() * num(0.95)).min(num(0.92));
        weather.set_wetness(wet);
        if gone == seconds(6.10) {
            weather.strike_lightning(vec3(4, 0, 32));
        } else if gone == seconds(6.95) {
            weather.strike_lightning(vec3(-5, 0, 28));
        }
    } else if t < num(11.8) {
        if t < num(8.0) {
            // Sleet / freezing-rain bridge: keep rain falling under the closed storm deck while
            // snow ramps in and valley mist deepens so there is zero clear-air pocket at the handoff.
            weather.turn_to(
                Weather::blizzard()
                    .rain(28)
                    .snow(22)
                    .fog(0.28)
                    .wind(vec3(9, 0, 2))
                    .temperature(-2),
                seconds(0.8),
            );
        } else if t < num(8.8) {
            // Taper rain out cleanly once snowfall is established, holding moderated wind (< 10 m/s)
            // across 8.5 s before the full blizzard gale builds.
            weather.turn_to(
                Weather::blizzard()
                    .snow(24)
                    .fog(0.30)
                    .wind(vec3(9, 0, 2))
                    .temperature(-5),
                seconds(0.9),
            );
        } else {
            weather.turn_to(
                Weather::blizzard()
                    .snow(30)
                    .fog(0.34)
                    .wind(vec3(15, 0, 4))
                    .temperature(-10),
                seconds(2.0),
            );
        }
        if weather.snow_now() > Num::ZERO || weather.temperature_now() < Num::ZERO {
            let snow_rate = (weather.snow_now() / 28).clamp(num(0.25), Num::ONE);
            let snow =
                (weather.snow_cover_now() + snow_rate * tick.dt() * num(0.36)).min(num(0.90));
            weather.set_snow_cover(snow);
        }
        if weather.temperature_now() < Num::ZERO {
            let ice = (weather.ice_now() + tick.dt() * num(0.32)).min(num(0.84));
            weather.set_ice(ice);
        }
    } else if t < num(16.0) {
        weather.turn_to(
            Weather::cloudy()
                .cover(0.48)
                .fog(0.14)
                .wind(vec3(5, 0, 1))
                .temperature(12),
            seconds(3.5),
        );
        if weather.temperature_now() > Num::ZERO {
            let snow = (weather.snow_cover_now() - tick.dt() * num(0.22)).max(Num::ZERO);
            let ice = (weather.ice_now() - tick.dt() * num(0.20)).max(Num::ZERO);
            let wet = (weather.wetness_now() + tick.dt() * num(0.14)).min(num(0.92));
            weather.set_snow_cover(snow);
            weather.set_ice(ice);
            weather.set_wetness(wet);
        }
    } else {
        weather.turn_to(Weather::clear(), seconds(2.8));
        let snow = (weather.snow_cover_now() - tick.dt() * num(0.55)).max(Num::ZERO);
        let ice = (weather.ice_now() - tick.dt() * num(0.55)).max(Num::ZERO);
        let wet = (weather.wetness_now() - tick.dt() * num(0.45)).max(Num::ZERO);
        weather.set_snow_cover(snow);
        weather.set_ice(ice);
        weather.set_wetness(wet);
    }
}

/// Pour the lake and swift river, build the shelter shed, material yard, stone ramp, wooden pier,
/// and plant flanking forest woods (plus the windowed weather observatory cabin for Modes 9-13).
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn build(place: Res<'_, Battery>, mut level: LevelMut3d<'_>) {
    fn put(level: &mut LevelMut3d<'_>, size: [f32; 3], at: [f32; 3], material: Material) {
        let [x, y, z] = size.map(num);
        level.add(
            Model::cuboid(x, y, z).material(material),
            vec3(num(at[0]), num(at[1]), num(at[2])),
            GROUND,
        );
    }

    level.pour(Water::lake((6, 36)).height(-0.34));
    let course = [(14, -84), (9, -48), (15, -18), (11, 2), (8, 22), (6, 32)];
    level.pour(Water::river(course).width(5).depth(0.65));

    let stone = Material::stone(Color::hex(0x7c_7971)).sized(0.7);
    let slate = Material::stone(Color::hex(0x45_484d)).sized(0.45);
    let board = Material::planks(Color::hex(0x88_6240))
        .aged(0.45)
        .sized(0.18);
    let beam = Material::wood(Color::hex(0x4a_3524)).aged(0.4);
    // Clean deep dark charcoal slate roof so dry Clear, glossy Rain sheen, frost, and white Snow read unmistakably.
    let roof_slate = Material::tiles(Color::hex(0x20_252c))
        .and(Color::hex(0x14_181e))
        .roughness(0.82)
        .sized(0.42);
    let steel = Material::metal(Color::hex(0x75_7c82)).roughness(0.35);
    let brick = Material::brick(Color::hex(0x8c_4e3e)).aged(0.3);

    // Main stone yard terrace around (-3, -4.5), top surface at y = 0.86, south edge at z = 0.0.
    put(&mut level, [12.0, 0.36, 9.0], [-3.0, 0.68, -4.5], stone);
    // Dark slate/asphalt test lane on the east half of the yard spanning the full terrace depth
    // (top y = 0.8604, 0.4 mm proud) so no mid-terrace horizontal seam splits the area between
    // the outdoor firepit and the standing figure during freeze/thaw.
    put(&mut level, [3.4, 0.34, 8.6], [1.0, 0.6904, -4.5], slate);
    // Stone hearth pad under the sheltered fire inside the shed.
    put(&mut level, [1.5, 0.08, 1.5], [-7.4, 0.98, -5.0], stone);
    // Downward-sloping stone runoff ramp (19 deg) joining flush with the stone terrace edge
    // (z = 0.0, y_top = 0.86) and seated firmly into the meadow slope toward the lake/pier.
    let ramp = Transform3d::at(num(-2.6), num(0.18), num(1.43)).turned_x(Angle::degrees(19));
    level.add(Model::cuboid(4.6, 0.34, 3.2).material(stone), ramp, GROUND);

    // Open-front shelter shed at (-7.4, 0.86, -5.0): plank floor, three walls, timber posts, pitched roof.
    put(&mut level, [4.8, 0.14, 4.8], [-7.4, 0.90, -5.0], board);
    put(&mut level, [0.16, 2.7, 4.8], [-9.8, 2.30, -5.0], board);
    put(&mut level, [4.8, 2.7, 0.16], [-7.4, 2.30, -7.4], brick);
    put(&mut level, [4.8, 2.7, 0.16], [-7.4, 2.30, -2.6], board);
    for z in [-7.2, -5.0, -2.8] {
        put(&mut level, [0.16, 2.7, 0.16], [-5.1, 2.30, z], beam);
    }
    put(&mut level, [0.18, 0.20, 5.4], [-5.1, 3.70, -5.0], beam);
    let roof = Transform3d::at(num(-7.0), num(3.96), num(-5.0)).turned_z(Angle::degrees(-7));
    level.add(
        Model::cuboid(6.4, 0.10, 6.0).material(roof_slate),
        roof,
        GROUND,
    );

    // Wooden pier jutting out over the lake shallows well clear of storm waves (deck at +0.37 m).
    put(&mut level, [2.2, 0.14, 9.6], [2.4, 0.30, 16.8], board);
    for z in [13.0, 16.8, 20.6] {
        for x in [1.45, 3.35] {
            put(&mut level, [0.16, 2.4, 0.16], [x, -0.70, z], beam);
        }
    }

    // Material showcase props: wooden barrels, steel anvil, outdoor table, indoor table, streetlamp posts.
    for [x, z] in [[-1.6, -7.2], [-0.9, -6.7], [-1.4, -6.3]] {
        level.add(
            Model::cylinder(0.30, 0.90).standing().material(board),
            vec3(num(x), num(0.86), num(z)),
            GROUND,
        );
        level.add(
            Model::cylinder(0.31, 0.06).standing().material(steel),
            vec3(num(x), num(1.15), num(z)),
            GROUND,
        );
    }
    put(&mut level, [0.95, 0.62, 0.48], [-3.2, 1.17, -2.8], steel); // Brushed steel test block
    // Streetlamp posts (one at yard edge, one near pier head) for volumetric fog/rain/snow cones.
    for ([x, y, z], [arm_x, arm_y]) in [
        ([2.8, 0.84, -6.8], [2.45, 4.99]),
        ([0.4, 0.25, 11.4], [0.05, 4.40]),
    ] {
        level.add(
            Model::cylinder(0.08, 4.2).standing().material(steel),
            vec3(num(x), num(y), num(z)),
            GROUND,
        );
        put(&mut level, [0.75, 0.08, 0.08], [arm_x, arm_y, z], steel);
    }
    // Windsock mast beside the shed with swivel mount cap.
    level.add(
        Model::cylinder(0.05, 3.2).standing().material(steel),
        vec3(num(-3.8), num(0.86), num(-7.8)),
        GROUND,
    );
    level.add(
        Model::sphere(0.07).material(steel),
        vec3(num(-3.8), num(4.06), num(-7.8)),
        GROUND,
    );

    place_boulders(&mut level);
    let has_cabin = place.mode >= 9;
    if has_cabin {
        build_windowed_cabin(&mut level, stone, beam, roof_slate, steel);
    }

    // Planted woods framing the valley while leaving clear sightlines over yard, river, and lake
    // (preserving full background forest behind the yard streetlamp for Modes 0-8, and clearing
    // the windowed observatory cabin footprint only for Modes 9-13).
    let mut woods = oak()
        .apart(11)
        .keep_clear((-2, 4), 16)
        .keep_clear((6, 34), 24)
        .keep_clear((12, -20), 10);
    if has_cabin {
        woods = woods.keep_clear((0, -21), 12);
    }
    level.plant(woods.solid(0.35, TREES));
    // Strategic foreground trees along the western hill for dramatic fog sun-shaft silhouettes.
    let pine_trunk = Material::wood(Color::hex(0x47_3323));
    let pine_needles = Material::matte(Color::hex(0x28_4424));
    for (x, z) in [
        (-13.5, 4.0),
        (-12.5, 11.5),
        (-15.5, -2.5),
        (-11.0, 18.0),
        (16.0, 8.0),
    ] {
        let foot = height(num(x), num(z));
        level.add(
            Model::cylinder(0.26, 4.6).standing().material(pine_trunk),
            vec3(num(x), foot, num(z)),
            TREES,
        );
        for (lift, rad, h) in [(2.6, 2.2, 3.2), (4.6, 1.7, 2.8), (6.4, 1.1, 2.2)] {
            level.place(
                Model::cone(rad, h).standing().material(pine_needles),
                vec3(num(x), foot + num(lift), num(z)),
            );
        }
    }
}

/// Build an enclosed windowed weather observatory cabin at `(0.2, y, -20.75)` behind the
/// holistic valley camera (`z = -14`) so existing outdoor views `0..=8` stay untouched while
/// Modes `10..=13` inspect true indoor window daylight, moving cloud shadows, ceiling snow-albedo
/// bounce, golden-hour sunbeams, and nocturnal lightning shafts streaming through mullioned windows.
fn build_windowed_cabin(
    level: &mut LevelMut3d<'_>,
    stone: Material,
    beam: Material,
    roof_slate: Material,
    steel: Material,
) {
    fn put(level: &mut LevelMut3d<'_>, size: [f32; 3], at: [f32; 3], material: Material) {
        let [x, y, z] = size.map(num);
        level.add(
            Model::cuboid(x, y, z).material(material),
            vec3(num(at[0]), num(at[1]), num(at[2])),
            GROUND,
        );
    }

    let plaster = Material::matte(Color::hex(0xea_e9e6)).roughness(0.90);
    let board = Material::planks(Color::hex(0x80_6c56))
        .aged(0.42)
        .sized(0.18);
    let clay = Material::matte(Color::hex(0xec_e8e0)).roughness(0.92);
    let brass = Material::metal(Color::hex(0xd6_b474)).roughness(0.18);
    let glaze = Material::matte(Color::hex(0x20_2832)).roughness(0.14);
    let canvas = Material::matte(Color::hex(0xd8_d4cb)).roughness(0.94);

    // Solid stone foundation plinth seated deep into the terrain (zero under-floor light leaks)
    // and warm oak plank floor (top surface y = 1.50).
    put(level, [6.8, 0.88, 5.9], [0.2, 0.94, -20.75], stone);
    put(level, [6.4, 0.12, 5.5], [0.2, 1.44, -20.75], board);

    // Thick light-plaster ceiling slab (underside y = 4.20) + pitched dark slate overhanging roof.
    put(level, [6.68, 0.24, 5.78], [0.2, 4.32, -20.75], plaster);
    let cabin_roof = Transform3d::at(num(0.2), num(4.62), num(-20.75)).turned_x(Angle::degrees(-5));
    level.add(
        Model::cuboid(7.8, 0.14, 6.8).material(roof_slate),
        cabin_roof,
        GROUND,
    );

    // Solid north (z = -23.5) and east (x = +3.4) plaster walls (`0.28 m` thick, zero light leaks).
    put(level, [6.68, 2.74, 0.28], [0.2, 2.86, -23.5], plaster);
    put(level, [0.28, 2.74, 5.78], [3.4, 2.86, -20.75], plaster);

    // South picture-window wall (z = -18.0): opening x in [-1.6, +2.0], y in [2.15, 3.75].
    put(level, [6.68, 0.66, 0.28], [0.2, 1.83, -18.0], plaster);
    put(level, [6.68, 0.48, 0.28], [0.2, 3.99, -18.0], plaster);
    put(level, [1.54, 1.62, 0.28], [-2.37, 2.95, -18.0], plaster);
    put(level, [1.54, 1.62, 0.28], [2.77, 2.95, -18.0], plaster);
    // South window timber sill, head, jambs, two vertical mullions, and horizontal transom.
    put(level, [3.76, 0.08, 0.38], [0.2, 2.15, -18.0], beam);
    put(level, [3.76, 0.08, 0.34], [0.2, 3.75, -18.0], beam);
    put(level, [0.09, 1.64, 0.34], [-1.60, 2.95, -18.0], beam);
    put(level, [0.09, 1.64, 0.34], [2.00, 2.95, -18.0], beam);
    for mx in [-0.40_f32, 0.80] {
        put(level, [0.07, 1.60, 0.14], [mx, 2.95, -18.0], beam);
    }
    put(level, [3.62, 0.07, 0.14], [0.2, 3.22, -18.0], beam);

    // West tall-window wall (x = -3.0): opening z in [-22.0, -19.2], y in [2.15, 3.75].
    put(level, [0.28, 0.66, 5.78], [-3.0, 1.83, -20.75], plaster);
    put(level, [0.28, 0.48, 5.78], [-3.0, 3.99, -20.75], plaster);
    put(level, [0.28, 1.62, 1.64], [-3.0, 2.95, -22.82], plaster);
    put(level, [0.28, 1.62, 1.34], [-3.0, 2.95, -18.53], plaster);
    // West window timber sill, head, jambs, vertical center mullion, and horizontal transom.
    put(level, [0.38, 0.08, 2.96], [-3.0, 2.15, -20.6], beam);
    put(level, [0.34, 0.08, 2.96], [-3.0, 3.75, -20.6], beam);
    put(level, [0.34, 1.64, 0.09], [-3.0, 2.95, -22.0], beam);
    put(level, [0.34, 1.64, 0.09], [-3.0, 2.95, -19.2], beam);
    put(level, [0.14, 1.60, 0.07], [-3.0, 2.95, -20.6], beam);
    put(level, [0.14, 0.07, 2.82], [-3.0, 3.22, -20.6], beam);

    // Oak worktable near the south/west windows (top y = 2.28) with calibrated material probes.
    put(level, [1.85, 0.08, 0.92], [0.15, 2.24, -19.65], board);
    for (lx, lz) in [
        (-0.68, -20.02),
        (0.98, -20.02),
        (-0.68, -19.28),
        (0.98, -19.28),
    ] {
        put(level, [0.08, 0.72, 0.08], [lx, 1.86, lz], beam);
    }
    // Matte plaster diffuse probe, brushed brass specular probe, and dark glazed ceramic vase.
    level.add(
        Model::sphere(0.16).material(clay),
        vec3(num(-0.32), num(2.44), num(-19.62)),
        GROUND,
    );
    level.add(
        Model::sphere(0.15).material(brass),
        vec3(num(0.24), num(2.43), num(-19.58)),
        GROUND,
    );
    level.add(
        Model::cylinder(0.10, 0.34).standing().material(glaze),
        vec3(num(0.72), num(2.28), num(-19.72)),
        GROUND,
    );

    // Timber sideboard & framed neutral-tone canvas on the east plaster wall (catches direct
    // low-sun window streaks, indirect sky bounce, and snow-albedo bounce).
    put(level, [0.56, 0.72, 1.95], [2.92, 1.86, -20.9], beam);
    put(level, [0.05, 0.95, 1.35], [3.23, 2.95, -20.65], beam);
    put(level, [0.04, 0.84, 1.24], [3.21, 2.95, -20.65], canvas);

    // Table lamp stand on the sideboard for nocturnal storm indoor lighting (`CabinLamp` light).
    level.add(
        Model::cylinder(0.09, 0.24).standing().material(steel),
        vec3(num(2.86), num(2.22), num(-21.55)),
        GROUND,
    );
}

/// Place three craggy multi-faceted alpine granite outcrops along the western meadow and slope
/// with composed 3D `Rot3` orientations across summit ridges, angled shoulders, and flared skirts.
fn place_boulders(level: &mut LevelMut3d<'_>) {
    // Rich dark alpine basalt/granite so shadowed meadow boulders stay grounded across both
    // `Standard High` (ray-traced sky occlusion + SSAO) and `Performance` (`Look::plain`).
    let granite = Material::matte(Color::hex(0x4e_4c48)).roughness(0.96);
    let granite_dark = Material::matte(Color::hex(0x40_3e3a)).roughness(0.97);
    let granite_pale = Material::matte(Color::hex(0x5a_5853)).roughness(0.95);
    let granite_mid = Material::matte(Color::hex(0x47_4541)).roughness(0.96);
    let orient = |yaw: i32, pitch: i32, roll: i32| {
        Rot3::about_y(Angle::degrees(yaw))
            * Rot3::about(Vec3::X, Angle::degrees(pitch))
            * Rot3::about(Vec3::Z, Angle::degrees(roll))
    };
    let slabs = [
        (0.00, 0.00, 0.24, [0.84, 0.92, 0.78], 0, 26, -21, granite),
        (
            0.24,
            0.14,
            0.20,
            [0.76, 0.78, 0.72],
            42,
            -24,
            28,
            granite_dark,
        ),
        (
            -0.26,
            -0.14,
            0.22,
            [0.72, 0.76, 0.68],
            -38,
            31,
            18,
            granite_pale,
        ),
        (
            0.10,
            -0.26,
            0.16,
            [0.70, 0.60, 0.66],
            68,
            -32,
            -16,
            granite_mid,
        ),
        (
            -0.18,
            0.28,
            0.15,
            [0.68, 0.56, 0.62],
            -64,
            22,
            -31,
            granite_dark,
        ),
        (
            0.52,
            -0.18,
            0.10,
            [0.58, 0.44, 0.50],
            29,
            -36,
            24,
            granite_mid,
        ),
        (-0.50, 0.22, 0.10, [0.54, 0.42, 0.48], -52, 34, -22, granite),
        (
            0.36,
            0.46,
            0.08,
            [0.46, 0.34, 0.40],
            77,
            -28,
            -26,
            granite_pale,
        ),
        (
            -0.74,
            -0.34,
            0.06,
            [0.34, 0.24, 0.28],
            51,
            24,
            -19,
            granite_pale,
        ),
        (
            0.72,
            0.36,
            0.06,
            [0.30, 0.22, 0.26],
            -33,
            -22,
            17,
            granite_dark,
        ),
    ];
    for ([x, z], size, yaw) in [
        ([-7.6, 7.2], [1.45, 0.92, 1.18], 24),
        ([-11.0, 13.4], [1.75, 1.10, 1.38], 68),
        ([-8.4, 16.0], [1.25, 0.82, 1.05], 112),
    ] {
        let [x, z] = [num(x), num(z)];
        let [sx, sy, sz] = size.map(num);
        for (ox, oz, lift, scale, dyaw, pitch, roll, mat) in slabs {
            let rx = x + sx * num(ox);
            let rz = z + sz * num(oz);
            let rfoot = height(rx, rz);
            let piece = Transform3d::at(rx, rfoot + sy * num(lift), rz).rotated(orient(
                yaw + dyaw,
                pitch,
                roll,
            ));
            level.add(
                Model::cuboid(sx * num(scale[0]), sy * num(scale[1]), sz * num(scale[2]))
                    .material(mat),
                piece,
                GROUND,
            );
        }
    }
}

fn oak() -> Plants {
    let bark = Material::matte(Color::hex(0x4e_3d2e));
    let rounds = [
        ([0.0, 4.6, 0.0], 2.1, 0x35_5224),
        ([1.6, 5.4, 0.5], 1.6, 0x40_602a),
        ([-1.5, 5.1, 0.9], 1.7, 0x3a_5927),
        ([0.3, 5.3, -1.6], 1.6, 0x31_4d22),
        ([-0.5, 6.7, -0.2], 1.7, 0x46_672e),
        ([0.7, 6.2, 1.5], 1.2, 0x42_622b),
    ];
    let trunk = Model::cylinder(0.3, 4.4).standing().material(bark);
    rounds
        .into_iter()
        .fold(Plants::of(trunk), |tree, (at, radius, green)| {
            let leaves = Model::sphere(radius).material(Material::matte(Color::hex(green)));
            tree.with(leaves, vec3(num(at[0]), num(at[1]), num(at[2])))
        })
}

/// Spawn grounded stone-ring campfires, rising steam wisps, warm porch lantern, and streetlamps.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn light(place: Res<'_, Battery>, mut entities: Entities<'_>) {
    let light_ember = Color::hex(0xff_8a30);
    let ember_bed_mat = Material::glowing(Color::hex(0xe8_4a10)).glow(0.85);
    let flame_core_mat = Material::glowing(Color::hex(0xff_6e18)).glow(0.95);
    let basalt = Material::matte(Color::hex(0x3e_3c38)).roughness(0.94);
    let basalt_dark = Material::matte(Color::hex(0x34_322f)).roughness(0.95);
    let ash_bed = Material::matte(Color::hex(0x22_201e)).roughness(0.98);
    let charred_log = Material::wood(Color::hex(0x2d_2118)).aged(0.65);

    for (index, at) in (0_u32..).zip(FIRES) {
        // Dark ash & charcoal pit base seated flush on the hearth stone pad.
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.014, 0)),
            Model::ellipsoid(0.54, 0.032, 0.54).material(ash_bed),
        ));
        // Low hand-laid ring of 8 dark matte basalt hearth stones around the fire base.
        for ring in 0..8_i32 {
            let angle = Angle::degrees(ring * 45 + if index == 0 { 12 } else { 27 });
            let reach = num(0.39)
                + if ring % 2 == 0 {
                    num(0.015)
                } else {
                    num(-0.01)
                };
            let offset = vec3(angle.cos() * reach, num(0.044), angle.sin() * reach);
            let width = if ring % 3 == 0 { num(0.19) } else { num(0.16) };
            let tall = if ring % 2 == 0 {
                num(0.115)
            } else {
                num(0.098)
            };
            let depth = if ring % 3 == 1 { num(0.15) } else { num(0.13) };
            let stone_mat = if ring % 2 == 0 { basalt } else { basalt_dark };
            let tilt = if ring % 2 == 0 { 8 } else { -7 };
            let stone = Transform3d::from(at + offset).rotated(
                Rot3::about_y(angle + Angle::degrees(14))
                    * Rot3::about(Vec3::X, Angle::degrees(tilt)),
            );
            entities.spawn((
                stone,
                Model::ellipsoid(width, tall, depth).material(stone_mat),
            ));
        }
        // Crossed charred logs nestled low inside the basalt stone ring (compose Rot3 so the
        // 82 deg horizontal lay is preserved across every yaw turn).
        for turn in 0..3 {
            let log = Model::cylinder(0.055, 0.64).material(charred_log);
            let lies = Transform3d::from(at + vec3(0, 0.06, 0)).rotated(
                Rot3::about_y(Angle::degrees(turn * 60 + 18))
                    * Rot3::about(Vec3::Z, Angle::degrees(82)),
            );
            entities.spawn((lies, log));
        }
        // Low glowing ember bed + compact warm amber flame core (both extinguish cleanly in rain).
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.05, 0)),
            Model::ellipsoid(0.22, 0.08, 0.22).material(ember_bed_mat),
            Fire { heat: Num::ONE },
        ));
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.13, 0)),
            Model::ellipsoid(0.14, 0.24, 0.14).material(flame_core_mat),
            Fire { heat: Num::ONE },
        ));
        // Offset the point light cleanly above the flames and logs so lamp shadow maps never
        // self-occlude the hearth or firepit illumination.
        let reach = if index == 0 { num(6.2) } else { num(12.0) };
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.72, 0)),
            Light3d::point(light_ember, reach).lumens(2200),
            FireLight {
                index,
                heat: Num::ONE,
            },
        ));
    }
    // Tiny soft wisps of steam hissing off the exposed yard firepit while active rain quenches it.
    let wisp_mat = Material::matte(Color::hex(0xb8_c0c8)).roughness(0.98);
    for slot in 0..3_u32 {
        entities.spawn((
            Transform3d::from(FIRES[1] + vec3(0, 0.20, 0)),
            Model::ellipsoid(0.032, 0.085, 0.032).material(wisp_mat),
            SteamWisp {
                slot,
                active: Num::ZERO,
            },
        ));
    }
    // Warm porch lantern under the shed eave: bulb housing plus shadow-free light 0.30 m below so
    // neither the ceiling eave nor the bulb cylinder blocks the shadow cubemap.
    let warm = Color::hex(0xff_c878);
    entities.spawn((
        Transform3d::at(num(-4.9), num(3.35), num(-4.2)),
        Model::cylinder(0.09, 0.24).material(Material::glowing(warm).glow(1.25)),
        LampBulb,
    ));
    entities.spawn((
        Transform3d::at(num(-4.9), num(3.05), num(-4.2)),
        Light3d::point(warm, 8).lumens(1400),
        Lamp { is_porch: true },
    ));
    // Two downward cone streetlamps for dramatic volumetric fog, rain, and snow cones, with each
    // cone light offset 0.24 m below its globe sphere so the globe never occludes its own shadow map.
    for [x, y, z] in [[2.1, 4.85, -6.8], [-0.3, 4.25, 11.4]] {
        entities.spawn((
            Transform3d::at(num(x), num(y), num(z)),
            Model::sphere(0.14).material(Material::glowing(warm).glow(1.25)),
            LampBulb,
        ));
        entities.spawn((
            Transform3d::at(num(x), num(y) - num(0.24), num(z)).facing(vec3(0, -1, 0)),
            Light3d::cone(warm, 20, Angle::degrees(100)).lumens(4500),
            Lamp { is_porch: false },
        ));
    }
    if place.mode >= 9 {
        // Cozy warm bedside/kerosene table lamp inside the windowed cabin (off in daytime Modes 10/13
        // so pure natural window daylight & bounce read uncontaminated; softly lit during Mode 11 night).
        let tungsten = Color::hex(0xff_c276);
        entities.spawn((
            Transform3d::at(num(2.86), num(2.58), num(-21.55)),
            Model::cylinder(0.14, 0.22)
                .material(Material::matte(Color::hex(0xdf_d6c4)).roughness(0.7)),
            CabinLampBulb,
        ));
        entities.spawn((
            Transform3d::at(num(2.42), num(2.68), num(-21.55)),
            Light3d::point(tungsten, num(5.5)).lumens(400),
            CabinLamp,
        ));
    }
}

/// Populate standing figures (sheltered vs exposed), articulated windsock, and river leaves.
pub fn populate(mut entities: Entities<'_>) {
    const LEAF_COLOURS: [u32; 4] = [0xc8_612c, 0xd9_a03a, 0x9c_3f22, 0xb8_862f];
    // Two figures: one sheltered inside shed, one clearly exposed east of the shed roof beside the yard firepit.
    let skin = Material::matte(Color::hex(0xb9_8a6c)).roughness(0.55);
    for (at, coat) in [
        (vec3(num(-6.8), num(0.97), num(-6.2)), 0x8a_4a34),
        (vec3(num(1.6), num(0.86), num(-6.2)), 0x3b_556e),
    ] {
        let coat = Material::cloth(Color::hex(coat)).and(Color::hex(0x2c_3036));
        let boots = Material::matte(Color::hex(0x28_2420)).roughness(0.7);
        for side in [-0.11, 0.11] {
            entities.spawn((
                Transform3d::from(at + vec3(num(side), num(0.45), 0)),
                Model::capsule(0.09, 0.9).material(boots),
            ));
        }
        entities.spawn((
            Transform3d::from(at + vec3(0, num(1.08), 0)),
            Model::capsule(0.23, 0.85).material(coat),
        ));
        entities.spawn((
            Transform3d::from(at + vec3(0, num(1.62), 0)),
            Model::ellipsoid(0.20, 0.26, 0.22).material(skin),
        ));
    }
    // Thin interior wall and floor lining panels hidden when ray-traced bounce is active and
    // shown in daylight when bounce is disabled so Balanced/Performance preserve Standard's
    // rich warm dark-wood and red-brick contrast rather than washing out under unoccluded sky.
    let inner_board = Material::planks(Color::hex(0x62_2e10))
        .aged(0.45)
        .sized(0.18)
        .roughness(1.0);
    let inner_brick = Material::brick(Color::hex(0x64_2013))
        .aged(0.3)
        .roughness(1.0);
    for (size, at, is_brick, mat) in [
        ([0.02, 2.66, 4.64], [-9.705, 2.31, -5.0], false, inner_board),
        ([4.68, 2.66, 0.02], [-7.38, 2.31, -7.305], true, inner_brick),
        (
            [4.68, 2.66, 0.02],
            [-7.38, 2.31, -2.695],
            false,
            inner_board,
        ),
        (
            [4.66, 0.008, 4.64],
            [-7.39, 0.972, -5.0],
            false,
            inner_board,
        ),
    ] {
        let [sx, sy, sz] = size.map(num);
        let [x, y, z] = at.map(num);
        entities.spawn((
            Transform3d::at(x, y, z),
            Model::cuboid(sx, sy, sz).material(mat),
            ShedInterior { is_brick },
        ));
    }
    // Articulated orange-and-white striped windsock mounted by its wide mouth to the top of the mast,
    // tapering horizontally downwind with `.standing()` so each segment pivots from its upwind mouth.
    let sock_orange = Material::cloth(Color::hex(0xf0_581c));
    let sock_white = Material::cloth(Color::hex(0xf2_f2ee));
    let segments = [
        (
            0_u32,
            Model::cylinder(0.22, 0.36).standing().material(sock_orange),
        ),
        (
            1_u32,
            Model::cylinder(0.18, 0.35).standing().material(sock_white),
        ),
        (
            2_u32,
            Model::cylinder(0.14, 0.35).standing().material(sock_orange),
        ),
        (
            3_u32,
            Model::cone(0.11, 0.44).standing().material(sock_white),
        ),
    ];
    for (segment, model) in segments {
        entities.spawn((
            Transform3d::from(WINDSOCK_PIVOT),
            model,
            WindSock {
                strain: Num::ZERO,
                segment,
            },
        ));
    }
    // Drifting leaves along the river mouth into the lake shallows (freeze when ice forms).
    for (index, colour) in (0..48_i32).zip(LEAF_COLOURS.into_iter().cycle()) {
        let across = Num::from((index * 7) % 10) * num(0.35) - num(1.6);
        let along = Num::from(index) * num(0.72);
        let z = num(-10.0) + along;
        let x = num(11.2) - (z + num(10.0)) * num(0.08) + across;
        entities.spawn((
            Transform3d::at(x, num(0.5), z).turned_y(Angle::degrees(index * 37)),
            Model::ellipsoid(0.11, 0.012, 0.055).material(Color::hex(colour)),
            RiverLeaf,
        ));
    }
}

/// Open-sky rain, wetness, and snow rapidly extinguish exposed campfires while sheltered fires
/// keep blazing warmly, raising faint steam wisps off the quenched yard logs.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drown_fires(
    level: Level3d<'_>,
    weather: Res<'_, Weather>,
    mut fires: Query<'_, (&Transform3d, &mut Fire)>,
    mut fire_lights: Query<'_, &mut FireLight>,
    mut wisps: Query<'_, (&mut Transform3d, &mut SteamWisp)>,
    tick: Tick,
) {
    let mut sheltered_heat = Num::ONE;
    let mut outdoor_heat = Num::ONE;
    for (at, fire) in &mut fires {
        if level.open_sky(at.position) {
            if fire.heat > 0 {
                let falls = weather.rain_at(at.position) + weather.snow_now() * num(0.6);
                let wet_quench = (weather.wetness_now() - num(0.25)).max(Num::ZERO) * num(0.9);
                let rate = falls / 24 + wet_quench;
                if rate > Num::ZERO {
                    fire.heat = (fire.heat - rate * tick.dt()).max(Num::ZERO);
                }
            }
            outdoor_heat = fire.heat;
        } else {
            sheltered_heat = fire.heat;
        }
    }
    for light in &mut fire_lights {
        light.heat = if light.index == 0 {
            sheltered_heat
        } else {
            outdoor_heat
        };
    }

    // Emit tiny steam wisps ONLY while active rain is quenching the exposed outdoor firepit.
    let steaming = weather.rain_at(FIRES[1]) > num(2.0)
        && outdoor_heat > num(0.05)
        && outdoor_heat < num(0.98);
    let wind = weather.wind_at(FIRES[1]);
    let t = tick.in_scene().num();
    for (at, wisp) in &mut wisps {
        if !steaming {
            wisp.active = Num::ZERO;
            continue;
        }
        let raw = t * num(0.65) + Num::from(wisp.slot) / 3;
        let phase = raw - raw.floor();
        let drift_x = (wind.x * num(0.04)).clamp(num(-0.45), num(0.45));
        let drift_z = (wind.z * num(0.04)).clamp(num(-0.45), num(0.45));
        let sway = Angle::turns(phase + Num::from(wisp.slot) / 3).sin() * num(0.06);
        at.position = FIRES[1]
            + vec3(
                drift_x * phase + sway,
                num(0.14) + phase * num(0.75),
                drift_z * phase,
            );
        let fade_in = (phase * 4).min(Num::ONE);
        let fade_out = ((Num::ONE - phase) * num(1.6)).min(Num::ONE);
        wisp.active = (fade_in * fade_out).clamp(Num::ZERO, Num::ONE);
    }
}

/// Carry leaves along the river current, locking them in place where water has frozen over.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drift_river_leaves(
    level: Level3d<'_>,
    weather: Res<'_, Weather>,
    mut leaves: Query<'_, &mut Transform3d, With<RiverLeaf>>,
    tick: Tick,
) {
    for at in &mut leaves {
        let Some(water) = level.water(at.position) else {
            continue;
        };
        at.position.y = water.height + num(0.01);
        let frozen = weather.surface_ice_at(water);
        if frozen < num(0.5) {
            let free = Num::ONE - frozen * 2;
            at.position += water.flow * free * tick.dt();
        }
    }
}

/// Orient and animate the articulated windsock horizontally downwind according to `weather.wind_at`.
///
/// The wide mouth stays pinned to `WINDSOCK_PIVOT` at the top of the mast; in calm air (`2 m/s`)
/// the tapered segments extend downwind with a natural gentle sag, and in gales (`15-18 m/s`)
/// they snap horizontal and flutter vigorously downwind.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn blow_windsock(
    weather: Res<'_, Weather>,
    mut socks: Query<'_, (&mut Transform3d, &mut WindSock)>,
    tick: Tick,
) {
    const STEP_LEN: [Num; 3] = [num(0.33), num(0.32), num(0.32)];

    let wind = weather.wind_at(WINDSOCK_PIVOT);
    let speed = wind.length();
    let strain = (speed / 15).clamp(Num::ZERO, Num::ONE);
    let base_yaw = if speed > num(0.1) {
        Angle::of(vec2(wind.z, wind.x))
    } else {
        Angle::degrees(90)
    };
    let t = tick.in_scene().num();
    let freq = num(1.1) + strain * num(2.9);

    let segment_rot = |seg: u32| {
        let phase = Angle::turns(t * freq - Num::from(seg) * num(0.18));
        let reach = (Num::from(seg) + num(0.6)) / 3;
        let droop = (Num::ONE - strain) * (num(16.0) + Num::from(seg) * num(10.0));
        let pitch_flutter = phase.sin() * (num(1.2) + strain * num(6.5)) * reach;
        let yaw_flutter =
            (phase + Angle::degrees(75)).sin() * (num(1.2) + strain * num(8.0)) * reach;
        // Local +Y of each `.standing()` segment runs from wide upwind mouth to tapered downwind tip;
        // tilting +90 deg about X lays +Y horizontally along +Z, and `base_yaw` aligns +Z with +wind.
        let tilt = Angle::degrees(num(90.0) + droop + pitch_flutter);
        let yaw = base_yaw + Angle::degrees(yaw_flutter);
        Rot3::about_y(yaw) * Rot3::about(Vec3::X, tilt)
    };

    for (at, sock) in &mut socks {
        sock.strain = strain;
        let mut pos = WINDSOCK_PIVOT;
        for prev in 0..sock.segment.min(3) {
            let rot = segment_rot(prev);
            pos += rot.rotate(Vec3::UP) * STEP_LEN[prev as usize];
        }
        at.position = pos;
        at.rotation = segment_rot(sock.segment);
    }
}
