//! The weather battery's valley, shelter shed, river, lake, material yard, and live rules.

use thrum::prelude::*;

/// Solid terrain, buildings, and props.
pub const GROUND: Layer = Layer::new("ground");
/// Solid tree trunks.
pub const TREES: Layer = Layer::new("trees");

/// Parameterized scene covering all nine weather battery modes and close-up POIs.
#[derive(Scene)]
pub struct Battery {
    /// Scenario index `0..=8`:
    /// 0=Clear, 1=Overcast, 2=WindSand, 3=FogMist, 4=Rain, 5=Thunderstorm, 6=Snow, 7=FreezeMelt, 8=Transitions.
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

/// A street or porch lamp.
#[derive(Component)]
pub struct Lamp;

/// A leaf or wooden marker drifting on the river that freezes solid in lake/river ice.
#[derive(Component)]
pub struct RiverLeaf;

/// A windsock banner reacting to `weather.wind_at`.
#[derive(Component)]
pub struct WindSock {
    /// Normalized wind deflection `0..=1`.
    pub strain: Num,
}

/// Sheltered fire inside the shed and exposed fire in the open yard.
pub const FIRES: [Vec3; 2] = [Vec3::lit(-7.4, 1.02, -5.0), Vec3::lit(0.8, 0.88, -4.6)];

/// Sculpted valley height: gentle southward slope toward a lake amphitheatre, with flanking ridges
/// and shallow micro-hollows for rain puddles and wind-drifted snow.
pub fn height(x: Num, z: Num) -> Num {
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
            0 => Weather::dust_storm().wind(vec3(19, 0, 5)),
            _ => Weather::windy().wind(vec3(17, 0, 4)).dust(0.45),
        },
        3 => match place.phase {
            0 => Weather::misty().fog(0.55).wind(vec3(3, 0, 1)),
            _ => Weather::foggy().fog(0.88).wind(vec3(2, 0, 1)),
        },
        4 => Weather::storm().rain(32).wind(vec3(11, 0, 4)).wetness(0.92),
        5 => {
            let mut storm = Weather::thunderstorm().wind(vec3(16, 0, 5)).wetness(0.95);
            storm.strike_lightning(vec3(4, 0, 32));
            storm
        }
        6 => match place.phase {
            0 => Weather::snowy()
                .snow(18)
                .wind(vec3(9, 0, 3))
                .snow_cover(0.55)
                .ice(0.25),
            1 => Weather::blizzard()
                .snow(36)
                .wind(vec3(18, 0, 5))
                .snow_cover(0.92)
                .ice(0.60),
            _ => Weather::fair()
                .temperature(-5)
                .wind(vec3(11, 0, 3))
                .snow_cover(0.88)
                .ice(0.55),
        },
        7 => match place.phase {
            0 => Weather::clear()
                .temperature(-6)
                .wind(vec3(5, 0, 1))
                .ice(0.46)
                .snow_cover(0.28)
                .wetness(0.55),
            1 => Weather::freezing()
                .temperature(-12)
                .wind(vec3(6, 0, 2))
                .ice(0.92)
                .snow_cover(0.52)
                .wetness(0.75),
            _ => Weather::fair()
                .temperature(10)
                .wind(vec3(4, 0, 1))
                .ice(0.62)
                .snow_cover(0.42)
                .wetness(0.88),
        },
        _ => Weather::clear(),
    };
}

