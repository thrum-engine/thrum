//! Assemble the author's rule declarations and frame callbacks together.
pub(crate) mod check;
pub(crate) mod definition;
#[cfg(test)]
mod phase_tests;
#[cfg(test)]
mod step_tests;

use crate::{
    Error, PhaseType, Resource, Result, SceneType, Seconds,
    data::value::ValueRef,
    definition::scene::SceneNames,
    execution::{
        ReadFunction, Rule, Rules, Scheduling,
        callbacks::Duration,
        scene::{Expiry, Plan, phase_index, players::PlayerLine},
    },
    names::registered,
    rule::RuleShape,
};
use definition::Definition;
use std::{any::TypeId, marker::PhantomData, sync::Arc};

macro_rules! example {
    ($description:literal, $($code:literal),+ $(,)?) => {
        concat!($description, "\n\n```\n# use thrum::prelude::*;\n",
                $($code, "\n",)+ "```\n")
    };
}

macro_rules! scene_example {
    ($description:literal, $($code:literal),+ $(,)?) => {
        example!($description,
            "# #[derive(Phase)] enum Stage { Play, Overtime }",
            "# let mut scene = Scene::<()>::default();",
            $($code),+)
    };
}

use crate::definition::shader::ShaderAsset;

/// The camera `Scene::camera` takes: a `Camera2d` for a 2D scene or a `Camera3d` for a 3D one.
///
/// ```
/// use thrum::prelude::*;
/// fn stage(scene: &mut Scene, camera: impl Into<thrum::SceneCamera>) { scene.camera(camera); }
/// fn table(scene: &mut Scene) { stage(scene, Camera2d::fit_height(14.0)); }
/// fn valley(scene: &mut Scene) { stage(scene, Camera3d::orbiting_my_character()); }
/// ```
#[derive(Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "a scene makes one, once, and a 3D camera holds its kicks"
)]
pub enum SceneCamera {
    /// A camera on the 2D world.
    ///
    /// ```
    /// let _: thrum::SceneCamera = thrum::Camera2d::fit_height(14.0).into();
    /// ```
    Flat(crate::Camera2d),
    /// A camera in the 3D world.
    ///
    /// ```
    /// let _: thrum::SceneCamera = thrum::Camera3d::default().into();
    /// ```
    Deep(crate::Camera3d),
}

impl From<crate::Camera2d> for SceneCamera {
    fn from(camera: crate::Camera2d) -> Self {
        Self::Flat(camera)
    }
}

#[cfg(not(thrum_flat))]
impl From<crate::LevelCamera> for SceneCamera {
    fn from(camera: crate::LevelCamera) -> Self {
        Self::Deep(camera.camera())
    }
}

impl From<crate::Camera3d> for SceneCamera {
    fn from(camera: crate::Camera3d) -> Self {
        Self::Deep(camera)
    }
}

#[doc = example!("Describe a scene with its own rules and phase blocks.", "fn play(scene: &mut Scene) { scene.rules(|| {}); }", "let _game = Game::new(\"Example\").scene(play);")]
pub struct Scene<S: SceneType = ()> {
    definition: Definition,
    marker: PhantomData<S>,
}

impl<S: SceneType> Default for Scene<S> {
    fn default() -> Self {
        Self {
            definition: Definition {
                plan: Plan::named(registered::<S>()),
                ..Definition::default()
            },
            marker: PhantomData,
        }
    }
}

impl<S: SceneType> Scene<S> {
    /// Run a function, or a tuple of them in the written order, once for each picture of this
    /// scene.
    ///
    /// ```
    /// use thrum::{Frame, Scene};
    /// fn draw(_: Frame) {}
    /// Scene::<()>::default().each_frame(draw);
    /// Scene::<()>::default().each_frame((draw, |_: Frame| {}));
    /// ```
    ///
    /// ```compile_fail
    /// use thrum::{PlayersMut, Scene};
    /// fn change(_: PlayersMut) {}
    /// Scene::<()>::default().each_frame(change);
    /// ```
    pub fn each_frame<M>(
        &mut self,
        functions: impl crate::frame::FrameShape<M> + crate::frame::FrameFunctions<M>,
    ) {
        functions.compile_into(&mut self.definition.frames);
    }

