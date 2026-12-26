//! The yard, its shed and its lake, and what the rain does to a fire.

use thrum::prelude::*;

/// The layer the yard is solid on.
pub const GROUND: Layer = Layer::new("ground");
/// The trunks of the trees.
pub const TREES: Layer = Layer::new("trees");

/// A yard in a storm.
#[derive(Scene)]
pub struct Storm {
    /// One of [`VIEWS`](crate::VIEWS), counted from one.
    pub view: u32,
    /// How high the Sun stands, in degrees.
    pub sun: i32,
    /// Where it stands, in degrees from the north.
    pub bearing: i32,
    /// Whether it rains from the start and goes on. Otherwise the storm comes up, goes over and leaves a
    /// fair sky, in a minute.
    pub rests: bool,
}

impl Default for Storm {
    fn default() -> Self {
        Self {
            view: 1,
            sun: 24,
            bearing: 300,
            rests: false,
        }
    }
}

/// A fire, and how hot it is from 0 to 1.
#[derive(Component)]
pub struct Fire {
    /// What is left of it.
    pub heat: Num,
}

/// A lamp that no rain puts out.
#[derive(Component)]
pub struct Lamp;

/// Where the fire in the shed is, and the one in the open.
pub const FIRES: [Vec3; 2] = [Vec3::lit(-3.6, 0.16, -5.6), Vec3::lit(5.2, 0.06, 1.8)];

/// Level ground with a few shallow hollows, rising behind the yard and falling to the lake.
fn height(x: Num, z: Num) -> Num {
    let wave = |at: Num, long: f32| Angle::turns(at / num(long)).sin();
    let hollows = wave(x + z / 3, 7.0) * wave(z - x / 4, 9.0) * num(0.05);
    let behind = (-z - 14).max(Num::ZERO) / 8;
    let shore = (z - 9).clamp(Num::ZERO, Num::from(60)) / 14;
    hollows + behind - shore
}

/// The ground before the lake is poured.
pub fn land() -> Terrain {
    Terrain::shaped(512, 2, height)
        .material(SoilAsset::GRASS)
        .shore(SoilAsset::GRAVEL)
        .steep(SoilAsset::ROCK)
}

/// Pour the lake, lay the yard and put up the shed, the gate and the trees.
pub fn build(mut level: LevelMut3d<'_>) {
    level.pour(Water::lake((4, 34)).dug(20, 3));
    let stone = Material::stone(Color::hex(0x7d_7a72)).sized(0.7);
    let board = Material::planks(Color::hex(0x6e_4d31))
        .aged(0.5)
        .sized(0.18);
    let beam = Material::wood(Color::hex(0x4d_3826)).aged(0.4);
    let mut put = |size: [f32; 3], at: [f32; 3], material: Material| {
        let [x, y, z] = size.map(num);
        let model = Model::cuboid(x, y, z).material(material);
        level.add(model, vec3(num(at[0]), num(at[1]), num(at[2])), GROUND);
    };
    // The yard, laid a hand above the grass.
    put([11.0, 0.3, 8.0], [1.0, -0.08, -4.0], stone);
    // The shed: a floor of boards, three walls and a roof that leans out over the open side.
    put([4.6, 0.12, 4.6], [-3.4, 0.11, -5.8], board);
    put([0.12, 2.7, 4.6], [-5.7, 1.5, -5.8], board);
    put([4.6, 2.7, 0.12], [-3.4, 1.5, -8.1], board);
    put([4.6, 2.7, 0.12], [-3.4, 1.5, -3.5], board);
    for z in [-8.0, -5.8, -3.6] {
        put([0.14, 2.7, 0.14], [-1.2, 1.5, z], beam);
    }
    put([0.16, 0.18, 5.4], [-1.2, 2.9, -5.8], beam);
    let roof = Transform3d::at(num(-3.0), num(3.15), num(-5.8)).turned_z(Angle::degrees(-5));
    let tin = Material::rust(Color::hex(0x8a_8d8c)).aged(0.35);
    level.add(Model::cuboid(6.2, 0.08, 5.8).material(tin), roof, GROUND);
    furnish(&mut level);
    level.plant(oak().apart(11).keep_clear((0, 4), 17).solid(0.3, TREES));
}

/// An oak: a trunk and a crown of six rounds.
fn oak() -> Plants {
    let bark = Material::matte(Color::hex(0x4e_3d_2e));
    let rounds = [
        ([0.0, 4.6, 0.0], 2.1, 0x35_52_24),
        ([1.6, 5.4, 0.5], 1.6, 0x40_60_2a),
        ([-1.5, 5.1, 0.9], 1.7, 0x3a_59_27),
        ([0.3, 5.3, -1.6], 1.6, 0x31_4d_22),
        ([-0.5, 6.7, -0.2], 1.7, 0x46_67_2e),
        ([0.7, 6.2, 1.5], 1.2, 0x42_62_2b),
    ];
    let trunk = Model::cylinder(0.3, 4.4).standing().material(bark);
    rounds
        .into_iter()
        .fold(Plants::of(trunk), |tree, (at, radius, green)| {
            let leaves = Model::sphere(radius).material(Material::matte(Color::hex(green)));
            tree.with(leaves, vec3(num(at[0]), num(at[1]), num(at[2])))
        })
}