/// Drive dynamic weather behaviour: scripted thunderstorm bolts and Mode 8's full transition cycle.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drive_weather(place: Res<'_, Battery>, mut weather: ResMut<'_, Weather>, tick: Tick) {
    let gone = tick.in_scene();
    if place.mode == 5 {
        // Trigger crisp deterministic cloud-to-ground lightning bolts across the valley & lake.
        if gone == seconds(0.4) {
            weather.strike_lightning(vec3(6, 0, 34));
        } else if gone == seconds(1.8) {
            weather.strike_lightning(vec3(-8, 0, 26));
        } else if gone == seconds(3.2) {
            weather.strike_lightning(vec3(14, 0, 28));
        }
        return;
    }
    if place.mode == 7 && place.animate && place.phase == 0 {
        // Gently progress freezing from shore inward during partial-freeze animation.
        let ice = (num(0.32) + gone.num() * num(0.08)).min(num(0.72));
        weather.set_ice(ice);
        return;
    }
    if place.mode != 8 {
        return;
    }
    // Mode 8: 18-second continuous weather showcase cycle with accelerated surface responses.
    let t = gone.num();
    if t < num(2.5) {
        weather.turn_to(Weather::overcast(), seconds(2.5));
    } else if t < num(5.5) {
        weather.turn_to(Weather::storm().rain(30).wind(vec3(12, 0, 4)), seconds(2.5));
        let wet = (weather.wetness_now() + tick.dt() / 3).min(Num::ONE);
        weather.set_wetness(wet);
    } else if t < num(8.5) {
        weather.turn_to(Weather::thunderstorm(), seconds(2.0));
        if (t - num(6.2)).abs() < num(0.012) {
            weather.strike_lightning(vec3(5, 0, 30));
        }
        if (t - num(7.6)).abs() < num(0.012) {
            weather.strike_lightning(vec3(-6, 0, 24));
        }
    } else if t < num(12.5) {
        weather.turn_to(Weather::blizzard(), seconds(2.5));
        let snow = (weather.snow_cover_now() + tick.dt() / 4).min(num(0.9));
        let ice = (weather.ice_now() + tick.dt() / 5).min(num(0.85));
        weather.set_snow_cover(snow);
        weather.set_ice(ice);
    } else if t < num(15.5) {
        weather.turn_to(Weather::misty().temperature(9), seconds(2.5));
        let snow = (weather.snow_cover_now() - tick.dt() / 4).max(Num::ZERO);
        let ice = (weather.ice_now() - tick.dt() / 4).max(Num::ZERO);
        let wet = (weather.wetness_now() + tick.dt() / 4).min(num(0.80));
        weather.set_snow_cover(snow);
        weather.set_ice(ice);
        weather.set_wetness(wet);
    } else {
        weather.turn_to(Weather::clear(), seconds(2.5));
        let snow = (weather.snow_cover_now() - tick.dt() / 2).max(Num::ZERO);
        let ice = (weather.ice_now() - tick.dt() / 2).max(Num::ZERO);
        let wet = (weather.wetness_now() - tick.dt() / 2).max(Num::ZERO);
        weather.set_snow_cover(snow);
        weather.set_ice(ice);
        weather.set_wetness(wet);
    }
}

/// Pour the lake and swift river, build the shelter shed, material yard, stone ramp, wooden pier,
/// and plant flanking forest woods.
pub fn build(mut level: LevelMut3d<'_>) {
    fn put(level: &mut LevelMut3d<'_>, size: [f32; 3], at: [f32; 3], material: Material) {
        let [x, y, z] = size.map(num);
        level.add(
            Model::cuboid(x, y, z).material(material),
            vec3(num(at[0]), num(at[1]), num(at[2])),
            GROUND,
        );
    }

    level.pour(Water::lake((6, 36)).dug(21, 2.5));
    let course = [(14, -84), (9, -48), (15, -18), (11, 2), (8, 22)];
    level.pour(Water::river(course).width(5).depth(0.65));

    let stone = Material::stone(Color::hex(0x7c_7971)).sized(0.7);
    let slate = Material::stone(Color::hex(0x45_484d)).sized(0.45);
    let board = Material::planks(Color::hex(0x6e_4d31))
        .aged(0.5)
        .sized(0.18);
    let beam = Material::wood(Color::hex(0x4a_3524)).aged(0.4);
    let tin = Material::rust(Color::hex(0x88_8c8d)).aged(0.35);
    let steel = Material::metal(Color::hex(0x75_7c82)).roughness(0.35);
    let brick = Material::brick(Color::hex(0x8c_4e3e)).aged(0.3);

    // Main stone yard terrace around (-4, -4), slightly above the meadow.
    put(&mut level, [12.0, 0.36, 9.0], [-3.0, 0.68, -4.5], stone);
    // Dark slate/asphalt test strip beside the yard to showcase porous darkening & specular sheen.
    put(&mut level, [3.4, 0.34, 4.6], [1.0, 0.70, -3.2], slate);
    // Sloped stone driveway ramp (16 deg) descending from yard so rain forms overland runoff rivulets.
    let ramp = Transform3d::at(num(-2.6), num(0.32), num(3.4)).turned_x(Angle::degrees(16));
    level.add(Model::cuboid(4.6, 0.24, 7.2).material(stone), ramp, GROUND);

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
    level.add(Model::cuboid(6.4, 0.10, 6.0).material(tin), roof, GROUND);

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
    // Windsock mast beside the shed.
    level.add(
        Model::cylinder(0.05, 3.2).standing().material(steel),
        vec3(num(-3.8), num(0.86), num(-7.8)),
        GROUND,
    );

    // Planted woods framing the valley while leaving clear sightlines over yard, river, and lake.
    level.plant(
        oak()
            .apart(11)
            .keep_clear((-2, 4), 16)
            .keep_clear((6, 34), 24)
            .keep_clear((12, -20), 10)
            .solid(0.35, TREES),
    );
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

/// Spawn campfires, warm porch lantern, and downward streetlamp cones.
pub fn light(mut entities: Entities<'_>) {
    let ember = Color::hex(0xff_8a3a);
    for at in FIRES {
        for turn in 0..3 {
            let log = Model::cylinder(0.06, 0.72).material(Material::wood(Color::hex(0x3a_2a1c)));
            let lies = Transform3d::from(at)
                .turned_z(Angle::degrees(82))
                .turned_y(Angle::degrees(turn * 60));
            entities.spawn((lies, log));
        }
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.22, 0)),
            Model::ellipsoid(0.26, 0.42, 0.26).material(Material::glowing(ember)),
            Light3d::glow(10).lumens(360),
            Fire { heat: Num::ONE },
        ));
    }
    // Porch lantern under the shed eave.
    entities.spawn((
        Transform3d::at(num(-4.9), num(3.35), num(-4.2)),
        Model::cylinder(0.09, 0.24).material(Material::glowing(Color::hex(0xff_d494))),
        Light3d::glow(14).lumens(900),
        Lamp,
    ));
    // Two downward cone streetlamps for dramatic volumetric fog, rain, and snow cones.
    let warm = Color::hex(0xff_c778);
    for [x, y, z] in [[2.1, 4.85, -6.8], [-0.3, 4.25, 11.4]] {
        entities.spawn((
            Transform3d::at(num(x), num(y), num(z)).facing(vec3(0, -1, 0)),
            Model::sphere(0.14).material(Material::glowing(warm)),
            Light3d::cone(warm, 18, Angle::degrees(110)).lumens(4200),
            Lamp,
        ));
    }
}