    /// Give this scene the menu its players expect: Escape, the pad's menu button or a button on a
    /// phone holds the game and offers their options.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn play(scene: &mut Scene) { scene.pause_menu(PauseMenu::new()); }
    /// ```
    pub fn pause_menu(&mut self, menu: crate::PauseMenu) {
        self.definition.frames.push(menu.compile());
    }

    /// Allow this scene's local screen to request entry to `T`.
    ///
    /// ```
    /// use thrum::Scene;
    /// #[derive(Scene)] struct Results;
    /// Scene::<()>::default().accepts::<Results>();
    /// ```
    pub fn accepts<T: SceneType>(&mut self) {
        self.accepts_kind(TypeId::of::<T>(), registered::<T>());
    }

    pub(crate) fn accepts_kind(&mut self, kind: TypeId, name: &'static str) {
        self.definition.plan.accepts.insert(kind, name);
    }

    /// Name models that this scene shows after it has begun, such as what a rule spawns. The models
    /// that stand in a scene as it begins need no naming, and neither do those of a prefab. The
    /// scene waits for the models it names, and they are fetched while the scene before it runs.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const CRATE: ModelAsset = ModelAsset::new("props/crate", [-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    /// Scene::<()>::default().models([CRATE]);
    /// ```
    pub fn models(&mut self, models: impl IntoIterator<Item = crate::ModelAsset>) {
        self.definition.models.extend(models);
    }

    /// Register the named functions that deal this scene's offers.
    ///
    /// ```
    /// fn cards() -> [u32; 2] { [1, 2] }
    /// thrum::Scene::<()>::default().deals(cards);
    /// ```
    pub fn deals<M>(&mut self, deals: impl crate::__derive::Deals<M>) {
        deals.collect(&mut self.definition.plan.deals);
    }

    /// Draw this scene's pictures with one of the game's own shader files. In a 2D scene its `shade_sprite`
    /// colours every sprite of the world, and in a 3D one its `shade_picture` goes over the finished picture.
    /// The interface keeps its colours. A material wears a `shade_surface` file with
    /// [`Material::shaded`](crate::Material::shaded).
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.shader(thrum::ShaderAsset::new("tint"));
    /// ```
    pub fn shader(&mut self, shader: ShaderAsset) {
        self.definition.shader = Some(shader);
    }

    /// Choose the camera this scene starts with. A `Camera2d` makes it a 2D scene and a
    /// `Camera3d` a 3D one, and a game is one or the other in every scene that shows a world. A
    /// scene with only an interface needs no camera.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.camera(thrum::Camera2d::fit_height(14.0));
    /// let mut valley = thrum::Scene::<()>::default();
    /// valley.camera(thrum::Camera3d::following_my_character());
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn camera(&mut self, camera: impl Into<SceneCamera>) {
        #[cfg(feature = "dev")]
        {
            self.definition.lines.camera = crate::ids::location::Made::here();
        }
        match camera.into() {
            SceneCamera::Flat(camera) => self.definition.camera = Some(camera),
            SceneCamera::Deep(camera) => self.definition.camera3d = Some(camera),
        }
    }

    /// Choose the Sun and air this 3D scene starts with. The screen's `Screen<Sky>` changes them
    /// while it runs.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.sky(thrum::Sky::clear().sun(22.0, 235.0));
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn sky(&mut self, sky: crate::Sky) {
        self.definition.sky = Some(sky);
        #[cfg(feature = "dev")]
        {
            self.definition.lines.sky = crate::ids::location::Made::here();
        }
    }

