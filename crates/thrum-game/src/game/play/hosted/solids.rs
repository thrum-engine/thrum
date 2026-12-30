//! Entities' models as rows of the prepared 3D scene, and the picture's camera and sky.
//!
//! The scene is prepared once for a world's capacity. World slot `s` owns the same slot in each
//! mesh's pool of rows and one row of the material table, so an entity can appear, change shape
//! or change colour at any tick without a limit to reach and without preparing again. The rows and
//! materials of the level's pieces, which stand still, follow the entities'.
#[cfg(feature = "dev")]
use std::cell::Cell;
use std::{
    cell::RefCell,
    sync::{Arc, LazyLock},
};

use glam::Vec3;
use thrum_app::device_picture;
use thrum_asset_gpu::{CookedAssets, CookedSource};
use thrum_core::sim::PublicationPage;
use thrum_render::{
    abi::{InstanceRecord, LogicalPartId, MaterialRecord},
    atmosphere::{Aerosol, AtmosphereFrame, HARVARD_1908},
    capabilities::DeviceContext,
    contribution::FeatureEntry,
    extract::{Basis, ExtractReport, RenderExtractor, RenderRow, SourceTick},
    look::Look,
    runtime::{FrameError, SceneFrame},
    synthetic::{
        CarriedLight, Carrier, CullMode, FrameLighting, LightCone, MAX_CANDELA, MAX_LIGHT_RADIUS,
        PictureRows, Reconstruction, SyntheticMeshChoice, SyntheticMeshes, SyntheticPointLight,
        SyntheticScene, SyntheticView,
    },
};
#[cfg(feature = "dev")]
use thrum_render::{governor::QualityState, look::ResolvedLook};

use crate::{
    Below, Entity, Ground, LightLook3d, Model, Pose3d, Sky, Transform3d,
    data::Stored,
    frame::{look::Looks, standing::Showing},
};
use crate::{Material, definition::model::Solid};

use super::{
    super::hosted_assets::AssetReader,
    cloud_sea::CloudSea,
    lands::Lands,
    level_models::{LevelModels, Soils},
    made::{For, Near, Shelf},
    meshes::Mesh,
    shades::Surfaces,
    surfaces::{Covered, GLOW, Shown, Stands},
    wheels::Wheels,
};

/// Rows a world slot owns: one for each mesh, and a second dome for a capsule's other end.
mod extract;
mod monitors;

const POOLS: u32 = FAR_DOME + 1;
const FAR_DOME: u32 = 5;
const _: () = assert!(Mesh::Dome as u32 + 1 == FAR_DOME);
/// A made shape has one row, which names its mesh, in the pool of a dome that it does not have.
const MADE: u32 = FAR_DOME;
/// The most rows one model draws.
pub(super) const PARTS: u32 = 3;
/// The light of a full Moon, in lux. The real one gives a quarter of this, which reads as black.
const MOON_LUX: f32 = 1.0;
/// The Moon's grey light, which an eye in the dark sees as blue. Its luminance is one.
const MOON_COLOUR: [f32; 3] = [0.76, 1.0, 1.707];
/// How much light a sea of cloud sends back up, seen from far off with its hollows.
const CLOUD: crate::Color = crate::Color::rgb(0.62, 0.63, 0.65);
/// The brightest a lamp's own model shines, in candela a square metre.
const MOST_SHINE: f32 = 400.0;
/// The darkest light the eye adapts to, in EV at ISO 100.
const DARKEST_EV: f32 = -2.0;

/// The light of a star of the first magnitude, in lux.
const FIRST_STAR: f32 = 1.0e-6;
/// The stars, brighter than they are, as the Moon is, and the faint ones more so. In their own
/// light a player sees none beside a full Moon.
static STARS: LazyLock<Vec<[f32; 4]>> = LazyLock::new(|| {
    let shown = |lux: f32| 30.0 * FIRST_STAR * (lux / FIRST_STAR).powf(0.8);
    HARVARD_1908
        .iter()
        .map(|&[x, y, z, lux]| [x, y, z, shown(lux)])
        .collect()
});

pub(super) struct Solids {
    pub(super) has_monitors: bool,
    capacity: u32,
    /// Three addressable pieces for the eye currently being submitted.
    /// Equal addresses on different screens have distinct view histories.
    override_base: Option<u32>,
    asked: crate::Look,
    /// Places for the lights that frame functions draw, which take none from the scene's lamps.
    drawn_lamps: usize,
    look: Look,
    lens: Option<crate::definition::lens::Glass>,
    reconstruction: Reconstruction,
    /// Whether the scene is prepared for a sky with weather.
    weather: bool,
    retained: RefCell<Retained>,
    clouds_below: CloudSea,
    /// The look last told to `status`.
    #[cfg(feature = "dev")]
    reported: RefCell<Option<ResolvedLook>>,
    /// What gave way when that was last told, and the display's rate then.
    #[cfg(feature = "dev")]
    reported_rate: Cell<Option<(Option<QualityState>, u32)>>,
}

/// What a row of the scene shows.
#[cfg(feature = "dev")]
pub(super) enum Owner {
    /// The scene's level ground.
    Ground,
    /// The model of the entity in a world slot.
    Slot(u32),
    /// A piece of the level.
    Piece(u64),
    /// A wheel of a car.
    Wheel(Entity),
}

/// What the renderer holds of the world, kept between pictures.
struct Retained {
    level: LevelModels,
    wheels: Wheels,
    /// The hills the scenes stand on, for a game with some.
    lands: Option<Lands>,
    /// Each world slot's own material as the last extraction read it, then each level place's and
    /// each wheel's.
    materials: Vec<Covered>,
    /// The mesh of each world slot's made shape and how near that is for, as the last extraction chose
    /// them.
    made: Vec<(u32, Near)>,
    /// The pictures that lie on shapes.
    pictures: Shown,
    /// World slots, level places and wheels whose row of the table must be written in the next picture.
    changed: Vec<u32>,
    /// World slots whose row holds this screen's colours instead of the world's.
    dressed: Vec<u32>,
    /// Counts each world slot's cuts, so that a cut row starts a new life in the renderer.
    cuts: Vec<u32>,
    /// Attached entities whose parent turned or grew in the tick, so that they swing between its
    /// ends. The renderer blends a row in a straight line, so each picture places them.
    swinging: Vec<Entity>,
    /// The ground as the last extraction laid it, and as this picture needs it.
    ground: [Slab; 2],
    source: Option<SourceTick>,
    /// A change to who carries whom or who is visible can affect many more models.
    tree_stamp: u64,
    /// Models that depend on the eye or on another entity, even when their own rows stand still.
    revisit: Vec<u32>,
    #[cfg(debug_assertions)]
    complete_walks: usize,
    /// The daylight the glowing rows were written for.
    light: f32,
}

/// The drawn part of level ground, which goes on for ever.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slab {
    centre: [f32; 2],
    half_width: f32,
    /// Counts the times it was laid anew, so that no motion is seen in it.
    laid: u64,
}

impl Slab {
    /// Enough for a camera within 8 km of the world's origin and up to 5 m high.
    const FIRST: Self = Self {
        centre: [0.0; 2],
        half_width: 32_000.0,
        laid: 1,
    };
    /// The renderer takes no row a thousand kilometres wide. This reaches past the horizon of a
    /// camera 70 km up.
    const WIDEST: f32 = 480_000.0;

    /// The slab for a camera at `eye`. It reaches past the horizon of the sky's round Earth, so
    /// that none of the planet shows under the sky, and it stays where it is until the camera has
    /// gone a good part of the way to its edge or needs another size.
    fn needed(height: f32) -> f32 {
        let height = height.abs();
        let curve = height.min(HIGHEST_AIR) / EARTH_RADIUS;
        // The way along a flat ground to where it meets the line of sight to the round horizon.
        let horizon = if curve > 0.0 {
            height / (curve * (2.0 + curve)).sqrt()
        } else {
            0.0
        };
        // A pixel on the horizon takes the ground at a point that moves inside it and the sky at
        // its middle. So the edge has to be a small part of a pixel below the level, or the middle
        // is past the round horizon while the ground misses the point, and the planet shows. From
        // higher up the two are pixels apart.
        let needed = (8.0 * horizon).min(100_000.0).max(2.0 * horizon);
        needed.min(Self::WIDEST)
    }

    fn under(self, eye: [f32; 3]) -> Self {
        let [x, height, z] = eye;
        self.fit([x, z], Self::needed(height))
    }

    fn enclosing(self, mut eyes: impl Iterator<Item = [f32; 3]>, fallback: [f32; 3]) -> Self {
        let Some(first) = eyes.next() else {
            return self.under(fallback);
        };
        let Some(second) = eyes.next() else {
            return self.under(first);
        };
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for [x, height, z] in [first, second].into_iter().chain(eyes) {
            let margin = Self::needed(height);
            for (i, p) in [x, z].into_iter().enumerate() {
                low[i] = low[i].min(p - margin);
                high[i] = high[i].max(p + margin);
            }
        }
        let centre = [0, 1].map(|i| low[i].midpoint(high[i]));
        let span = [0, 1].map(|i| high[i] - centre[i]);
        let needed = span[0].max(span[1]).min(Self::WIDEST);
        let mut slab = self.fit(centre, needed);
        if (0..2).any(|i| (centre[i] - slab.centre[i]).abs() + span[i] > slab.half_width)
            && slab.centre.map(f32::to_bits) != centre.map(f32::to_bits)
        {
            slab.centre = centre;
            slab.laid = self.laid + 1;
        }
        slab
    }