/// Populate standing figures (sheltered vs exposed), dynamic windsock, and river leaves.
pub fn populate(mut entities: Entities<'_>) {
    const LEAF_COLOURS: [u32; 4] = [0xc8_612c, 0xd9_a03a, 0x9c_3f22, 0xb8_862f];
    // Two figures: one sheltered inside shed, one clearly exposed east of the slanted roof shadow.
    let skin = Material::matte(Color::hex(0xb9_8a6c)).roughness(0.55);
    for (at, coat) in [
        (vec3(num(-6.8), num(0.97), num(-6.2)), 0x8a_4a34),
        (vec3(num(0.4), num(0.86), num(-3.2)), 0x3b_556e),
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
    // High-contrast orange/white windsock cone mounted at top of mast.
    entities.spawn((
        Transform3d::at(num(-3.8), num(4.05), num(-7.8)),
        Model::cone(0.22, 1.35)
            .material(Material::cloth(Color::hex(0xe8_5b24)).and(Color::hex(0xee_eeea))),
        WindSock { strain: Num::ZERO },
    ));
    // Drifting leaves along the river mouth into the lake shallows (freeze when ice forms).
    for (index, colour) in (0..48_i32).zip(LEAF_COLOURS.into_iter().cycle()) {
        let across = Num::from((index * 7) % 10) * num(0.35) - num(1.6);
        let along = Num::from(index) * num(0.72);
        let z = num(-10.0) + along;
        let x = num(11.2) - (z + num(10.0)) * num(0.08) + across;
        entities.spawn((
            Transform3d::at(x, num(0.5), z).turned_y(Angle::degrees(index * 37)),
            Model::cuboid(0.22, 0.02, 0.12).material(Color::hex(colour)),
            RiverLeaf,
        ));
    }
}

/// Open-sky rain and heavy snow extinguish exposed campfires while sheltered fires stay warm.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drown_fires(
    level: Level3d<'_>,
    weather: Res<'_, Weather>,
    mut fires: Query<'_, (&Transform3d, &mut Fire)>,
    tick: Tick,
) {
    for (at, fire) in &mut fires {
        if fire.heat > 0 && level.open_sky(at.position) {
            let falls = weather.rain_at(at.position) + weather.snow_now() * num(0.6);
            fire.heat = (fire.heat - falls / 120 * tick.dt()).max(Num::ZERO);
        }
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

/// Align and lift the windsock according to `weather.wind_at`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn blow_windsock(
    weather: Res<'_, Weather>,
    mut socks: Query<'_, (&mut Transform3d, &mut WindSock)>,
) {
    for (at, sock) in &mut socks {
        let wind = weather.wind_at(at.position);
        let speed = wind.length();
        let strain = (speed / 16).clamp(Num::ZERO, Num::ONE);
        sock.strain = strain;
        let yaw = if speed > num(0.1) {
            Angle::of(vec2(wind.z, wind.x))
        } else {
            Angle::ZERO
        };
        // Hangs nearly straight down in calm air, stands out horizontally in a gale.
        let lift = Angle::degrees(num(170.0) - strain * num(82.0));
        at.rotation = Rot3::about_y(yaw) * Rot3::about(Vec3::X, lift);
    }
}