    /// Lay the ground a 3D scene stands on: level to the horizon, or a [`Terrain`](crate::Terrain).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// const LAND: Noise = Noise::new(3);
    /// fn height(x: Num, z: Num) -> Num { LAND.hills(x, z, 200) * 20 }
    /// let mut yard = thrum::Scene::<()>::default();
    /// yard.ground(Ground::flat().material(Color::GREEN).on(GROUND));
    /// let mut valley = thrum::Scene::<()>::default();
    /// valley.ground(Terrain::shaped(1_024, 1, height).material(SoilAsset::GRASS).on(GROUND));
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn ground(&mut self, ground: impl Into<crate::Ground>) {
        self.definition.plan.ground = Some(crate::Ground {
            made: crate::ids::location::Made::here(),
            ..ground.into()
        });
    }

    /// Say what the place of this 3D scene does to its sounds. The screen's `Screen<Acoustics>`
    /// changes it while the scene runs.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const ROCK: Layer = Layer::new("rock");
    /// let mut scene = Scene::<()>::default();
    /// scene.acoustics(Acoustics::open().walls(ROCK));
    /// ```
    pub fn acoustics(&mut self, acoustics: crate::Acoustics) {
        self.definition.acoustics = Some(acoustics);
    }

    /// See this 3D scene through a lens: a vignette, film grain, colour fringes, bent lines and the
    /// exposure. The screen's `Screen<Lens>` changes it while the scene runs. Put `Lens::clean()` in
    /// a scene where only something that happens changes it.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.lens(thrum::Lens::clean().vignette(0.4).grain(0.4));
    /// ```
    pub fn lens(&mut self, lens: crate::Lens) {
        self.definition.lens = Some((lens, crate::definition::lens::glass()));
    }

    /// Grade the finished pictures of this 3D scene: their warmth, saturation and contrast, and the colour of
    /// their shadows and highlights. The screen's `Screen<Grade>` changes it while the scene runs. Put
    /// `Grade::plain()` in a scene where only something that happens changes it.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.grade(thrum::Grade::plain().warmth(0.3).contrast(1.1));
    /// ```
    pub fn grade(&mut self, grade: crate::Grade) {
        self.definition.grade = Some(grade);
    }

    /// Choose the music this scene starts: on entry the screen's `Screen<Music>` says it.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.music(thrum::MusicAsset::new("music/dusk", &[]));
    /// ```
    pub fn music(&mut self, track: crate::MusicAsset) {
        self.definition.music = Some(track);
    }

    /// Choose the scene's background colour.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.background(thrum::Color::NIGHT);
    /// ```
    pub fn background(&mut self, color: crate::Color) {
        self.definition.background = Some(color);
    }

    /// Make the scene lit, darkened to an ambient colour that each [`Light2d`](crate::Light2d)
    /// adds to: the whole picture, the background included, is multiplied by the light that
    /// falls on it. A sprite marked [`unlit`](crate::Sprite::unlit) keeps its own colours. A
    /// scene that does not call this draws as it always has, and its lights draw nothing.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// scene.lighting(Lighting2d::ambient(Color::NIGHT));
    /// ```
    pub fn lighting(&mut self, lighting: crate::Lighting2d) {
        self.definition.lighting = Some(lighting);
    }

    /// Set the maximum number of live particles this scene holds at once (4,096 by default).
    /// Births past this limit are skipped and counted; no live particle is removed.
    ///
    /// ```
    /// fn arena(scene: &mut thrum::Scene) {
    ///     scene.max_particles(1_000);
    /// }
    /// ```
    pub fn max_particles(&mut self, max: usize) {
        self.definition.max_particles = Some(max);
    }

    /// Choose the input context at the first picture of this scene.
    ///
    /// ```
    /// let mut scene = thrum::Scene::<()>::default();
    /// scene.input_context(thrum::InputContext::PLAY);
    /// ```
    pub fn input_context(&mut self, context: crate::InputContext) {
        self.definition.context = Some(context);
    }