    fn fit(self, [x, z]: [f32; 2], needed: f32) -> Self {
        let mut half_width = self.half_width;
        if half_width < needed || half_width > needed * 4.0 {
            half_width = Self::FIRST.half_width;
            while half_width < needed {
                half_width = (half_width * 2.0).min(Self::WIDEST);
            }
        }
        let strays = [x, z]
            .iter()
            .zip(self.centre)
            .any(|(at, centre)| (at - centre).abs() > half_width / 4.0);
        if !strays && half_width.to_bits() == self.half_width.to_bits() {
            return self;
        }
        Self {
            centre: if strays { [x, z] } else { self.centre },
            half_width,
            laid: self.laid + 1,
        }
    }

    fn row(self) -> RenderRow {
        let [x, z] = self.centre.map(f64::from);
        let width = 2.0 * self.half_width;
        let wide = [[width, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, width]];
        RenderRow::new(0, self.laid, 1, [x, -0.5, z], 0).with_basis(wide)
    }

    /// How far a view of it has to reach.
    fn far(self, eye: [f32; 3]) -> f32 {
        // The far corner of a square whose centre is up to an eighth of its width away.
        2.0 * self.half_width + eye[1].abs()
    }
}

const EARTH_RADIUS: f32 = 6_371_000.0;
/// The top of the sky's air, in metres. A camera above it sees the air as from there.
const HIGHEST_AIR: f32 = 100_000.0;

/// One drawn piece of a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub(super) pool: u32,
    pub(super) position: [f32; 3],
    pub(super) basis: Basis,
}

impl Part {
    /// The mesh the piece of a model is drawn with, when it is seen from so near.
    pub(super) fn mesh(self, model: &Model, shelf: &Shelf, near: Near, by: For) -> u32 {
        match &model.solid {
            Solid::Made(made) => shelf.mesh(made, near, by),
            _ => self.engines_mesh(),
        }
    }

    /// The mesh of the engine's own that a piece is drawn with, for a model that is not made.
    pub(super) const fn engines_mesh(self) -> u32 {
        mesh_of(self.pool)
    }
}

const fn mesh_of(pool: u32) -> u32 {
    if pool == FAR_DOME {
        Mesh::Dome as u32
    } else {
        pool
    }
}

/// What a glow of 1 is worth in this picture: in the material table of the shapes, and in a model's own.
pub(super) fn glow(game: crate::game::PublishedView<'_>) -> [f32; 2] {
    let light = white_in(game.presentation.eye().value::<Sky>().unwrap_or_default());
    [GLOW * light, super::props::GLOW]
}

/// The renderer's material table while a picture's rows are written into it.
struct Table<'a, 'rows> {
    rows: thrum_render::runtime::MaterialRows<'rows>,
    /// The luminance of a white surface in this daylight.
    light: f32,
    pictures: &'a mut Shown,
    shades: Option<&'a Surfaces>,
}

impl Table<'_, '_> {
    fn wear(&self, row: usize, material: &Material) {
        if let Some(shades) = self.shades {
            shades
                .shared
                .wear(row, shades.worn(material, row == GROUND));
        }
    }

    fn ground(&mut self, ground: Material) {
        if let Some(row) = self.rows.get_mut(GROUND) {
            *row = Covered::ground(ground).record(self.light, self.pictures);
            self.wear(GROUND, &ground);
        }
    }

    /// Write what a slot of the world is made of.
    fn write(&mut self, slot: u32, covered: &Covered) {
        let at = slot as usize + 1;
        if let Some(row) = self.rows.get_mut(at) {
            *row = covered.record(self.light, self.pictures);
            self.wear(at, &covered.material);
        }
    }

    fn lamp(&mut self, slot: u32, shown: &Covered, look: &LightLook3d) {
        let at = slot as usize + 1;
        if let Some(row) = self.rows.get_mut(at) {
            *row = lamp_record(shown, look, self.light, self.pictures);
            self.wear(at, &shown.material);
        }
    }
}

/// The row of the ground, before those of the world's slots.
const GROUND: usize = 0;

/// The luminance of a white surface lying in this sky's light, in steps of a quarter stop so
/// that a slow sunset does not write every glowing row in every picture.
fn white_in(sky: Sky) -> f32 {
    let stops = (sky.daylight() / std::f32::consts::PI).log2();
    ((stops * 4.0).round() / 4.0).exp2()
}

/// The pieces a model draws at a pose, with a scale on each of its own axes. A piece with no
/// volume is left out.
pub(super) fn parts(
    model: &Model,
    pose: Pose3d,
    scale: [f32; 3],
) -> impl Iterator<Item = Part> + use<> {
    let axes = (pose.rotation * model.facing())
        .axes()
        .map(|axis| Vec3::from_array(axis.f32()));
    let size = model.size.f32();
    let upright = model.stance.tip == crate::Angle::ZERO;
    let foot = if model.stance.standing && upright {
        axes[1] * (size[1] / 2.0 * scale[1])
    } else if model.stance.standing {
        let up = Vec3::from_array(pose.rotation.axes()[1].f32());
        up * (model.reaches_down().float() * scale[1])
    } else {
        let off = model.off_centre().f32();
        (0..3)
            .map(|axis| axes[axis] * (off[axis] * scale[axis]))
            .sum()
    };
    let piece = |pool: u32, lift: f32, size: [f32; 3]| {
        let columns: [Vec3; 3] =
            std::array::from_fn(|column| axes[column] * (size[column] * scale[column]));
        let volume = columns[0].dot(columns[1].cross(columns[2]));
        let position = Vec3::from_array(pose.position) + foot + axes[1] * (lift * scale[1]);
        (volume.is_finite() && volume.abs() > 1e-12 && position.is_finite()).then(|| Part {
            pool,
            position: position.to_array(),
            basis: columns.map(|column| column.to_array()),
        })
    };
    let pieces: [Option<Part>; PARTS as usize] = match &model.solid {
        Solid::Capsule => {
            let [across, tall, depth] = size;
            let straight = (tall - across).max(0.0);
            let ball = [across, across, depth];
            // The far dome hangs upside down: turned half round its front-to-back axis.
            let under = piece(FAR_DOME, -straight / 2.0, ball).map(|part| {
                let [x, y, z] = part.basis;
                Part {
                    basis: [x.map(|v| -v), y.map(|v| -v), z],
                    ..part
                }
            });
            [
                piece(Mesh::Dome as u32, straight / 2.0, ball),
                under,
                piece(Mesh::Tube as u32, 0.0, [across, straight, depth]),
            ]
        }
        // The cooked models draw it.
        Solid::Asset(_) => [None, None, None],
        Solid::Made(made) if made.0.is_nothing() => [None, None, None],
        Solid::Made(_) => [piece(MADE, 0.0, size), None, None],
        solid => {
            let mesh = match solid {
                Solid::Cuboid => Mesh::Cuboid,
                Solid::Sphere => Mesh::Ball,
                Solid::Cylinder => Mesh::Tube,
                Solid::Cone | Solid::Capsule | Solid::Asset(_) | Solid::Made(_) => Mesh::Cone,
            };
            [piece(mesh as u32, 0.0, size), None, None]
        }
    };
    pieces.into_iter().flatten()
}

impl Solids {
    pub(super) fn new(
        setup: crate::game::RenderSetup<'_>,
        capacity: u32,
        device: &DeviceContext,
        cooked: Option<CookedSource>,
        assets: Option<&CookedAssets>,
    ) -> Self {
        let game = setup.view;
        let binding = device.limits().max_storage_buffer_binding_size;
        let pictures = Shown::new(cooked.clone(), assets.map(CookedAssets::lease));
        let reconstruction = game
            .presentation
            .look()
            .drawn()
            .sampling
            .reconstruction(device);
        let lands = Lands::of(setup, cooked);
        Self::of(setup, capacity, reconstruction, binding, (lands, pictures))
    }

