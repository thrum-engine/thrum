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
    abi::{InstanceRecord, MaterialRecord},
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
    assets::AssetReader,
    cloud_sea::CloudSea,
    lands::Lands,
    level_models::{LevelModels, Soils},
    made::{For, Near},
    meshes::Mesh,
    pieces::{Layout, PARTS, POOLS, life, mesh_of, parts},
    shades::Surfaces,
    surfaces::{Covered, GLOW, Shown, Stands, white_in},
    wheels::Wheels,
};

/// Rows a world slot owns: one for each mesh, and a second dome for a capsule's other end.
mod extract;
mod monitors;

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
    layout: Layout,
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
#[derive(Clone, Copy)]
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

/// The entity layout is fixed. Keep just the level and wheel ranges
/// that could change owners before this question is answered.
#[cfg(feature = "dev")]
pub(super) struct Owners {
    layout: Layout,
    ranges: Vec<(std::ops::Range<u32>, Owner)>,
}

#[cfg(feature = "dev")]
impl Owners {
    pub(super) fn owner(&self, row: u32) -> Option<Owner> {
        let Some(place) = row.checked_sub(1) else {
            return Some(Owner::Ground);
        };
        if let Some(base) = self.layout.override_base
            && row >= base
        {
            let slot = (row - base) / PARTS;
            return (slot < self.layout.capacity).then_some(Owner::Slot(slot));
        }
        if place < self.layout.capacity * POOLS {
            return Some(Owner::Slot(place % self.layout.capacity));
        }
        self.ranges
            .iter()
            .find_map(|(rows, owner)| rows.contains(&row).then_some(*owner))
    }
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

impl Solids {
    pub(super) fn new(
        setup: crate::game::host::handle::RenderSetup<'_>,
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
        setup: crate::game::host::handle::RenderSetup<'_>,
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
    pub(super) fn holds_levels_of(
        &self,
        setup: crate::game::host::handle::RenderSetup<'_>,
    ) -> bool {
        let game = setup.view;
        let retained = self.retained.borrow();
        self.layout.override_base.is_some()
            == game
                .definition
                .views()
                .iter()
                .any(|view| view.split.per_player)
            && retained.level.places() == LevelModels::places_in(game)
            && retained.wheels.room() == Wheels::cars_in(setup.cars, self.layout.capacity)
    }

    /// Whether these hills, or none, are what another build of the game needs.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn holds_lands_of(
        &self,
        game: crate::game::screen::published::PublishedView<'_>,
    ) -> bool {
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
        game: crate::game::screen::published::PublishedView<'_>,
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
    pub(super) fn draws(&self, game: crate::game::screen::published::PublishedView<'_>) -> bool {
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
        setup: crate::game::host::handle::RenderSetup<'_>,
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
            layout: Layout {
                capacity,
                override_base,
            },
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

    pub(super) const fn layout(&self) -> Layout {
        self.layout
    }

    /// Committed cuts distinguish a model from its previous occupant.
    pub(super) fn cuts(&self) -> std::cell::Ref<'_, [u32]> {
        std::cell::Ref::map(self.retained.borrow(), |retained| retained.cuts.as_slice())
    }

    /// The most entities the game holds.
    pub(super) const fn limit(&self) -> u32 {
        self.layout.capacity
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

    /// Preserve the mapping used to draw this pane.
    #[cfg(feature = "dev")]
    pub(super) fn owners(&self) -> Owners {
        let retained = self.retained.borrow();
        let pieces = retained
            .level
            .owners()
            .map(|(rows, piece)| (rows, Owner::Piece(piece)));
        let cars = retained
            .wheels
            .owners()
            .map(|(rows, car)| (rows, Owner::Wheel(car)));
        Owners {
            layout: self.layout,
            ranges: pieces.chain(cars).collect(),
        }
    }

    /// The rows of what stands still: the level ground, and the level's pieces.
    pub(super) fn standing(&self) -> [std::ops::Range<u32>; 2] {
        let pieces = 1 + self.layout.capacity * POOLS;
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
        let entities = self.layout.capacity * POOLS + 1;
        let rows = entities + retained.level.rows() + retained.wheels.rows();
        let mut scene = SyntheticScene::grid(1)?;
        scene.override_base = self.layout.override_base;
        let rows = if self.layout.override_base.is_some() {
            rows.checked_add(self.layout.capacity.saturating_mul(PARTS))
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
                    let pool = slot.saturating_sub(1) / self.layout.capacity.max(1);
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
        game: crate::game::screen::published::PublishedView<'_>,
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
        for (entity, dressing) in looks.poses.models.iter() {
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
                .poses
                .models
                .get(entity)
                .map_or(own.material, |dressing| dressing.material(own.material));
            table.lamp(handle.slot, &on_model(game, handle, own, shown), look);
            retained.dressed.push(handle.slot);
        }
    }

    /// The lamps of the picture the game last drew, in the places the scene was prepared with.
    pub(super) fn lamps(
        game: crate::game::screen::published::PublishedView<'_>,
        places: &mut [SyntheticPointLight],
    ) {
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
        game: crate::game::screen::published::PublishedView<'_>,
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
        let showing = game.standing().dressed(alpha, &looks.poses);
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
                    self.layout.slot(pool, slot),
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
                    let canonical = self.layout.part(part.pool, slot);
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
                    if let Some(base) = self.layout.override_base {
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
                self.layout
                    .rows_of(handle.slot)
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
        game: crate::game::screen::published::PublishedView<'_>,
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
                .poses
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
    let dressed = looks.poses.models.iter();
    let dressed = dressed
        .filter(|(_, dressing)| dressing.moves() || dressing.hides() || !dressing.own_eyes());
    let mut moved: Vec<Entity> = dressed
        .map(|(entity, _)| entity)
        .chain(looks.poses.eased.keys().copied())
        .chain(showing.standing.predicted())
        .collect();
    let bodies = looks.poses.sockets.keys().chain(looks.poses.turning.keys());
    let carriers = moved.iter().chain(bodies).copied();
    moved.extend(showing.standing.carried_by(carriers));
    moved.extend(swinging);
    moved.sort_unstable();
    moved.dedup();
    moved
}

/// What draws the lens of a game that has one in some scene.
fn glass(
    game: crate::game::screen::published::PublishedView<'_>,
) -> Option<crate::definition::lens::Glass> {
    game.definition
        .views()
        .iter()
        .find_map(|view| Some(view.lens?.1))
}

/// What the scene's ground is made of, where it is level to the horizon.
fn level_ground(game: crate::game::screen::published::PublishedView<'_>) -> Option<Material> {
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
    game: crate::game::screen::published::PublishedView<'_>,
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

#[cfg(test)]
mod tests;