    /// Describe how this scene provides and controls player characters.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// scene.players().spawn(|| (Transform2d::at(0, 0),));
    /// ```
    pub fn players(&mut self) -> PlayerLine<'_> {
        PlayerLine::new(&mut self.definition.plan)
    }

    /// Choose how people at one machine share this scene's picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn arena(scene: &mut Scene) {
    ///     scene.camera(Camera2d::fit(24.0, 14.0).keeping_us_in_view(40.0));
    ///     scene.split(Split::shared());
    /// }
    /// ```
    pub fn split(&mut self, split: crate::Split) {
        self.definition.split = Some(split);
    }

    /// Set the scene's spatial grid cell size.
    /// ```
    /// use thrum::{Scene, Space2d};
    /// Scene::<()>::default().space2d(Space2d::cells(4.0));
    /// ```
    pub fn space2d(&mut self, cell_size: crate::CellSize) {
        self.definition.plan.space_cell = Some(cell_size);
    }

    /// Set what the rigid-body step steps with: gravity, the report threshold and the
    /// sub-steps. A scene that names `physics::step` and sets nothing gets gravity of 9.81
    /// downward, four sub-steps and no threshold.
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().physics2d(Physics2d::gravity(vec2(0, -2)).report_above(6));
    /// ```
    pub fn physics2d(&mut self, physics: crate::Physics2d) {
        let physics: ValueRef = Arc::new(physics);
        self.definition
            .plan
            .resources
            .retain(|known| known.any().downcast_ref::<crate::Physics2d>().is_none());
        self.definition.plan.resources.push(physics);
    }

    /// Set what the 3D rigid-body step steps with: gravity, the report threshold and the
    /// sub-steps. A scene that names `physics3d::step` and sets nothing gets gravity of 9.81
    /// downward, four sub-steps and no threshold.
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().physics3d(Physics3d::gravity(vec3(0, -2, 0)).report_above(6));
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn physics3d(&mut self, physics: crate::Physics3d) {
        let physics: ValueRef = Arc::new(physics);
        self.definition
            .plan
            .resources
            .retain(|known| known.any().downcast_ref::<crate::Physics3d>().is_none());
        self.definition.plan.resources.push(physics);
    }

    /// Give this scene weather: the clouds, the wind and the rain that it opens under.
    ///
    /// Rules read it as `Res<Weather>` and change it as `ResMut<Weather>`.
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().weather(Weather::fair().wind(vec3(0, 0, 8)));
    /// ```
    pub fn weather(&mut self, weather: crate::Weather) {
        self.definition
            .plan
            .resources
            .retain(|known| known.any().downcast_ref::<crate::Weather>().is_none());
        self.definition.plan.resources.push(Arc::new(weather));
    }

    /// Set how the scene's walkers are worked out: how many of them steer every tick. A scene that
    /// names `walkers3d::step` and sets nothing steers the 400 nearest a player every tick.
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().walkers3d(Walkers3d::default().in_full(800));
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn walkers3d(&mut self, walkers: crate::walkers3d::Walkers3d) {
        let walkers: ValueRef = Arc::new(walkers);
        self.definition.plan.resources.retain(|known| {
            known
                .any()
                .downcast_ref::<crate::walkers3d::Walkers3d>()
                .is_none()
        });
        self.definition.plan.resources.push(walkers);
    }

    /// Describe the glyphs of maps loaded in this scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// scene.tiles(Tileset::new("dungeon").solid('#', Layer::new("stone")));
    /// ```
    pub fn tiles(&mut self, tiles: crate::Tileset) {
        self.definition.plan.tiles = Arc::new(tiles);
        self.definition.plan.space_cell.get_or_insert_default();
    }

    /// Bring in a level that a modelling program saved: its models, solid on this layer, its lamps
    /// and its empties as marks. It is there before the scene's first rule runs. Say of the objects
    /// that are something else what they are, by their names in the program.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const VILLAGE: LevelAsset = LevelAsset::new("village");
    /// const WALLS: Layer = Layer::new("walls");
    /// const GROUND: Layer = Layer::new("ground");
    /// fn village(scene: &mut Scene) {
    ///     scene.level(VILLAGE, WALLS).layer("Street*", GROUND).look_only("Ivy*");
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    #[cfg(not(thrum_flat))]
    pub fn level(
        &mut self,
        level: crate::LevelAsset,
        layer: impl Into<crate::SolidLayer>,
    ) -> crate::LevelFile<'_> {
        let made = crate::ids::location::Made::here();
        self.definition.plan.bring_in(level, layer.into(), made)
    }

    /// Set the number of map and shape pieces the scene can hold. The default is 256.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().level_shapes(64);
    /// ```
    pub const fn level_shapes(&mut self, count: usize) {
        self.definition.plan.level_limit = Some(count);
    }

    #[doc = scene_example!("Provide a resource when this scene is entered.", "#[derive(Resource)] struct Score(u32);", "scene.resource(Score(0));")]
    pub fn resource(&mut self, value: impl Resource) {
        self.definition.plan.resources.push(Arc::new(value));
    }

    #[doc = scene_example!("Append rules that run as the scene is entered.", "scene.on_enter(|tick: Tick| { let _ = tick.number(); });")]
    pub fn on_enter<M>(&mut self, rules: impl Scheduling<M> + Rules<M>) {
        let rules = self.definition.plan.authored_rules(rules);
        self.definition.plan.enter.extend(rules);
    }

    #[doc = scene_example!("Append rules that run before this scene is left.", "scene.on_exit(|| {});")]
    pub fn on_exit<M>(&mut self, rules: impl Scheduling<M> + Rules<M>) {
        let rules = self.definition.plan.authored_rules(rules);
        self.definition.plan.exit.extend(rules);
    }

    #[doc = scene_example!("Append rules in written order.", "fn advance(_: Tick) {}", "scene.rules(advance);")]
    ///
    /// Rules keep mutable gameplay state in resources or components so it can be rewound.
    /// ```compile_fail,E0525
    /// use thrum::Scene;
    /// let mut scene = Scene::<()>::default();
    /// let mut score = 0;
    /// scene.rules(move || { score += 1; });
    /// ```
    pub fn rules<M>(&mut self, rules: impl Scheduling<M> + Rules<M>) {
        let list = self.definition.plan.authored_rules(rules);
        self.definition
            .plan
            .main
            .extend(list.into_iter().map(|rule| (None, rule)));
    }

    #[doc = scene_example!("Append a description of part of this scene.", "fn enemies(scene: &mut Scene) { scene.rules(|| {}); }", "scene.add(enemies);")]
    pub fn add(&mut self, part: impl FnOnce(&mut Self)) {
        part(self);
    }

    #[doc = scene_example!("Declare the first phase of this scene.", "scene.phases(Stage::Play);")]
    pub fn phases<P: PhaseType>(&mut self, first: P) {
        if self.definition.plan.first_phase.is_some() {
            self.definition.plan.invalid = Some(Error::refused(
                "T0205",
                self.definition.plan.label,
                "scene.phases(..) was called twice",
                "Declare the starting phase once.",
            ));
        } else {
            self.definition.plan.known_phases = crate::definition::scene::Phases {
                kind: Some(TypeId::of::<P>()),
                plain: P::__plain()
                    .into_iter()
                    .map(|phase| -> ValueRef { Arc::new(phase) })
                    .collect(),
            };
            self.definition.plan.first_phase = Some(phase_index(&mut self.definition.plan, first));
        }
    }

    #[doc = scene_example!("Describe a phase block in this position in the scene.", "scene.phase(Stage::Play).lasts(seconds(4));")]
    pub fn phase<P: PhaseType>(&mut self, phase: P) -> PhaseBlock<'_, P> {
        let index = phase_index(&mut self.definition.plan, phase);
        PhaseBlock {
            definition: &mut self.definition.plan,
            index,
            marker: PhantomData,
        }
    }

    /// The caller knows the built-in function items. Visit each declaration once
    /// before checking the scene, without reordering a rule or its conditions.
    pub(crate) fn name_steps(
        &mut self,
        mut bind: impl FnMut(&mut crate::execution::Invocation<()>),
    ) {
        let scene = &mut self.definition.plan;
        for (_, rule) in &mut scene.main {
            bind(&mut rule.invoke);
        }
        for rule in scene.enter.iter_mut().chain(&mut scene.exit) {
            bind(&mut rule.invoke);
        }
        for phase in &mut scene.phases {
            let expiry: &mut [Rule] = match &mut phase.expiry {
                Some(Expiry::Run(rules)) => rules,
                _ => &mut [],
            };
            for rule in phase.enter.iter_mut().chain(&mut phase.exit).chain(expiry) {
                bind(&mut rule.invoke);
            }
        }
    }

    pub(crate) fn build(
        mut self,
        #[cfg(not(thrum_flat))] labels: &Arc<crate::ids::model::Names>,
        #[cfg(not(thrum_flat))] scenery: Option<&Arc<crate::ids::scenery::SceneryCatalog>>,
    ) -> Result<(SceneNames, Definition)> {
        if let Some(error) = self.definition.plan.invalid.take() {
            return Err(error);
        }
        crate::execution::scene::check::phases(&mut self.definition.plan)?;
        #[cfg(not(thrum_flat))]
        if let Some(scenery) = scenery {
            self.definition
                .plan
                .bind_files(labels, scenery, &mut self.definition.models);
        }
        self.definition.plan.complete_steps()?;
        self.definition.spatial_data = crate::data::needs_spatial_set::<S>()
            || self
                .definition
                .plan
                .phase_values
                .iter()
                .any(|value| value.spatial());
        let names = SceneNames {
            id: TypeId::of::<S>(),
            schema: S::SCHEMA_ID,
            former_schema: S::FORMER_SCHEMA_ID,
            #[cfg(feature = "dev")]
            shape: S::dev_shape,
            saved: [S::SAVED_ID, S::SAVED_WITH_CONTENT_PATHS],
            portable: crate::data::value::decode::<S>,
            image: crate::data::image::read_value::<S>,
            phase_values: std::mem::take(&mut self.definition.plan.phase_values),
            authored: |text| S::__authored(text).map(|value| -> ValueRef { Arc::new(value) }),
            fields: S::__fields,
        };
        Ok((names, self.definition))
    }
}