    /// The game that a reload brings, on the same device and with its assets where they were.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn reloaded(
        &self,
        setup: crate::game::RenderSetup<'_>,
        capacity: u32,
        device: &DeviceContext,
    ) -> Self {
        let game = setup.view;
        let retained = self.retained.borrow();
        let reconstruction = game
            .presentation
            .look()
            .drawn()
            .sampling
            .reconstruction(device);
        let lands = Lands::again(retained.lands.as_ref(), setup);
        let binding = retained.level.binding();
        let pictures = Shown::new(None, None);
        Self {
            clouds_below: self.clouds_below.again(game.definition.art().bank),
            ..Self::of(setup, capacity, reconstruction, binding, (lands, pictures))
        }
    }

    /// Show the pictures that lay on the shapes of this one, whose scene the next game goes on in.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn hand_pictures(&self, next: &Self) {
        next.retained
            .borrow_mut()
            .pictures
            .go_on(&mut self.retained.borrow_mut().pictures);
    }

    /// Whether these rows hold everything another build of the game can put in a level, and its
    /// cars.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn holds_levels_of(&self, setup: crate::game::RenderSetup<'_>) -> bool {
        let game = setup.view;
        let retained = self.retained.borrow();
        self.override_base.is_some()
            == game
                .definition
                .views()
                .iter()
                .any(|view| view.split.per_player)
            && retained.level.places() == LevelModels::places_in(game)
            && retained.wheels.room() == Wheels::cars_in(setup.cars, self.capacity)
    }

    /// Whether these hills, or none, are what another build of the game needs.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn holds_lands_of(&self, game: crate::game::PublishedView<'_>) -> bool {
        self.retained.borrow().lands.is_some() == Lands::needed(game)
    }

    /// Draw whatever wears these of the game's surface shaders with points that they can move.
    pub(super) fn follow_shades(&self, shades: Option<&Surfaces>) {
        if let Some(shades) = shades {
            let level = &mut self.retained.borrow_mut().level;
            level.follow_moving(shades.moving());
        }
    }

    /// Tell the grass of a picture what blows over it and who walks through it.
    pub(super) fn show_grass(
        &self,
        game: crate::game::PublishedView<'_>,
        source: SourceTick,
        alpha: f32,
    ) {
        if let Some(lands) = &mut self.retained.borrow_mut().lands {
            lands.show_grass(game, source, alpha);
        }
    }

    /// What draws the hills it stands on, for a game with some.
    pub(super) fn hills(&self) -> Option<thrum_land_gpu::Ground> {
        self.retained.borrow().lands.as_ref().map(Lands::ground)
    }

    /// Whether `game` asks for the look this scene was prepared with.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn draws(&self, game: crate::game::PublishedView<'_>) -> bool {
        // The exposure is read for each picture.
        self.asked.exposure(0.0) == game.presentation.look().exposure(0.0)
            && self.lens.is_some() == glass(game).is_some()
            && self
                .clouds_below
                .draws(game.definition.art().bank.is_some())
    }

    /// Whether the picture gives way otherwise, or on another display, than at the last call.
    #[cfg(feature = "dev")]
    pub(super) fn rate_changed(&self, state: Option<QualityState>, hertz: u32) -> bool {
        let now = Some((state, hertz));
        self.reported_rate.replace(now) != now
    }

    /// What each part of the look became, once for each change.
    #[cfg(feature = "dev")]
    pub(super) fn report(&self, resolved: ResolvedLook) -> Option<serde_json::Value> {
        let mut reported = self.reported.borrow_mut();
        (reported.as_ref() != Some(&resolved)).then(|| {
            reported
                .insert(resolved)
                .parts(&self.look)
                .into_iter()
                .map(|part| {
                    serde_json::json!({
                        "part": part.part,
                        "asked": part.asked,
                        "chosen": part.chosen,
                        "why": part.why,
                    })
                })
                .collect()
        })
    }

    fn of(
        setup: crate::game::RenderSetup<'_>,
        capacity: u32,
        reconstruction: Reconstruction,
        binding: u64,
        (lands, pictures): (Option<Lands>, Shown),
    ) -> Self {
        let game = setup.view;
        let slots = capacity as usize;
        let soils = if lands.is_some() {
            Soils::Drawn
        } else {
            Soils::OneColour
        };
        let mut level = LevelModels::new(game, 1 + capacity * POOLS, capacity, binding, soils);
        let places = level.places() as usize;
        let mut materials =
            vec![Covered::from(Material::matte(crate::Color::WHITE)); slots + places];
        let wheels = Wheels::new(
            Wheels::cars_in(setup.cars, capacity),
            1 + capacity * POOLS + level.rows(),
            capacity + level.places(),
        );
        materials.extend(wheels.materials());
        level.follow(&game.state().environment.level3d, &mut materials, |_| ());
        {
            let page = game.page();
            page.visit(|handle, _| {
                if let Some(model) = page.component::<Stored<Model>>(handle)
                    && let Some(row) = materials.get_mut(handle.slot as usize)
                {
                    *row = model.0.material.into();
                }
            });
        }
        let split = game
            .definition
            .views()
            .iter()
            .any(|view| view.split.per_player);
        let override_base = split.then(|| 1 + capacity * POOLS + level.rows() + wheels.rows());
        Self {
            capacity,
            override_base,
            has_monitors: Self::needs_cameras(game.page()),
            asked: game.presentation.look(),
            drawn_lamps: if game.definition.art().drawn.is_some() {
                crate::frame::draw3d::MOST_LIGHTS
            } else {
                0
            },
            look: game.presentation.look().drawn(),
            lens: glass(game),
            reconstruction,
            weather: game.definition.weather(),
            clouds_below: CloudSea::of(game.definition.art().bank),
            #[cfg(feature = "dev")]
            reported: RefCell::new(None),
            #[cfg(feature = "dev")]
            reported_rate: Cell::new(None),
            retained: RefCell::new(Retained {
                level,
                wheels,
                lands,
                materials,
                made: vec![(Mesh::Cuboid as u32, Near::LEVEL); slots],
                pictures,
                changed: Vec::new(),
                dressed: Vec::new(),
                cuts: vec![0; slots],
                swinging: Vec::new(),
                ground: [Slab::FIRST; 2],
                source: None,
                tree_stamp: 0,
                revisit: Vec::new(),
                #[cfg(debug_assertions)]
                complete_walks: 0,
                // No daylight matches it, so the first picture writes the whole table.
                light: f32::NAN,
            }),
        }
    }

    /// The most entities the game holds.
    pub(super) const fn limit(&self) -> u32 {
        self.capacity
    }

    /// How the scene is drawn, and the reconstruction its device has for it.
    pub(super) const fn look(&self) -> (Look, Reconstruction) {
        (self.look, self.reconstruction)
    }

    /// What draws the sea of cloud below a scene, for a game with one.
    pub(super) fn cloud_sea(&self) -> Option<Box<dyn FeatureEntry>> {
        self.clouds_below.drawer()
    }

    /// What the player should be told of a level, of wheels or of a sky that cannot all be drawn.
    pub(super) fn take_notice(&self) -> Option<String> {
        let mut retained = self.retained.borrow_mut();
        let level = retained.level.take_notice();
        level
            .or_else(|| retained.wheels.take_notice())
            .or_else(|| retained.pictures.take_notice())
            .or_else(|| self.clouds_below.take_notice())
    }

    fn part(&self, pool: u32, slot: u32) -> LogicalPartId {
        LogicalPartId::new(1 + pool * self.capacity + slot)
    }
    fn slot(&self, pool: u32, slot: u32) -> u32 {
        self.part(pool, slot).slot()
    }

    /// The renderer's generation of an entity's model.
    pub(super) fn life(&self, handle: thrum_core::Handle, held: bool) -> u64 {
        let cuts = &self.retained.borrow().cuts;
        life(
            handle.generation,
            cuts.get(handle.slot as usize).copied().unwrap_or(0),
            held,
        )
    }

    /// What a row of the scene shows.
    #[cfg(feature = "dev")]
    pub(super) fn owner(&self, row: u32) -> Option<Owner> {
        let Some(place) = row.checked_sub(1) else {
            return Some(Owner::Ground);
        };
        if let Some(base) = self.override_base
            && row >= base
        {
            let slot = (row - base) / PARTS;
            return (slot < self.capacity).then_some(Owner::Slot(slot));
        }
        if place < self.capacity * POOLS {
            return Some(Owner::Slot(place % self.capacity));
        }
        let retained = self.retained.borrow();
        let piece = retained.level.piece_of(row).map(Owner::Piece);
        piece.or_else(|| retained.wheels.car_of(row).map(Owner::Wheel))
    }

    /// The rows that show the model of the entity in a world slot.
    pub(super) fn rows_of(&self, slot: u32) -> impl Iterator<Item = u32> + '_ {
        let dressed = self.override_base.into_iter().flat_map(move |base| {
            let first = base + slot * PARTS;
            first..first + PARTS
        });
        (0..POOLS)
            .map(move |pool| self.slot(pool, slot))
            .chain(dressed)
    }

    /// The rows of what stands still: the level ground, and the level's pieces.
    pub(super) fn standing(&self) -> [std::ops::Range<u32>; 2] {
        let pieces = 1 + self.capacity * POOLS;
        [0..1, pieces..pieces + self.retained.borrow().level.rows()]
    }

    /// The scene to prepare: row 0 is the ground, and every other row waits for an entity.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "the browser device is not Send; the browser host is single-threaded"
        )
    )]
    pub(super) fn scene(&self) -> Result<SyntheticScene, thrum_render::error::RenderError> {
        let retained = &mut *self.retained.borrow_mut();
        let entities = self.capacity * POOLS + 1;
        let rows = entities + retained.level.rows() + retained.wheels.rows();
        let mut scene = SyntheticScene::grid(1)?;
        scene.override_base = self.override_base;
        let rows = if self.override_base.is_some() {
            rows.checked_add(self.capacity.saturating_mul(PARTS))
                .ok_or(thrum_render::error::RenderError::InstanceTableCapacity)?
        } else {
            rows
        };
        let lamps = self.asked.lamps as usize + self.drawn_lamps;
        scene.local_lights = vec![SyntheticPointLight::DARK; lamps];
        scene.star_catalogue = Some(&STARS);
        scene.lens = self.lens;
        self.look.request(&mut scene)?;
        scene.view = scene.view.with_view_sheet(self.has_monitors);
        scene.sun_shadows = true;
        // What the camera or a layer of the Sun's shadows cannot see is not drawn, so a picture costs
        // what it shows and not what the scene holds.
        scene.camera_culling = CullMode::Frustum;
        let pictures = &mut retained.pictures;
        scene.laid = Some(pictures.pictures());
        scene.materials = std::iter::once(Ground::plain().into())
            .chain(retained.materials.iter().copied())
            .map(|covered: Covered| covered.record(0.0, pictures))
            .collect();
        scene.instances = (0..rows)
            .map(|slot| {
                let mut row = InstanceRecord::identity(slot, 0);
                row.deactivate();
                row
            })
            .collect();
        scene.meshes = Some(Arc::new(SyntheticMeshes {
            meshes: retained.level.prepared(),
            slots: (0..rows)
                .map(|slot| {
                    let pool = slot.saturating_sub(1) / self.capacity.max(1);
                    // A level's row and a wheel's name their mesh when they are placed.
                    SyntheticMeshChoice::Mesh(if slot < entities { mesh_of(pool) } else { 0 })
                })
                .collect(),
            updates: Some(retained.level.meshes()),
        }));
        Ok(scene)
    }

    /// Write the table rows whose material or light changed: the world's, then this screen's.
    pub(super) fn materials(
        &self,
        game: crate::game::PublishedView<'_>,
        assets: &AssetReader,
        table: thrum_render::runtime::MaterialRows<'_>,
    ) {
        let light = white_in(game.presentation.eye().value::<Sky>().unwrap_or_default());
        let mut retained = self.retained.borrow_mut();
        let retained = &mut *retained;
        retained.level.settle();
        let pictured = retained
            .pictures
            .follow(&assets.catalog, &game.definition.program().content.labels);
        let feeds = std::mem::take(&mut retained.pictures.changed_cameras);
        // A replaced table has no record of a previous screen's rows,
        // even if this source still has its extraction cache.
        let refresh = table.needs_full_refresh() || retained.light.is_nan();
        let mut table = Table {
            rows: table,
            light,
            pictures: &mut retained.pictures,
            shades: assets.shades.surfaces.as_ref(),
        };
        if let Some(ground) = level_ground(game) {
            table.ground(ground);
        }
        let relit = retained.light.to_bits() != light.to_bits();
        retained.light = light;
        if refresh || relit || pictured || feeds {
            for (slot, covered) in (0..).zip(&retained.materials) {
                let material = &covered.material;
                let glows = relit && material.glow > crate::Num::ZERO;
                if refresh
                    || glows
                    || (pictured && material.cover.laid().is_some())
                    || (feeds && covered.shows_camera())
                {
                    table.write(slot, covered);
                }
            }
        }
        for slot in retained.changed.drain(..).chain(retained.dressed.drain(..)) {
            table.write(slot, &retained.materials[slot as usize]);
        }
        let looks = game.presentation.eye().looks.borrow();
        for (entity, dressing) in looks.models.iter() {
            let Some(handle) = game
                .presentation
                .published()
                .slots()
                .handle(entity.stable())
            else {
                continue;
            };
            let Some(own) = retained.materials.get(handle.slot as usize).copied() else {
                continue;
            };
            let shown = dressing.material(own.material);
            if shown != own.material {
                table.write(handle.slot, &on_model(game, handle, own, shown));
                retained.dressed.push(handle.slot);
            }
        }
        // A model that is one thing with its lamp is as bright as the light it gives.
        for look in looks.lamps.lights.iter().filter(|look| look.glow) {
            let Some(entity) = look.entity else {
                continue;
            };
            let Some(handle) = game
                .presentation
                .published()
                .slots()
                .handle(entity.stable())
            else {
                continue;
            };
            let Some(own) = retained.materials.get(handle.slot as usize).copied() else {
                continue;
            };
            let shown = looks
                .models
                .get(entity)
                .map_or(own.material, |dressing| dressing.material(own.material));
            table.lamp(handle.slot, &on_model(game, handle, own, shown), look);
            retained.dressed.push(handle.slot);
        }
    }

    /// The lamps of the picture the game last drew, in the places the scene was prepared with.
    pub(super) fn lamps(game: crate::game::PublishedView<'_>, places: &mut [SyntheticPointLight]) {
        let looks = game.presentation.eye().looks.borrow();
        let mut lamps = looks.lamps.lights.iter().map(lamp);
        for place in places {
            *place = lamps.next().unwrap_or(SyntheticPointLight::DARK);
        }
    }

    /// Place what this picture shows elsewhere than the tick has it: all that is [`elsewhere`], the
    /// wheels of the cars, and the ground under a camera that has gone far.
    pub(super) fn rows(
        &self,
        game: crate::game::PublishedView<'_>,
        source: SourceTick,
        alpha: f32,
        rows: &mut PictureRows<'_>,
    ) {
        let Some(page) = Some(game.page())
            .filter(|page| page.id().tick == source.tick && page.timeline() == source.timeline)
        else {
            return;
        };
        let retained = &*self.retained.borrow();
        let [laid, ground] = retained.ground;
        if ground != laid && level_ground(game).is_some() {
            rows.place(ground.row());
        }
        let cuts = &retained.cuts;
        let looks = game.presentation.eye().looks.borrow();
        let showing = game.standing().dressed(alpha, &looks);
        let place = |rows: &mut PictureRows<'_>, entity: Entity| {
            let Some(shown) = game.shown_model(showing, entity) else {
                return;
            };
            let slot = shown.handle.slot;
            let held = shown.held;
            let life = life(shown.handle.generation, cuts[slot as usize], held.is_some());
            let mut drawn = [false; POOLS as usize];
            let model = retained
                .level
                .shelf()
                .cuts()
                .whole(&shown.model, retained.level.moving());
            let made =
                matches!(model.solid, Solid::Made(_)).then(|| retained.made[slot as usize].0);
            let row = |pool: u32, position: [f32; 3], basis: Basis| {
                let row = RenderRow::new(
                    self.slot(pool, slot),
                    life,
                    entity.0,
                    position.map(f64::from),
                    u64::from(slot) + 1,
                )
                .with_basis(basis);
                made.map_or(row, |mesh| row.with_mesh(mesh))
            };
            if !shown.hidden {
                for (i, part) in (0..PARTS).zip(parts(&model, shown.pose, shown.scale)) {
                    drawn[part.pool as usize] = true;
                    let canonical = self.part(part.pool, slot);
                    let eye = 1_u8 << game.presentation.eye().viewer;
                    if !shown.own_eyes {
                        rows.dress(canonical, !eye, &[]);
                        continue;
                    }
                    let mut placed = held.map_or_else(
                        || row(part.pool, part.position, part.basis),
                        |held| {
                            row(part.pool, held.point(part.position), held.basis(part.basis))
                                .with_normals(part.basis)
                                .without_shadow()
                        },
                    );
                    if let Some(base) = self.override_base {
                        placed.slot = base + slot * PARTS + i;
                        placed.mesh = Some(made.unwrap_or_else(|| mesh_of(part.pool)));
                        rows.dress(canonical, u8::MAX, &[(eye, placed)]);
                    } else {
                        rows.place(placed);
                    }
                }
            }
            // The tick's own pieces that this picture does not show.
            let own = Pose3d {
                scale: 1.0,
                ..Pose3d::default()
            };
            for part in parts(&model, own, [1.0; 3]) {
                if !drawn[part.pool as usize] {
                    rows.place(row(part.pool, [0.0; 3], [[0.0; 3]; 3]));
                }
            }
        };
        for entity in elsewhere(&looks, showing, &retained.swinging) {
            place(rows, entity);
        }
        for entity in &looks.lamps.carried {
            if let Some(handle) = game
                .presentation
                .published()
                .slots()
                .handle(entity.stable())
            {
                self.rows_of(handle.slot)
                    .for_each(|part| rows.of_carrier(part));
            }
        }
        let shelf = retained.level.shelf();
        retained.wheels.place(game, page, showing, shelf, |row| {
            rows.place(row);
        });
    }

    /// The view and light of the picture the game last drew, or those its scene starts with
    /// before the first.
    pub(super) fn frame(
        &self,
        game: crate::game::PublishedView<'_>,
        extent: [u32; 2],
    ) -> Result<SceneFrame, FrameError> {
        let state = game.state();
        let shown = game.presentation.eye().shown_scene == Some(state.stage.scene_entry);
        let start = &game.definition.views()[state.stage.scene];
        let view = game
            .presentation
            .eye()
            .view3d
            .filter(|_| shown)
            .unwrap_or_else(|| start.camera3d.unwrap_or_default().view());
        let sky = game
            .presentation
            .eye()
            .value::<Sky>()
            .filter(|_| shown)
            .unwrap_or(start.sky);
        let eye = Vec3::from_array(view.eye);
        let mut far = device_picture::FAR_M;
        if let Some(land) = state.environment.level3d.land() {
            far = far.max(land.farthest(view.eye));
        }
        if level_ground(game).is_some() {
            let mut retained = self.retained.borrow_mut();
            let eyes = game.viewers().iter().filter_map(|screen| {
                screen
                    .view3d
                    .filter(|_| screen.shown_scene == Some(state.stage.scene_entry))
                    .map(|view| view.eye)
            });
            let slab = retained.ground[1].enclosing(eyes, view.eye);
            retained.ground[1] = slab;
            far = far.max(slab.far(view.eye));
        }
        #[expect(clippy::cast_precision_loss, reason = "surface dimensions fit a float")]
        let aspect = extent[0] as f32 / extent[1].max(1) as f32;
        let seen = SyntheticView::perspective(
            view.eye,
            // As far off as the eye is from the origin, so that rounding does not turn the view.
            (eye + Vec3::from_array(view.forward()) * (1.0 + eye.length())).to_array(),
            view.up(),
            view.fov.to_radians(),
            aspect,
            view.near,
            far,
        )?
        .with_view_sheet(self.has_monitors)
        .with_history_epoch(game.presentation.eye().view3d_cuts);
        let holds = shown
            && game
                .presentation
                .eye()
                .looks
                .borrow()
                .models
                .held()
                .next()
                .is_some();
        let seen = if holds {
            seen.with_hand(crate::frame::held::REACH)
        } else {
            seen
        };
        let brighter = game.presentation.eye().with_value(
            |picture: Option<&crate::frame::menu::PictureOptions>| {
                picture.map_or(0.0, crate::frame::menu::PictureOptions::stops)
            },
        );
        let lens = game
            .presentation
            .eye()
            .value::<crate::Lens>()
            .filter(|_| shown);
        let lens = lens.unwrap_or_default();
        #[cfg(feature = "weather")]
        let shade = game.state().weather().map_or(0.0, |weather| {
            let shown = weather.shown(game.state().rules_wait());
            thrum_clouds::OpenSky::exposure_reduction(
                shown.tower,
                shown.travel,
                shown.kind,
                shown.coverage,
                view.eye,
            )
        });
        #[cfg(not(feature = "weather"))]
        let shade = 0.0;
        let exposure = game.presentation.look().exposure + brighter + lens.stops() - shade;
        let mut seen = device_picture::meter_daylight(&seen, exposure, DARKEST_EV)?
            .with_lens(lens.picture(view.bend, game.presentation.eye().seconds_f64))?;
        if lens.exposure_zones {
            seen =
                seen.with_display_overlay(thrum_render::synthetic::DisplayOverlay::ExposureZones);
        }
        // By day the sky outshines every star, and a view with none does not draw their pass.
        if sky.toward_sun()[1] < 0.0 {
            seen = seen
                .with_celestial_basis(stars(sky))?
                .with_celestial_epoch(game.presentation.eye().view3d_cuts);
        }
        self.clouds_below
            .show(&sky, game.tick(), game.definition.program().rate());
        let snow_cover = game
            .state()
            .weather()
            .map_or(0.0, |weather| weather.snow_cover_now().float());
        let dust_haze = game
            .state()
            .weather()
            .map_or(0.0, |weather| weather.dust_now().float());
        let mut air = air(sky, start.ground.as_ref(), eye.y, snow_cover, dust_haze)?;
        // A scene is prepared for a sky with weather or for one without, and takes no other.
        if self.weather {
            air = air
                .with_view_volume()
                .with_overlay_exposure_adaptation()
                .with_overlay_state(game.state().sky_cover());
            seen = seen.with_overcast_adaptation()?;
        }
        Ok(SceneFrame {
            view: self.look.dress(&seen, self.reconstruction, extent)?,
            lighting: FrameLighting::Atmosphere(self.look.light(air)?),
        })
    }
}