/// A table, barrels and the gate with its lamp.
fn furnish(level: &mut LevelMut3d<'_>) {
    let board = Material::planks(Color::hex(0x7a_5a3c))
        .aged(0.6)
        .sized(0.14);
    let beam = Material::wood(Color::hex(0x4d_3826)).aged(0.4);
    let iron = Material::metal(Color::hex(0x55_5a5e)).roughness(0.5);
    let mut put = |model: Model, [x, y, z]: [f32; 3]| {
        level.add(model, vec3(num(x), num(y), num(z)), GROUND);
    };
    for [x, z] in [[4.9, -6.6], [5.6, -6.1], [5.1, -5.8]] {
        put(
            Model::cylinder(0.3, 0.9).standing().material(board),
            [x, 0.07, z],
        );
        put(
            Model::cylinder(0.31, 0.05).standing().material(iron),
            [x, 0.3, z],
        );
        put(
            Model::cylinder(0.31, 0.05).standing().material(iron),
            [x, 0.65, z],
        );
    }
    // The gate, with an arm for the lamp.
    for z in [-3.4, -0.6] {
        put(
            Model::cuboid(0.18, 2.9, 0.18).standing().material(beam),
            [4.4, 0.0, z],
        );
    }
    put(
        Model::cuboid(0.16, 0.16, 3.6).material(beam),
        [4.4, 2.95, -2.0],
    );
    // A table in the open, and one under the roof.
    for table in [
        vec3(num(1.4), num(0.07), num(-6.2)),
        vec3(num(-4.6), num(0.17), num(-4.4)),
    ] {
        let top = Model::cuboid(1.7, 0.07, 0.8).standing().material(board);
        level.add(top, table + Vec3::UP * num(0.8), GROUND);
        for (dx, dz) in [(-0.75, -0.3), (0.75, -0.3), (-0.75, 0.3), (0.75, 0.3)] {
            let leg = Model::cuboid(0.08, 0.8, 0.08).standing().material(beam);
            level.add(leg, table + vec3(num(dx), 0, num(dz)), GROUND);
        }
    }
}

/// Light the two fires and the lamp.
pub fn light(mut entities: Entities<'_>) {
    let ember = Color::hex(0xff_8a3a);
    for at in FIRES {
        for turn in 0..3 {
            let log = Model::cylinder(0.06, 0.7).material(Material::wood(Color::hex(0x3a_2a1c)));
            let lies = Transform3d::from(at)
                .turned_z(Angle::degrees(82))
                .turned_y(Angle::degrees(turn * 60));
            entities.spawn((lies, log));
        }
        entities.spawn((
            Transform3d::from(at + vec3(0, 0.22, 0)),
            Model::ellipsoid(0.26, 0.42, 0.26).material(Material::glowing(ember)),
            Light3d::glow(9).lumens(300),
            Fire { heat: Num::ONE },
        ));
    }
    entities.spawn((
        Transform3d::at(num(4.4), num(2.6), num(-2.0)),
        Model::cylinder(0.09, 0.26).material(Material::glowing(Color::hex(0xff_d9a0))),
        Light3d::glow(14).lumens(700),
        Lamp,
    ));
}

/// Two people of shapes: one in the open, and one under the roof.
pub fn stand(mut entities: Entities<'_>) {
    let skin = Material::matte(Color::hex(0xb9_8a6c)).roughness(0.55);
    for (at, coat) in [
        (vec3(num(-0.4), num(0.07), num(-2.6)), 0x4a_5f74),
        (vec3(num(-4.6), num(0.17), num(-6.6)), 0x8a_4a34),
    ] {
        let coat = Material::cloth(Color::hex(coat)).and(Color::hex(0x2f_3136));
        let boots = Material::matte(Color::hex(0x2b_2622)).roughness(0.7);
        let mut part = |model: Model, up: [f32; 3]| {
            let [x, y, z] = up.map(num);
            entities.spawn((Transform3d::from(at + vec3(x, y, z)), model));
        };
        for side in [-0.11, 0.11] {
            part(Model::capsule(0.09, 0.9).material(boots), [side, 0.45, 0.0]);
        }
        part(Model::capsule(0.23, 0.85).material(coat), [0.0, 1.08, 0.0]);
        for side in [-0.29, 0.29] {
            part(Model::capsule(0.07, 0.66).material(coat), [side, 1.06, 0.0]);
        }
        part(
            Model::ellipsoid(0.2, 0.26, 0.22).material(skin),
            [0.0, 1.62, 0.0],
        );
    }
}

/// Bring the storm up and let it go over.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn turn(place: Res<'_, Storm>, mut weather: ResMut<'_, Weather>, tick: Tick) {
    let gone = tick.in_scene();
    if place.rests {
        weather.turn_to(Weather::storm(), Seconds::ZERO);
    } else if gone < seconds(26) {
        weather.turn_to(Weather::storm(), seconds(14));
    } else {
        weather.turn_to(Weather::fair(), seconds(16));
    }
}

/// Rain puts out a fire that it reaches.
#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are lent by value"
)]
pub fn drown(
    level: Level3d<'_>,
    weather: Res<'_, Weather>,
    mut fires: Query<'_, (&Transform3d, &mut Fire)>,
    tick: Tick,
) {
    for (at, fire) in &mut fires {
        if fire.heat > 0 && level.open_sky(at.position) {
            let falls = weather.rain_at(at.position);
            fire.heat = (fire.heat - falls / 120 * tick.dt()).max(Num::ZERO);
        }
    }
}