#[doc = scene_example!("Describe the rules, entry, exit and length of one phase.", "let block = scene.phase(Stage::Play);", "block.lasts(seconds(4)).then(Stage::Overtime);")]
pub struct PhaseBlock<'a, P> {
    definition: &'a mut Plan,
    index: usize,
    marker: PhantomData<P>,
}

impl<P: PhaseType> PhaseBlock<'_, P> {
    #[doc = scene_example!("Append rules that run as this phase is entered.", "scene.phase(Stage::Play).on_enter(|tick: Tick| { let _ = tick.number(); });")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each phase declaration takes effect even when it ends a chain"
    )]
    pub fn on_enter<M>(self, rules: impl Scheduling<M> + Rules<M>) -> Self {
        let rules = self.definition.authored_rules(rules);
        self.definition.phases[self.index].enter.extend(rules);
        self
    }

    #[doc = scene_example!("Append rules that run as this phase is left.", "scene.phase(Stage::Play).on_exit(|| {});")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each phase declaration takes effect even when it ends a chain"
    )]
    pub fn on_exit<M>(self, rules: impl Scheduling<M> + Rules<M>) -> Self {
        let rules = self.definition.authored_rules(rules);
        self.definition.phases[self.index].exit.extend(rules);
        self
    }

    #[doc = scene_example!("Append rules in the phase block's written position.", "fn advance(_: Tick) {}", "scene.phase(Stage::Play).rules(advance);")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each phase declaration takes effect even when it ends a chain"
    )]
    pub fn rules<M>(self, rules: impl Scheduling<M> + Rules<M>) -> Self {
        let list = self.definition.authored_rules(rules);
        self.definition
            .main
            .extend(list.into_iter().map(|rule| (Some(self.index), rule)));
        self
    }

    #[doc = scene_example!("Set this phase's length to a duration or a read-only function.", "scene.phase(Stage::Play).lasts(seconds(4));")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each phase declaration takes effect even when it ends a chain"
    )]
    pub fn lasts<M>(self, length: impl PhaseDuration<M>) -> Self {
        self.definition.phases[self.index].duration = Some(length.duration());
        self
    }

    #[doc = scene_example!("Request another phase when this phase reaches its deadline.", "scene.phase(Stage::Play).lasts(seconds(4)).then(Stage::Overtime);")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the expiry is registered even when it ends a chain"
    )]
    pub fn then(self, phase: P) -> Self {
        let next = phase_index(self.definition, phase);
        self.definition.phases[self.index].expiry = Some(Expiry::Phase(next));
        self
    }

    #[doc = scene_example!("Run a rule once after the deadline tick's other rules.", "fn finish(_: Tick) {}", "scene.phase(Stage::Play).lasts(seconds(4)).then_run(finish);")]
    pub fn then_run<M>(self, rule: impl Scheduling<M> + Rules<M>) {
        let list = self.definition.authored_rules(rule);
        self.definition.phases[self.index].expiry = Some(Expiry::Run(list));
    }
}