/// The entities that a picture shows elsewhere than its tick has them: the models a frame function
/// dressed, the player's predicted character, what a hand just let go of, all that is attached to
/// one of these or to a figure's body, and whatever swings on a turning parent.
fn elsewhere(looks: &Looks, showing: Showing<'_>, swinging: &[Entity]) -> Vec<Entity> {
    let dressed = looks.models.iter();
    let dressed = dressed
        .filter(|(_, dressing)| dressing.moves() || dressing.hides() || !dressing.own_eyes());
    let mut moved: Vec<Entity> = dressed
        .map(|(entity, _)| entity)
        .chain(looks.eased.keys().copied())
        .chain(showing.standing.predicted())
        .collect();
    let bodies = looks.sockets.keys().chain(looks.turning.keys());
    let carriers = moved.iter().chain(bodies).copied();
    moved.extend(showing.standing.carried_by(carriers));
    moved.extend(swinging);
    moved.sort_unstable();
    moved.dedup();
    moved
}

/// What draws the lens of a game that has one in some scene.
fn glass(game: crate::game::PublishedView<'_>) -> Option<crate::definition::lens::Glass> {
    game.definition
        .views()
        .iter()
        .find_map(|view| Some(view.lens?.1))
}

/// What the scene's ground is made of, where it is level to the horizon.
fn level_ground(game: crate::game::PublishedView<'_>) -> Option<Material> {
    game.definition.views()[game.state().stage.scene]
        .ground
        .as_ref()?
        .level()
}