#[doc = example!("A duration expression or read-only function used by lasts.", "use thrum::__derive::{Duration, PhaseDuration};", "assert!(matches!(seconds(2).duration(), Duration::Fixed(_)));")]
#[doc(hidden)]
pub trait PhaseDuration<M> {
    #[doc = example!("Prepare the duration for phase entry.", "use thrum::__derive::{Duration, PhaseDuration};", "assert!(matches!(seconds(2).duration(), Duration::Fixed(_)));")]
    fn duration(self) -> Duration;
}

impl PhaseDuration<()> for Seconds {
    fn duration(self) -> Duration {
        Duration::Fixed(self)
    }
}

impl<M, F: RuleShape<M, Seconds> + ReadFunction<M, Seconds>> PhaseDuration<crate::rule::Function<M>>
    for F
{
    fn duration(self) -> Duration {
        Duration::Read(self.schedule())
    }
}

#[doc = example!("One scene description function or a tuple of functions in written order.", "use thrum::__derive::SceneDescription;", "let mut scene = Scene::<()>::default();", "(|scene: &mut Scene| scene.rules(|| {})).describe(&mut scene);")]
#[doc(hidden)]
pub trait SceneDescription<S: SceneType, M> {
    #[doc = example!("Write the entries of this scene.", "use thrum::__derive::SceneDescription;", "let mut scene = Scene::<()>::default();", "(|scene: &mut Scene| scene.rules(|| {})).describe(&mut scene);")]
    fn describe(self, scene: &mut Scene<S>);
}

impl<S: SceneType, F: FnOnce(&mut Scene<S>)> SceneDescription<S, ()> for F {
    fn describe(self, scene: &mut Scene<S>) {
        self(scene);
    }
}

macro_rules! descriptions {
    ($(($($ty:ident $marker:ident $index:tt),+)),+ $(,)?) => {$(
        impl<S: SceneType, $($ty: SceneDescription<S, $marker>, $marker),+> SceneDescription<S, crate::rule::Group<($($marker,)+)>> for ($($ty,)+) {
            fn describe(self, scene: &mut Scene<S>) { $(self.$index.describe(scene);)+ }
        }
    )+};
}

descriptions!((A MA 0, B MB 1), (A MA 0, B MB 1, C MC 2), (A MA 0, B MB 1, C MC 2, D MD 3));