/// The light of a sky: the Sun's by day and the Moon's, which stands opposite it, by night.
fn air(
    sky: Sky,
    ground: Option<&Ground>,
    height: f32,
    snow_cover: f32,
    dust_haze: f32,
) -> Result<AtmosphereFrame, thrum_render::error::RenderError> {
    let sun = sky.toward_sun();
    let (toward, lux, colour) = if sky.is_night() {
        let moon = if sky.moon.is_finite() {
            sky.moon.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (sun.map(|axis| -axis), MOON_LUX * moon, MOON_COLOUR)
    } else {
        (sun, device_picture::SOLAR_LUX, [1.0; 3])
    };
    // Dusty air tightens distant atmospheric visibility so far hills blend smoothly into the dust veil.
    let range = sky.visual_range() * (1.0 - 0.72 * dust_haze.clamp(0.0, 1.0));
    let frame = AtmosphereFrame::new(toward, lux, colour, height.clamp(0.0, HIGHEST_AIR), 1)?
        .with_aerosol(Aerosol::with_visual_range(range.max(1_500.0)));
    let frame = if sun[1] < 0.0 {
        frame.with_nightglow()
    } else {
        frame
    };
    let (frame, land) = match sky.below {
        Below::Land => (frame, sky.land.or(ground.map(Ground::colour))),
        Below::Air => (frame.with_open_sky(), None),
        Below::Clouds(_) => (frame.with_open_sky(), Some(CLOUD)),
    };
    match land {
        Some(land) => {
            let mut rgb = [0, 1, 2].map(|i| land.0[i].float().clamp(0.0, 1.0));
            let s = snow_cover.clamp(0.0, 1.0);
            if s > 0.0 {
                let snow_bounce = [0.64, 0.68, 0.75];
                for i in 0..3 {
                    rgb[i] = rgb[i] + (snow_bounce[i] - rgb[i]) * s;
                }
            }
            frame.with_ground_colour(rgb)
        }
        None => Ok(frame),
    }
}

/// The turn of the stars, as columns. They go round a pole 40 degrees up in the way a camera with
/// no turn faces, with the Sun's bearing, so that they wheel through a night the game plays.
fn stars(sky: Sky) -> [[f32; 3]; 3] {
    let bearing = if sky.sun_bearing.is_finite() {
        sky.sun_bearing
    } else {
        0.0
    };
    let tilt = glam::Mat3::from_rotation_x((40.0_f32 - 90.0).to_radians());
    let turn = glam::Mat3::from_rotation_y(-bearing.to_radians());
    // A catalogue's pole is its z axis, and the world's upward one is y.
    let upright = glam::Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    (tilt * turn * upright).to_cols_array_2d()
}

/// The renderer's light for a lamp of the picture.
fn lamp(look: &LightLook3d) -> SyntheticPointLight {
    let candela = look.candela();
    let [r, g, b, _] = look.color.0.map(crate::Num::float);
    SyntheticPointLight {
        position: look.at,
        radius: look.reach.clamp(0.01, MAX_LIGHT_RADIUS),
        candela: [r, g, b].map(|channel| (channel.max(0.0) * candela).min(MAX_CANDELA)),
        cone: look
            .toward
            .zip(look.cone())
            .map(|(direction, [inner, outer])| LightCone {
                direction: Vec3::from_array(direction)
                    .normalize_or(Vec3::NEG_Z)
                    .to_array(),
                inner,
                outer,
            }),
        body: look.body,
        carried: look.carried.map(|carried| CarriedLight {
            soft: carried.soft,
            hand: carried.hand,
            carrier: carried.carrier.map(|carrier| Carrier {
                foot: carrier.foot,
                radius: carrier.radius,
                height: carrier.height,
            }),
        }),
    }
}

/// A material that a screen shows on the model in a slot, laid as the world's own is.
fn on_model(
    game: crate::game::PublishedView<'_>,
    handle: thrum_core::Handle,
    own: Covered,
    material: Material,
) -> Covered {
    if material.cover.laid().is_none() || own.material.cover.laid().is_some() {
        return Covered { material, ..own };
    }
    let page = game.page();
    let read = (|| {
        let model = page.component::<Stored<Model>>(handle)?.0.clone();
        let at = page.component::<Stored<Transform3d>>(handle)?.0;
        let stands = Stands::Free { seed: 0 };
        Some(Covered::with(
            material,
            &model,
            [at.scale.float(); 3],
            stands,
        ))
    })();
    read.unwrap_or(own)
}

/// The row of a model that is one thing with its lamp: its surface gives the lamp's light evenly,
/// but never so bright that its colour is lost.
fn lamp_record(
    covered: &Covered,
    look: &LightLook3d,
    light: f32,
    pictures: &mut Shown,
) -> MaterialRecord {
    let material = covered.material;
    let [r, g, b, _] = material.color.0.map(crate::Num::float);
    // A convex body shows a quarter of its surface, taken over every side it is seen from.
    let face = look.surface / 4.0;
    let shine = (look.candela() / face.max(1e-4)).min(MOST_SHINE.max(GLOW * light));
    let dark = Covered {
        material: Material {
            glow: crate::Num::ZERO,
            ..material
        },
        ..*covered
    };
    let mut row = dark.record(light, pictures);
    row.emissive_cutoff[..3].copy_from_slice(&[r * shine, g * shine, b * shine]);
    row.flags[0] |= MaterialRecord::LAMP;
    row
}

/// A row's generation in the renderer: a new one for each entity in the slot, for each cut and for
/// the time it is in the player's hand, so that neither blending nor motion runs across a jump.
fn life(generation: u64, cuts: u32, held: bool) -> u64 {
    // An odd multiplier keeps a slot's lives apart for four thousand million cuts.
    let cut = generation ^ u64::from(cuts).wrapping_mul(0x9e37_79b9);
    (cut ^ if held { 0x4a7d_51c3 } else { 0 }).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestGame;

    /// No pictures, for shapes that show none.
    fn nothing() -> Shown {
        Shown::new(None, None)
    }

    fn pose(at: Transform3d) -> Pose3d {
        Pose3d::sample(at, None, 1.0, false, false)
    }

    /// The lowest and highest points of the pieces of an upright model.
    fn span(model: &Model) -> [f32; 2] {
        parts(model, pose(Transform3d::at(0, 2, 0)), [1.0; 3]).fold(
            [f32::MAX, f32::MIN],
            |[low, high], part| {
                let (y, up) = (part.position[1], part.basis[1][1]);
                // A dome is the half of its unit that its upright axis points at.
                let ends = if part.pool == Mesh::Dome as u32 || part.pool == FAR_DOME {
                    [0.0, up / 2.0]
                } else {
                    [-up / 2.0, up / 2.0]
                };
                ends.iter().fold([low, high], |[low, high], end| {
                    [low.min(y + end), high.max(y + end)]
                })
            },
        )
    }

    #[test]
    fn a_model_is_as_tall_as_it_says_about_its_centre_or_on_its_foot() {
        for model in [
            Model::cuboid(1, 3, 1),
            Model::cylinder(0.5, 3),
            Model::cone(0.5, 3),
            Model::capsule(0.5, 3),
            Model::sphere(1.5),
        ] {
            let near = |got: [f32; 2], want: [f32; 2]| {
                assert!(
                    got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5),
                    "{model:?}: {got:?}"
                );
            };
            near(span(&model), [0.5, 3.5]);
            near(span(&model.clone().standing()), [2.0, 5.0]);
        }
        // Every piece of a capsule is as deep as its size says.
        let flat = Model::capsule(0.5, 3).size(1, 3, 0.2);
        for part in parts(&flat, pose(Transform3d::ORIGIN), [1.0; 3]) {
            assert!((part.basis[2][2].abs() - 0.2).abs() < 1e-5, "{part:?}");
        }
        // Shorter than its own ends, a capsule is a ball.
        assert!((span(&Model::capsule(1, 0.5))[1] - 3.0).abs() < 1e-5);
        assert_eq!(
            parts(&Model::cuboid(1, 0, 1), pose(Transform3d::ORIGIN), [1.0; 3]).count(),
            0
        );
    }

    /// The player is the first of hundreds who move. More of them than are followed go in the grass
    /// farther off, and as many fly over it.
    #[test]
    fn grass_parts_round_whoever_is_nearest_however_many_move() -> crate::Result {
        use crate::prelude::*;

        #[derive(Component)]
        struct Goes;

        fn go(mut all: Query<'_, &mut Transform3d, With<Goes>>, tick: Tick) {
            for at in &mut all {
                at.position.z -= tick.dt() * 3;
            }
        }

        let field = |scene: &mut Scene| {
            scene.ground(Terrain::shaped(256, 1, |_, _| Num::ZERO).material(SoilAsset::GRASS));
            scene.camera(Camera3d::looking_at([0.0, 2.0, 9.0], [0.0, 1.0, 0.0]));
            scene.rules(go);
        };
        let mut game = Game::new("Drove").component::<Goes>().scene(field).test()?;
        let man = Model::capsule(0.35, 1.8).standing();
        game.spawn((Transform3d::ORIGIN, man.clone(), Goes))?;
        for number in 0..90 {
            let at = |up: i32, z: i32| Transform3d::at(number - 45, up, z);
            game.spawn((at(0, -40), Model::cuboid(1, 1, 2).standing(), Goes))?;
            game.spawn((at(6, 0), Model::cuboid(1, 1, 1), Goes))?;
        }
        // Somebody who waits, and has not moved since the scene began.
        game.spawn((Transform3d::at(2, 0, 4), man))?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let lands = Lands::of(game.render_setup(), None);
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (lands, nothing()),
        );
        let rows = (capacity * POOLS + 1) as usize;
        let mut rows = RenderExtractor::new(rows, rows);
        let mut parted = Vec::new();
        for _ in 0..90 {
            game.step()?;
            solids.extract(
                &mut rows,
                &game.session.world().latest().unwrap(),
                game.published_view(),
            );
            game.screen().picture(true)?;
            let mut retained = solids.retained.borrow_mut();
            let source = retained.source.unwrap();
            let lands = retained.lands.as_mut().unwrap();
            parted = lands.parted(game.published_view(), source, 1.0);
        }
        // Four metres and a half of the player's own way, back to where the grass has risen again.
        let own = parted.iter().filter(|walker| walker.to[0].abs() < 0.1);
        let back = own.clone().map(|walker| walker.from[1]);
        let (first, last) = back.fold((f32::MIN, f32::MAX), |(first, last), z| {
            (first.max(z), last.min(z))
        });
        assert!(own.count() >= 7 && first - last > 3.5, "{first} to {last}");
        assert!(parted.iter().all(|walker| walker.height < 1.0));
        let waits =
            |walker: &thrum_land_gpu::Walker| (walker.to[0] - 2.0).hypot(walker.to[1] - 4.0) < 0.01;
        assert!(parted.iter().any(waits));
        assert!(parted.len() > 40, "{} of the drove", parted.len());
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[test]
    fn the_asset_pass_binds_columns_once_and_skips_an_absent_car_column() -> crate::Result {
        use super::super::props;
        use crate::{
            game::assets::{CatalogModel, Models},
            prelude::*,
        };
        const CART: ModelAsset = ModelAsset::new("cart", [0.0, 1.0, 0.0], [2.0, 2.0, 4.0]);
        let models = Models::from(vec![CatalogModel::new(
            "cart".into(),
            [0.0, 1.0, 0.0],
            [2.0, 2.0, 4.0],
            Vec::new(),
        )]);
        let props = props::Props::new(&models, Some(props::LINK)).unwrap();
        let mut work = Vec::new();
        for count in [2, 1024] {
            let mut game = Game::new("Carts")
                .max_entities(1024)
                .scene(|scene: &mut Scene| {
                    scene.camera(Camera3d::default());
                })
                .test()?;
            for i in 0..count {
                game.spawn((Transform3d::at(i, 0, 0), Model::new(CART)))?;
            }
            game.step()?;
            let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
            let solids = Solids::of(
                game.render_setup(),
                capacity,
                Reconstruction::Off,
                1 << 27,
                (None, nothing()),
            );
            let view = game.published_view();
            let page = view.page();
            let source = SourceTick {
                epoch: page.id().epoch.0,
                tick: page.id().tick,
                timeline: page.timeline(),
            };
            let before = page.columns_resolved();
            let shown = props.show((&models, None), &solids, view, source, 1.0);
            assert_eq!(shown.into_iter().collect::<Vec<_>>(), [0]);
            work.push(page.columns_resolved() - before);
            let cars = page.bind::<Stored<Car>>();
            assert_eq!(cars.visit(|_, _, _| panic!("the scene has no cars")), 0);
        }
        println!("asset and wheel column resolutions for 2 and 1024 models {work:?}");
        assert_eq!(work[0], work[1]);
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[test]
    fn only_a_current_meadow_needs_the_standing_models_again() -> crate::Result {
        use crate::prelude::*;

        fn field(soil: Option<SoilAsset>) -> Result<TestGame> {
            Game::new("Ground")
                .scene(move |scene: &mut Scene| {
                    if let Some(soil) = soil {
                        scene.ground(Terrain::shaped(64, 1, |_, _| Num::ZERO).material(soil));
                    }
                    scene.camera(Camera3d::default());
                })
                .test()
        }

        // Any scene can have prepared the shared terrain host.
        let meadow = field(Some(SoilAsset::GRASS))?;
        for soil in [None, Some(SoilAsset::SAND), Some(SoilAsset::GRASS)] {
            let mut game = field(soil)?;
            for i in 0..64 {
                game.spawn((Transform3d::at(i, 0, 0), Model::cuboid(1, 1, 1)))?;
            }
            let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
            let lands = Lands::of(meadow.render_setup(), None).unwrap();
            let solids = Solids::of(
                game.render_setup(),
                capacity,
                Reconstruction::Off,
                1 << 27,
                (Some(lands), nothing()),
            );
            let rows = (capacity * POOLS + 1) as usize;
            let mut into = RenderExtractor::new(rows, rows);
            for _ in 0..3 {
                game.step()?;
                solids.extract(
                    &mut into,
                    &game.session.world().latest().unwrap(),
                    game.published_view(),
                );
            }
            let before = solids.retained.borrow().complete_walks;
            game.step()?;
            solids.extract(
                &mut into,
                &game.session.world().latest().unwrap(),
                game.published_view(),
            );
            assert_eq!(
                solids.retained.borrow().complete_walks - before,
                usize::from(soil == Some(SoilAsset::GRASS)),
                "{soil:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn changing_just_the_moving_rows_gives_the_same_picture_as_visiting_every_model()
    -> crate::Result {
        use crate::prelude::*;

        #[derive(Component)]
        struct Moving;

        fn change(
            mut moving: Query<'_, (Entity, &mut Transform3d, &mut Model), With<Moving>>,
            mut entities: Entities<'_>,
            tick: Tick,
        ) {
            let now = |at| tick.number() == Tick::test(at).number();
            for (entity, pose, model) in &mut moving {
                if now(2) || now(3) {
                    pose.position.x += num(1.0);
                    pose.turn_y(Angle::degrees(15));
                }
                if now(5) {
                    *model = Model::capsule(0.5, 3.0);
                }
                if now(6) {
                    *model = Model::sphere(0.5);
                }
                if now(8) {
                    entities.despawn(entity);
                }
            }
            if now(9) {
                entities.spawn((Transform3d::at(0, 3, 0), Model::cuboid(1, 1, 1)));
            }
        }

        let mut game = Game::new("Rows")
            .component::<Moving>()
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.rules(change);
            })
            .test()?;
        game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1), Moving))?;
        for i in 1..=30 {
            game.spawn((Transform3d::at(i, 0, 3), Model::cuboid(1, 2, 1)))?;
        }
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = || {
            Solids::of(
                game.render_setup(),
                capacity,
                Reconstruction::Off,
                1 << 27,
                (None, nothing()),
            )
        };
        let (sparse, full) = (solids(), solids());
        let rows = (capacity * POOLS + 1) as usize;
        let (mut a, mut b) = (
            RenderExtractor::new(rows, rows),
            RenderExtractor::new(rows, rows),
        );
        let mut reordered = false;
        for ticks in [1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1] {
            game.step_ticks(ticks)?;
            let page = game.session.world().latest().unwrap();
            // Ask the other extractor for its complete walk, preserving the previous frame.
            full.retained.borrow_mut().tree_stamp = game
                .session
                .world()
                .state()
                .hierarchy
                .tree
                .stamp()
                .wrapping_add(1);
            assert_eq!(
                sparse.extract(&mut a, &page, game.published_view()),
                full.extract(&mut b, &page, game.published_view())
            );
            let (left, right) = (a.frame(), b.frame());
            // A patch retires a piece in place, so its physical order can differ from a fresh walk.
            reordered |= left.slots() != right.slots();
            assert_eq!(left.len(), right.len());
            for (i, &slot) in left.slots().iter().enumerate() {
                let j = right.slots().iter().position(|&s| s == slot).unwrap();
                assert_eq!(left.ids()[i], right.ids()[j]);
                assert_eq!(
                    left.generation_at_slot(slot as usize),
                    right.generation_at_slot(slot as usize)
                );
                assert_eq!(left.current()[i], right.current()[j]);
                assert_eq!(left.previous()[i], right.previous()[j]);
                assert_eq!(left.basis()[i], right.basis()[j]);
                assert_eq!(left.previous_basis()[i], right.previous_basis()[j]);
                assert_eq!(left.history_valid()[i], right.history_valid()[j]);
                assert_eq!(left.meshes()[i], right.meshes()[j]);
                assert_eq!(left.visuals()[i], right.visuals()[j]);
            }
        }
        assert!(
            reordered,
            "exercise removal and insertion in the retained rows"
        );
        Ok(())
    }

    /// The row of an attached model stands where the rules have it, and jumps with its parent.
    #[test]
    fn a_part_has_its_row_on_its_parent() -> crate::Result {
        use crate::prelude::*;

        #[derive(Component)]
        struct Hull;

        #[derive(Resource, Default)]
        struct Go(bool);

        fn jump(mut hulls: Query<'_, &mut Transform3d, With<Hull>>, mut go: ResMut<'_, Go>) {
            for hull in &mut hulls {
                if std::mem::take(&mut go.0) {
                    hull.teleport(vec3(90, 0, 0));
                }
            }
        }

        let mut game = Game::new("Yard")
            .component::<Hull>()
            .resource(Go::default())
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.rules(jump);
            })
            .test()?;
        let hull = game.spawn((Transform3d::at(10, 0, 0), Model::cuboid(2, 1, 4), Hull))?;
        let turret = game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1)))?;
        game.run(move |mut entities: Entities<'_>| {
            let mount = Transform3d::at(0, 1, 0);
            entities.attach(turret).to(hull).keep_local(mount);
        })?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, nothing()),
        );
        let rows = (capacity * POOLS + 1) as usize;
        let mut rows = RenderExtractor::new(rows, rows);
        let mut row = |game: &TestGame| {
            solids.extract(
                &mut rows,
                &game.session.world().latest().unwrap(),
                game.published_view(),
            );
            let frame = rows.frame();
            let row = frame.ids().iter().position(|id| *id == turret.0).unwrap();
            let life = frame.generation_at_slot(frame.slots()[row] as usize);
            (frame.current()[row], frame.previous()[row], life)
        };
        game.step()?;
        let (at, _, life) = row(&game);
        assert_eq!(at, [10.0, 1.0, 0.0]);
        game.step()?;
        assert_eq!(row(&game), ([10.0, 1.0, 0.0], [10.0, 1.0, 0.0], life));
        game.run(|mut go: ResMut<'_, Go>| go.0 = true)?;
        // It jumps in a tick that no picture shows alone.
        game.step_ticks(2)?;
        let (at, from, new) = row(&game);
        assert_eq!((at, from), ([90.0, 1.0, 0.0], [90.0, 1.0, 0.0]));
        assert_ne!(new, life, "the renderer sees no motion over a jump");
        Ok(())
    }

    /// Rows blend from the tick before to the last one, however many ticks a picture skipped.
    #[test]
    fn a_row_comes_from_the_tick_before_the_last_one() -> crate::Result {
        use crate::prelude::*;

        #[derive(Component)]
        struct Runner;

        fn run(mut runners: Query<'_, &mut Transform3d, With<Runner>>) {
            for at in &mut runners {
                at.position.x += num(1.0);
                at.rotation = at.rotation * Rot3::about_y(Angle::degrees(90));
            }
        }

        let mut game = Game::new("Track")
            .component::<Runner>()
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.rules(run);
            })
            .test()?;
        let cube = || Model::cuboid(1, 1, 1);
        let runner = game.spawn((Transform3d::ORIGIN, cube(), Runner))?;
        let flag = game.run(move |mut entities: Entities<'_>| {
            let flag = entities.spawn((Transform3d::ORIGIN, cube()));
            let ahead = Transform3d::at(0, 0, -2);
            entities.attach(flag).to(runner).keep_local(ahead);
            flag
        })?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, nothing()),
        );
        let rows = (capacity * POOLS + 1) as usize;
        let mut rows = RenderExtractor::new(rows, rows);
        for ticks in [1, 1, 2, 3, 1] {
            game.step_ticks(ticks)?;
            let page = game.session.world().latest().unwrap();
            let stands = |entity: Entity, alpha| {
                let handle = game
                    .session
                    .world()
                    .runtime()
                    .handle(entity.stable())
                    .unwrap();
                let showing = game.standing(&page).showing(alpha, None);
                let stood = showing.place::<Transform3d>(handle, entity).unwrap();
                stood.pose.position
            };
            solids.extract(&mut rows, &page, game.published_view());
            let frame = rows.frame();
            for entity in [runner, flag] {
                let row = frame.ids().iter().position(|id| *id == entity.0).unwrap();
                let drawn = [frame.previous()[row], frame.current()[row]];
                let stood = [0.0, 1.0].map(|alpha| stands(entity, alpha));
                for (drawn, stood) in drawn.iter().zip(stood) {
                    let near = drawn.iter().zip(stood).all(|(a, b)| (a - b).abs() < 1e-3);
                    assert!(near, "after {ticks} ticks: {drawn:?}, not {stood:?}");
                }
            }
            let [from, to] = [0.0, 1.0].map(|alpha| stands(runner, alpha)[0]);
            assert!(
                (to - from - 1.0).abs() < 1e-3,
                "one tick apart: {from} {to}"
            );
            assert_eq!(solids.retained.borrow().swinging, [flag]);
        }
        Ok(())
    }

    /// The rows of a tick have a thing where the rules have it, so each picture places what a drawn
    /// hand holds, what is on its way out of one and what a figure that is still turning wears.
    #[test]
    fn a_picture_places_what_a_figure_holds() -> crate::Result {
        use crate::{frame::standing::Carried, prelude::*};

        let mut game = Game::new("Hand")
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
            })
            .test()?;
        let mut cube = || game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1)));
        let [person, hand, torch, flame, hat, thrown, crate_] = [
            cube()?,
            cube()?,
            cube()?,
            cube()?,
            cube()?,
            cube()?,
            cube()?,
        ];
        game.run(move |mut entities: Entities<'_>| {
            let parts = [(hand, person), (hat, person), (torch, hand), (flame, torch)];
            for (part, whole) in parts {
                entities
                    .attach(part)
                    .to(whole)
                    .keep_local(Transform3d::ORIGIN);
            }
        })?;
        game.step()?;
        let page = game.session.world().latest().unwrap();
        let placed = |looks: &Looks| {
            let showing = game.standing(&page).showing(0.5, Some(looks));
            elsewhere(looks, showing, &[])
        };
        let sorted = |mut of: Vec<Entity>| {
            of.sort_unstable();
            of
        };
        let at = Carried {
            at: glam::Vec3::Y,
            turn: glam::Quat::IDENTITY,
        };
        let mut looks = Looks::default();
        assert_eq!(placed(&looks), []);
        looks.sockets.insert(hand, at);
        assert_eq!(placed(&looks), sorted(vec![torch, flame]));
        looks.eased.insert(thrown, at);
        assert_eq!(placed(&looks), sorted(vec![torch, flame, thrown]));
        looks.turning.insert(person, 0.3);
        assert_eq!(
            placed(&looks),
            sorted(vec![hand, hat, torch, flame, thrown])
        );
        assert!(!placed(&looks).contains(&crate_));
        Ok(())
    }

    /// A row starts where the last tick's row ended, in the tick a thing is let go, taken up or
    /// changes places with its parent too, and all that hangs on nothing settles.
    #[test]
    fn a_row_goes_on_from_the_last_one_when_what_it_hangs_from_changes() -> crate::Result {
        use crate::prelude::*;

        /// The cart and its load.
        #[derive(Resource, Default)]
        struct Pair(Option<Entity>, Option<Entity>);

        #[expect(clippy::needless_pass_by_value, reason = "rules take what they read")]
        fn haul(
            pair: Res<'_, Pair>,
            mut poses: Query<'_, &mut Transform3d>,
            mut entities: Entities<'_>,
            tick: Tick,
        ) {
            let Pair(Some(cart), Some(load)) = *pair else {
                return;
            };
            let now = |at| tick.number() == Tick::test(at).number();
            if tick.number() < Tick::test(9).number() {
                let at = poses.get_mut(cart).expect("a cart");
                at.position.x += num(1.0);
                at.turn_y(Angle::degrees(40));
            }
            if now(2) {
                entities.attach(load).to(cart).keep_world();
            }
            if now(4) {
                // Each hangs on the other in turn, and nothing between.
                entities.detach(load).keep_world();
                entities.attach(cart).to(load).keep_world();
            }
            if now(6) {
                entities.detach(cart).keep_world();
                entities.attach(load).to(cart).keep_world();
            }
            if now(8) {
                entities.detach(load).keep_world();
            }
        }

        let mut game = Game::new("Yard")
            .resource(Pair::default())
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.rules(haul);
            })
            .test()?;
        let cube = || Model::cuboid(1, 1, 1);
        let cart = game.spawn((Transform3d::ORIGIN, cube()))?;
        let load = game.spawn((Transform3d::at(0, 1, -2), cube()))?;
        game.set_resource(Pair(Some(cart), Some(load)))?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, nothing()),
        );
        let rows = (capacity * POOLS + 1) as usize;
        let mut rows = RenderExtractor::new(rows, rows);
        let mut last = [None; 2];
        for tick in 1..=10 {
            game.step()?;
            solids.extract(
                &mut rows,
                &game.session.world().latest().unwrap(),
                game.published_view(),
            );
            let frame = rows.frame();
            for (entity, last) in [cart, load].into_iter().zip(&mut last) {
                let row = frame.ids().iter().position(|id| *id == entity.0).unwrap();
                let (from, at) = (frame.previous()[row], frame.current()[row]);
                let ended: [f32; 3] = last.replace(at).unwrap_or(from);
                let near = from.iter().zip(ended).all(|(a, b)| (a - b).abs() < 1e-3);
                assert!(near, "tick {tick}: {entity:?} from {from:?}, not {ended:?}");
                assert!(
                    tick < 10 || at.map(f32::to_bits) == from.map(f32::to_bits),
                    "{entity:?} slides: {from:?} {at:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn a_single_stable_slab_reaches_every_player_horizon() {
        let players = [
            [-79_000.0, 4.0, 1.0],
            [95_000.0, 1.0, -2.0],
            [-250.0, 90.0, 4.0],
        ];
        let slab = Slab::FIRST.enclosing(players.into_iter(), players[0]);
        for [x, y, z] in players {
            let needed = Slab::needed(y);
            for (p, c) in [x, z].into_iter().zip(slab.centre) {
                assert!((p - c).abs() + needed <= slab.half_width);
            }
        }
        assert_eq!(slab.enclosing(players.into_iter().rev(), players[1]), slab);
    }

    #[test]
    fn the_ground_reaches_the_horizon_and_goes_with_a_far_camera() {
        let mut slab = Slab::FIRST;
        // A walk, a hill, a mountain, an airliner and the edge of space.
        for (height, clear) in [
            (0.0, 1.0),
            (1.7, 8.0),
            (30.0, 7.9),
            (300.0, 3.0),
            (2_000.0, 2.0),
            (11_000.0, 2.0),
            (70_000.0, 1.0),
        ] {
            slab = slab.under([0.0, height, 0.0]);
            let up = f64::from(height.min(HIGHEST_AIR));
            let radius = f64::from(EARTH_RADIUS);
            let dip = (radius / (radius + up)).acos();
            let edge = f64::from(height).atan2(f64::from(slab.half_width));
            assert!(edge * clear <= dip, "{height} m up: {edge} under {dip}");
            assert!(slab.far([0.0, height, 0.0]) >= slab.half_width * 1.42);
        }
        // Higher yet it is as wide as a row can be.
        slab = slab.under([0.0, 1e6, 0.0]);
        assert_eq!(slab.half_width.to_bits(), Slab::WIDEST.to_bits());
        // Back down it is a small slab again, laid anew once and then left alone.
        let low = slab.under([0.0, 2.0, 0.0]);
        assert!(low.half_width <= 2.0 * Slab::FIRST.half_width, "{low:?}");
        assert_eq!(low.laid, slab.laid + 1);
        assert_eq!(low.under([7_900.0, 2.0, 0.0]), low);
        // A run in a straight line never comes near an edge.
        let mut slab = low;
        for x in 0..2_000 {
            let eye = [x as f32 * 500.0, 2.0, 0.0];
            slab = slab.under(eye);
            assert!((eye[0] - slab.centre[0]).abs() <= slab.half_width / 4.0);
        }
        assert!(slab.laid < 600, "{slab:?}");
    }

    #[test]
    fn a_cut_starts_a_new_life_and_none_is_empty() {
        assert_ne!(life(3, 0, false), life(3, 1, false));
        assert_ne!(life(3, 1, false), life(4, 1, false));
        assert_ne!(life(3, 1, false), life(3, 1, true));
        assert_ne!(life(0, 0, false), 0);
    }

    #[test]
    fn a_glow_outshines_a_white_surface_at_noon_and_at_night() {
        let glow = Material::glowing(crate::Color::WHITE);
        for height in [60.0, 5.0, -10.0] {
            let sky = Sky::clear().sun(height, 0.0);
            let white = sky.daylight() / std::f32::consts::PI;
            let shine = Covered::from(glow)
                .record(white_in(sky), &mut nothing())
                .emissive_cutoff[0];
            assert!(
                shine > white && shine < white * 1.5,
                "{height}: {shine} over {white}"
            );
        }
        assert_eq!(
            Covered::from(Material::matte(crate::Color::WHITE))
                .record(9e4, &mut nothing())
                .emissive_cutoff,
            [0.0; 4]
        );
    }

    #[test]
    fn a_lamp_gives_its_lumens_and_its_model_shines_as_bright() {
        let bulb = LightLook3d {
            entity: Some(Entity(1)),
            at: [0.0; 3],
            color: crate::Color::WHITE,
            lumens: 800.0,
            reach: 6.0,
            toward: None,
            angle: std::f32::consts::TAU,
            body: [[0.1, 0.0, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.1]],
            surface: std::f32::consts::PI * 0.04,
            carried: None,
            glow: true,
            made: crate::ids::location::Made::default(),
        };
        let round = lamp(&bulb);
        assert!((round.candela[0] - 63.66).abs() < 0.1, "{round:?}");
        assert!(round.cone.is_none());
        let spot = lamp(&LightLook3d {
            toward: Some([0.0, -1.0, 0.0]),
            angle: 0.5,
            ..bulb
        });
        assert!(spot.candela[0] > round.candela[0] * 20.0, "{spot:?}");
        let glow = Material::glowing(crate::Color::WHITE);
        let shine = |lumens| {
            lamp_record(
                &glow.into(),
                &LightLook3d { lumens, ..bulb },
                0.0,
                &mut nothing(),
            )
            .emissive_cutoff[0]
        };
        assert!((shine(8.0) - 20.26).abs() < 0.1, "{}", shine(8.0));
        assert!(shine(0.0) < f32::EPSILON, "a lamp that is out is dark");
        assert!(shine(1e6) <= MOST_SHINE);
    }

    #[test]
    fn the_stars_keep_their_order_and_the_faint_ones_gain_most() {
        let mut order: Vec<_> = (0..HARVARD_1908.len()).collect();
        order.sort_by(|a, b| HARVARD_1908[*a][3].total_cmp(&HARVARD_1908[*b][3]));
        assert!(order.is_sorted_by(|a, b| STARS[*a][3] <= STARS[*b][3]));
        let (faintest, brightest) = (order[0], order[order.len() - 1]);
        let gain = |star: usize| STARS[star][3] / HARVARD_1908[star][3];
        assert!(gain(faintest) > gain(brightest) && gain(brightest) > 10.0);
        assert!(STARS[brightest][3] < 1e-3, "within what the renderer takes");
    }

    #[test]
    fn the_night_glows_and_any_sky_is_drawn() {
        let light = |sky| {
            air(sky, None, 0.0, 0.0, 0.0)
                .expect("a valid sky")
                .nightglow_active()
        };
        assert!(!light(Sky::clear()));
        assert!(light(Sky::night()));
        let odd = Sky {
            haze: f32::NAN,
            moon: -4.0,
            land: Some(crate::Color::rgb(9.0, -1.0, 0.5)),
            ..Sky::night().sun(f32::INFINITY, f32::NAN)
        };
        assert!(!light(odd));
    }
}
