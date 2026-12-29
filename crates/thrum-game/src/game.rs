use std::{
    any::Any,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

use thrum_core::sim::{CrewPolicy, GameRuntime, RuntimeHistory};

use crate::{
    Component, Data, Entities, Entity, Error, Event, Filter, PhaseType, ResMut, Resource, Result,
    Scene, SceneType, Seconds, Spawn,
    frame::{
        FrameTable, ViewerScreen,
        events::{EventRing, Keep},
    },
    names::type_name,
    player::{AdmittedInput, FIRST_SEATS, Roster, RosterChange, SEAT_COUNT, TickInputs},
    prefab::{Authored, Fields},
    rule::{
        Invocation, ReadContextParts, RuleFunction, RuleNames, RuleOrigin, RuleShape,
        access::{Bindings, Column},
        params::Context,
    },
    runtime::{
        Authority, AuthorityState, Candidate, CommitPolicy, CommittedTickRecord, EventBuffers,
        Operation, Transition, TripOutputs, ValueRef, history_error, operation_result,
    },
    scene::{Definition, Program, SceneDescription, SceneNames},
    settings::For,
};

const DEFAULT_HISTORY: NonZeroUsize = NonZeroUsize::new(512).expect("positive history");

mod admission;
mod assets;
mod host;
mod session;
#[cfg(test)]
mod session_tests;
use session::SessionMode;
#[cfg(not(thrum_flat))]
pub(crate) mod figures;
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub use assets::__verify_cooked_music;
mod bindings;
mod camera;
#[cfg(not(thrum_flat))]
mod camera3d;
mod checked;
mod crew;
#[cfg(feature = "dev")]
pub(crate) mod dev;
#[cfg(all(
    feature = "dev",
    thrum_play,
    any(target_os = "macos", target_arch = "wasm32")
))]
pub(crate) use dev::stopped::refusal;
#[cfg(test)]
mod event_tests;
#[cfg(test)]
mod wheel_tests;
#[cfg(feature = "dev")]
pub(crate) use dev::solid::{Does as SolidDoes, Shape as SolidShape, Thing as SolidThing};
#[cfg(feature = "dev")]
pub(crate) use dev::{
    hands::{Hand, Hands},
    stopped::Stopped,
};
mod idle;
mod input;
mod labels;
mod leaving;
#[cfg(feature = "sound")]
mod listen;
mod models;
#[cfg(feature = "multiplayer")]
pub(crate) mod multiplayer;
#[cfg(feature = "multiplayer")]
pub use multiplayer::{
    HostPanel, Invite, Link, Lobby, MatchPose, Multiplayer, Pausing, Peer, Session, SessionState,
    StandardLobby, TestMatch, TestMatchSetup, TestService,
};
mod playtest;
pub use playtest::{Measured, Playtest, PlaytestNumber};
mod queries;
pub(crate) mod recording;
pub use recording::Recording;
#[cfg(thrum_play)]
mod play;
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
#[cfg(not(thrum_flat))]
pub(crate) use play::hosted::drawn3d::{HOST_DRAWN3D, HostDrawn3d};
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
pub(crate) use play::web::dev_string;
pub(crate) mod reload;
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
pub use play::{__dev_deliver_game, __dev_run_mac_host};
mod observation;
mod presentation;
pub(crate) mod restart;
#[cfg(test)]
mod rope_tests;
mod rules_module;
pub(crate) mod save;
mod screen;
mod screen_events;
pub(crate) mod seating;
mod settings;
mod work;
pub use input::{Steering, TestPlayer};
pub use rules_module::RulesModule;
pub use screen::TestScreen;
pub use seating::{LocalPlayers, TestPad};

macro_rules! example {
    ($description:literal; $fence:literal; $($code:expr),+ $(,)?) => {
        concat!($description, "\n\n```", $fence, "\n# use thrum::prelude::*;\n",
                $($code, "\n",)+ "```\n")
    };
    ($description:literal, $($code:expr),+ $(,)?) => {
        example!($description; ""; $($code),+)
    };
}

macro_rules! harness_example {
    ($description:literal, $($code:expr),+ $(,)?) => {
        example!($description,
            "# #[derive(Component)] struct Health(u32);",
            "# #[derive(Resource)] struct Score(u32);",
            "# #[derive(Event)] struct Point;",
            "# #[derive(Scene)] struct Finished(u32);",
            "# #[derive(Phase)] enum Stage { Play, Overtime }",
            "# fn play(scene: &mut Scene) {",
            "#     scene.phases(Stage::Play);",
            "#     scene.phase(Stage::Overtime);",
            "#     scene.rules(|mut emit: Emit<Point>| emit.send(Point));",
            "# }",
            "# let mut game = Game::new(\"Example\").tick_rate(1).resource(Score(0))",
            "#     .component::<Health>().scene(play).scene(|_: &mut Scene<Finished>| {})",
            "#     .test().unwrap();",
            $($code),+)
    };
}

/// Only declarations can reach the constructors. In particular a replacement
/// library cannot change an already compiled game's drawing or movement.
#[derive(Clone, Copy, Default)]
#[cfg(not(thrum_flat))]
struct Art {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    cars: bool,
    figures: Option<figures::host::Make>,
    cloths: Option<figures::cloths::Make>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    models: Option<play::hosted::props::Make>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    drawn: Option<HostDrawn3d>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    bank: Option<fn() -> thrum_render::cloud_sea::Bank>,
}

struct Description {
    labels: Arc<crate::ids::model::Names>,
    #[cfg(not(thrum_flat))]
    scenery: Result<Arc<crate::ids::scenery::SceneryCatalog>>,
    name: String,
    scenes: Vec<Result<(SceneNames, Definition)>>,
    columns: Vec<Column>,
    resources: Vec<ValueRef>,
    prefabs: Vec<Authored>,
    content: Vec<crate::content::Source>,
    fixtures: Vec<crate::content::Fixture>,
    #[cfg(feature = "dev")]
    active_content: Option<Arc<crate::content::Catalog>>,
    settings: Vec<Result>,
    local_settings: Vec<crate::settings::Local>,
    shared_settings: Vec<crate::settings::Shared>,
    capacity: u32,
    /// How a 3D game says its scenes are drawn, if it does.
    look: Option<crate::Look>,
    #[cfg(feature = "dev")]
    look_made: crate::made::Made,
    theme: crate::Theme,
    /// How many may play at one machine, if the game says.
    local_players: Option<LocalPlayers>,
    rate: u32,
    library_set: usize,
    rules_module: Option<RulesModule>,
    persisted: Vec<save::Persisted>,
    captures: Vec<save::Capture>,
    save_setup: save::Setup,
    #[cfg(feature = "multiplayer")]
    multiplayer: Option<Multiplayer>,
    #[cfg(feature = "multiplayer")]
    lobby_start: Option<ValueRef>,
    #[cfg(feature = "multiplayer")]
    lobby_checkpoint: Option<multiplayer::lobby::Continue>,
    #[cfg(feature = "multiplayer")]
    lobby_setup: Option<multiplayer::lobby::SetupWire>,
    #[cfg(feature = "multiplayer")]
    lobby_selector: Option<multiplayer::lobby::SetupSelector>,
    #[cfg(feature = "dev")]
    dev_key: Option<crate::Key>,
    #[cfg(feature = "dev")]
    playtests: Vec<playtest::Scenario>,
}

#[doc = example!("A game described in Rust, ready to start in a test.", "let game: Game = Game::new(\"Example\").scene(|_: &mut Scene| {});")]
#[must_use]
pub struct Game {
    description: Description,
    mode: SessionMode,
    crew: Option<CrewPolicy>,
    first: fn() -> ValueRef,
}

/// Inputs owned by one launch. None of the live save backend, trial counters
/// or process scheduling choices enter the shared game definition.
struct Launch {
    value: ValueRef,
    overrides: Vec<ValueRef>,
    setup: save::Setup,
    crew: Option<CrewPolicy>,
    mode: SessionMode,
}

#[doc = example!("A game before its first scene is registered.", "let game: thrum::NewGame = Game::new(\"Example\");", "let _game = game.scene(|_: &mut Scene| {});")]
#[must_use]
pub struct NewGame(Description);

/// Keep the drawing of cooked models in this program. `__models!` calls it at startup.
///
/// ```
/// thrum::__derive::link_models();
/// ```
pub fn link_models() {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&play::hosted::props::LINK);
}

/// Keep the walking of figures in this program. `__figures!` calls it at startup.
///
/// ```
/// thrum::__derive::link_figures();
/// ```
pub fn link_figures() {
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&figures::host::LINK);
}

/// Keep the swinging of cloths in this program. `__cloths!` calls it at startup.
///
/// ```
/// thrum::__derive::link_cloths();
/// ```
pub fn link_cloths() {
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&figures::cloths::LINK);
}

/// A rules-module declaration or function supplying part of a game description.
#[doc(hidden)]
///
/// ```
/// use thrum::{Game, Scene};
/// let _ = Game::new("Arena").scene(|_: &mut Scene| {}).add(|game: Game| game.tick_rate(30));
/// ```
pub trait GamePart<G> {
    /// Apply this part to the description.
    ///
    /// ```
    /// use thrum::__derive::GamePart;
    /// assert_eq!((|value: u32| value + 1).apply(2), 3);
    /// ```
    fn apply(self, game: G) -> G;
}

impl<G, F: FnOnce(G) -> G> GamePart<G> for F {
    fn apply(self, game: G) -> G {
        self(game)
    }
}

impl GameDefinition {
    fn rule_schedule(&self) -> serde_json::Value {
        self.program.rule_schedule()
    }
}

impl Game {
    /// Choose the key that opens the tools page in a game started by the tool.
    ///
    /// The default is F1. Choose `None` to leave the page accessible only through the tool.
    ///
    /// F2, or F1 when the tools are on F2, keeps what was just played and gives its marker. A game
    /// with an action on that key has it for itself, and `None` leaves both keys to the game.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Arena").scene(|_: &mut Scene| {}).dev_key(Some(Key::F2));
    /// let _game = game.dev_key(None);
    /// ```
    pub fn dev_key(mut self, key: Option<crate::Key>) -> Self {
        #[cfg(feature = "dev")]
        {
            self.description.dev_key = key;
        }
        #[cfg(not(feature = "dev"))]
        let _ = (&mut self, key);
        self
    }

    /// Capacity of a game that does not set `max_entities`.
    ///
    /// ```
    /// let _default_slots = thrum::Game::DEFAULT_MAX_ENTITIES;
    /// ```
    pub const DEFAULT_MAX_ENTITIES: u32 = 256;

    /// Say how many people may play at one machine. A game with `multiplayer` seats as many as its
    /// matches do unless it says otherwise, and any other game seats one.
    ///
    /// Somebody presses Start on a second pad and says yes to the card that asks. They are then one
    /// more player: the scene's `spawn` runs for them, and their pad drives its `control`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _duel = Game::new("Duel").local_players(LocalPlayers::up_to(2)).scene(|_: &mut Scene| {});
    /// ```
    pub fn local_players(mut self, players: LocalPlayers) -> Self {
        self.description.local_players = Some(players);
        self
    }

    /// Report the declaration on the returned game for the rules checker.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let game = Game::new("Sketch").scene(|_: &mut Scene| {});
    /// assert_eq!(game.__declared_rules_path(), None);
    /// ```
    #[doc(hidden)]
    pub fn __declared_rules_path(&self) -> Option<&'static str> {
        self.description.rules_module.map(RulesModule::path)
    }

    /// The game's name, the colours of its interface as a page writes them, and whether it has a 3D
    /// scene, in JSON.
    ///
    /// ```
    /// use thrum::{Color, Game, Scene, Theme};
    /// let game = Game::new("Sketch").theme(Theme::new().accent(Color::hex(0x12ab9f)));
    /// let face = game.scene(|_: &mut Scene| {}).__face();
    /// assert!(face.contains("\"Sketch\"") && face.contains("\"#12ab9f\""));
    /// assert!(face.contains("\"is_3d\":false"));
    /// ```
    #[doc(hidden)]
    pub fn __face(&self) -> String {
        let description = &self.description;
        let theme = &description.theme;
        let PageNeeds {
            spatial,
            weather,
            water,
        } = description.page_needs();
        serde_json::json!({
            "name": self.description.name,
            "panel": theme.panel.css(),
            "ink": theme.ink.css(),
            "accent": theme.accent.css(),
            "is_3d": spatial,
            "uses_weather": weather,
            "uses_water": water,
        })
        .to_string()
    }

    /// Return the portable rules digest captured when the game compiled.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let game = Game::new("Sketch").scene(|_: &mut Scene| {});
    /// assert_eq!(game.__rules_digest(), None);
    /// ```
    #[doc(hidden)]
    pub fn __rules_digest(&self) -> Option<&'static str> {
        self.description.rules_module.and_then(RulesModule::digest)
    }

    /// Describe a new game.
    /// ```
    /// use thrum::{Game, Scene};
    /// let _game = Game::new("Rockfall").scene(|_: &mut Scene| {});
    /// ```
    #[expect(
        clippy::new_ret_no_self,
        reason = "the first scene is statically required to have a default"
    )]
    pub fn new(name: impl Into<String>) -> NewGame {
        NewGame(Description {
            labels: Arc::default(),
            #[cfg(not(thrum_flat))]
            scenery: crate::ids::scenery::SceneryCatalog::linked(crate::library::current()),
            name: name.into(),
            scenes: Vec::new(),
            columns: Vec::new(),
            resources: Vec::new(),
            prefabs: Vec::new(),
            content: Vec::new(),
            fixtures: Vec::new(),
            #[cfg(feature = "dev")]
            active_content: None,
            settings: Vec::new(),
            local_settings: Vec::new(),
            shared_settings: Vec::new(),
            capacity: Self::DEFAULT_MAX_ENTITIES,
            look: None,
            #[cfg(feature = "dev")]
            look_made: crate::made::Made::default(),
            theme: crate::Theme::new(),
            local_players: None,
            rate: 60,
            library_set: crate::library::current(),
            rules_module: None,
            persisted: Vec::new(),
            captures: Vec::new(),
            save_setup: save::Setup::default(),
            #[cfg(feature = "multiplayer")]
            multiplayer: None,
            #[cfg(feature = "multiplayer")]
            lobby_start: None,
            #[cfg(feature = "multiplayer")]
            lobby_checkpoint: None,
            #[cfg(feature = "multiplayer")]
            lobby_setup: None,
            #[cfg(feature = "multiplayer")]
            lobby_selector: None,
            #[cfg(feature = "dev")]
            dev_key: Some(crate::Key::F1),
            #[cfg(feature = "dev")]
            playtests: Vec::new(),
        })
    }

    #[doc = example!("Append another scene description.", "# #[derive(Scene)] struct Finished;", "let _game = Game::new(\"Example\").scene(|_: &mut Scene| {})", "    .scene(|_: &mut Scene<Finished>| {});")]
    pub fn scene<S: SceneType, M>(mut self, description: impl SceneDescription<S, M>) -> Self {
        self.description.scene(description);
        self
    }

    #[doc = example!("Start a headless game in the first scene's default value.", "# #[derive(Scene, Default)] struct Play;", "let game = Game::new(\"Example\").scene(|_: &mut Scene<Play>| {}).test().unwrap();", "assert!(game.in_scene::<Play>());")]
    /// # Errors
    /// The description or its initial scene is invalid.
    pub fn test(self) -> Result<TestGame> {
        {
            let first = (self.first)();
            self.start(first, 0, DEFAULT_HISTORY)
        }
    }

    #[doc = example!("Start a headless game in a named scene and value.", "# #[derive(Scene)] struct Finished(u32);", "let game = Game::new(\"Example\").scene(|_: &mut Scene| {})", "    .scene(|_: &mut Scene<Finished>| {}).test_in(Finished(9)).unwrap();", "assert_eq!(game.scene::<Finished>().unwrap().0, 9);")]
    /// # Errors
    /// The requested scene or the game description is invalid.
    pub fn test_in(self, scene: impl SceneType) -> Result<TestGame> {
        self.start(Arc::new(scene), 0, DEFAULT_HISTORY)
    }

    #[doc = example!("Set the fixtures of a windowless test before starting it.", "let setup = Game::new(\"Example\").scene(|_: &mut Scene| {}).test_setup();", "let _game = setup.seed(17).start().unwrap();")]
    pub fn test_setup(self) -> TestSetup {
        TestSetup {
            game: self,
            seed: 0,
            history_ticks: DEFAULT_HISTORY,
            settings_path: None,
            effects_dir: None,
        }
    }

    fn start(self, value: ValueRef, seed: u64, history_ticks: NonZeroUsize) -> Result<TestGame> {
        self.start_with_entry(value, seed, history_ticks, &restart::Entry::Ordinary)
    }

    fn start_with_entry(
        self,
        value: ValueRef,
        seed: u64,
        history_ticks: NonZeroUsize,
        entry: &restart::Entry,
    ) -> Result<TestGame> {
        let (definition, launch) = self.compile(value, entry.epoch())?;
        definition.start(launch, seed, history_ticks, entry)
    }
}

#[doc = example!("A scene whose type can supply the game's starting value.", "# use thrum::__derive::FirstScene;", "# #[derive(Scene, Default)] struct Play;", "let _: Play = Play::first_value();")]
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "T0103: first scene `{Self}` cannot supply a default value",
    label = "the first scene needs a default value",
    note = "derive or implement Default on this scene, or register a defaultable scene first"
)]
pub trait FirstScene: SceneType {
    #[doc = example!("Get the starting value for the first scene.", "# use thrum::__derive::FirstScene;", "# #[derive(Scene, Default)] struct Play(u32);", "assert_eq!(Play::first_value().0, 0);")]
    fn first_value() -> Self;
}

impl<S: SceneType + Default> FirstScene for S {
    fn first_value() -> Self {
        Self::default()
    }
}

impl NewGame {
    /// Say how many people may play at one machine, as [`Game::local_players`] does.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _duel = Game::new("Duel").local_players(LocalPlayers::up_to(2)).scene(|_: &mut Scene| {});
    /// ```
    pub fn local_players(mut self, players: LocalPlayers) -> Self {
        self.0.local_players = Some(players);
        self
    }

    /// Register the first scene, whose type supplies the starting value.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// #[derive(Scene, Default)] struct Play;
    /// let _game = Game::new("Rockfall").scene(|_: &mut Scene<Play>| {});
    /// ```
    pub fn scene<S: FirstScene, M>(mut self, description: impl SceneDescription<S, M>) -> Game {
        self.0.scene(description);
        Game {
            description: self.0,
            mode: SessionMode::Solo,
            crew: None,
            first: || Arc::new(S::first_value()),
        }
    }
}

/// Keep the same simulation in the shipping page and on its native authority.
/// A rule can read a 3D component in a game without a 3D camera.
struct PageNeeds {
    spatial: bool,
    weather: bool,
    water: bool,
}

impl Description {
    fn page_needs(&self) -> PageNeeds {
        let scenes = || self.scenes.iter().flatten().map(|(_, scene)| scene);
        let weather = scenes().any(|scene| scene.declares_weather(&self.resources));
        #[cfg(not(thrum_flat))]
        let water = self
            .rules_module
            .and_then(|rules| rules.water)
            .unwrap_or_else(|| scenes().any(Definition::can_edit_level))
            || self.content.iter().any(|source| source.water)
            || crate::library::ids(self.library_set)
                .iter()
                .any(|id| (id.water)());
        #[cfg(not(thrum_flat))]
        let water = water
            || scenes()
                .flat_map(|scene| &scene.files)
                .any(|file| file.declares_water());
        #[cfg(thrum_flat)]
        let water = false;
        let spatial = water || weather || scenes().any(Definition::needs_spatial);
        #[cfg(not(thrum_flat))]
        let spatial = spatial || self.spatial_values();
        PageNeeds {
            spatial,
            weather,
            water,
        }
    }

    #[cfg(not(thrum_flat))]
    fn spatial_values(&self) -> bool {
        let column = |c: Column| c.spatial;
        let resource = |v: &ValueRef| v.spatial();
        self.columns.iter().copied().any(column)
            || self.resources.iter().any(resource)
            || self.prefabs.iter().any(|prefab| prefab.uses_column(column))
            || self.scenes.iter().flatten().any(|(_, scene)| {
                !scene.files.is_empty()
                    || scene.resources.iter().any(resource)
                    || scene
                        .frames
                        .iter()
                        .flat_map(|frame| frame.columns.iter().copied())
                        .any(column)
                    || crate::scene::check::signatures(scene)
                        .any(|rule| rule.columns().into_iter().any(|(c, _)| column(c)))
            })
    }

    fn scene<S: SceneType, M>(&mut self, description: impl SceneDescription<S, M>) {
        let mut scene = Scene::default();
        description.describe(&mut scene);
        self.scenes.push(scene.build(
            #[cfg(not(thrum_flat))]
            &self.labels,
            #[cfg(not(thrum_flat))]
            self.scenery.as_ref().ok(),
        ));
    }
}

macro_rules! settings {
    ($game:ident, $description:tt, $builder:literal) => {
        impl $game {
            // `crate::rules` needs the example's own crate root.
            #[doc = example!("Declare the checked game's rules module."; "standalone_crate"; "# mod rules {}", "# fn main() {", concat!("# let builder = ", $builder, ";"), "let _builder = builder.add(rules_module!(crate::rules));", "# }")]
            #[expect(clippy::should_implement_trait, reason = "add composes the SDK game description")]
            pub fn add(self, part: impl GamePart<Self>) -> Self {
                part.apply(self)
            }

            #[doc = example!("Register world values you tune in the tools, a resource at its defaults. A player never sees them: the ones a player chooses are `options`.", "# #[derive(Settings)] struct Feel { #[toggle] ready: bool }", concat!("# let builder = ", $builder, ";"), "let _builder = builder.settings::<Feel>();")]
            pub fn settings<T: crate::Settings>(self) -> Self {
                self.shared_setting::<T>(For::Maker)
            }

            #[doc = example!("Register values of one screen you tune in the tools. A player never sees them: the ones a player chooses are `local_options`.", "# #[derive(Settings)] struct Sun { #[slider(0.0..=90.0, default = 25.0)] angle: f32 }", concat!("# let builder = ", $builder, ";"), "let _builder = builder.local_settings::<Sun>();")]
            pub fn local_settings<T: crate::settings::SettingFields>(self) -> Self {
                self.local_setting::<T>(For::Maker)
            }

            #[doc = example!("Register options of the world a player chooses, such as its difficulty. The options menu offers them, their machine keeps them, and rules read them as a resource from the first tick.", "# #[derive(Settings)] struct Rules { #[toggle] assist: bool }", concat!("# let builder = ", $builder, ";"), "let _builder = builder.options::<Rules>();")]
            pub fn options<T: crate::Settings>(self) -> Self {
                self.shared_setting::<T>(For::Player)
            }

            #[doc = example!("Register options of one player's own screen, such as subtitles. The options menu offers them and their machine keeps them.", "# #[derive(Settings)] struct View { #[toggle(default = true)] subtitles: bool }", concat!("# let builder = ", $builder, ";"), "let _builder = builder.local_options::<View>();")]
            pub fn local_options<T: crate::settings::SettingFields>(self) -> Self {
                self.local_setting::<T>(For::Player)
            }

            fn shared_setting<T: crate::Settings>(mut self, whose: For) -> Self {
                let defaults = T::default();
                self.$description.settings.push(defaults.validate());
                self.$description.shared_settings.push(crate::settings::Shared::of::<T>(whose));
                self.resource(defaults)
            }

            fn local_setting<T: crate::settings::SettingFields>(mut self, whose: For) -> Self {
                self.$description.settings.push(T::default().validate_fields());
                self.$description.local_settings.push(crate::settings::Local::of::<T>(whose));
                self
            }

            #[doc = example!("Read RON records of this type from assets/content.", "# #[derive(Content)] struct Enemy;", concat!("# let builder = ", $builder, ";"), r#"let _builder = builder.content::<Enemy>("enemies");"#)]
            pub fn content<T: crate::ContentType>(mut self, folder: impl AsRef<std::path::Path>) -> Self {
                self.$description.content.push(crate::content::Source::of::<T>(folder));
                self
            }

            #[doc = example!("Provide a game resource that persists across scenes.", "# #[derive(Resource)] struct Score(u32);", concat!("# let builder = ", $builder, ";"), "let _builder = builder.resource(Score(0));")]
            pub fn resource(mut self, value: impl Resource) -> Self {
                self.$description.resources.push(Arc::new(value));
                self
            }

            #[doc = example!("Define one name from a prefab declaration.", "# fn describe(bird: Prefab) {", concat!("let _game = ", $builder, ".prefab(bird, ());"), "# }")]
            #[expect(private_bounds, reason = "only SDK component bundles are valid prefab requirements")]
            pub fn prefab<N: Fields>(mut self, name: crate::Prefab<N>, definition: impl Into<crate::PrefabDef>) -> Self {
                self.$description.prefabs.push(Authored::new(name, definition.into()));
                self
            }

            #[doc = example!("Register a component absent from all rule signatures.", "# #[derive(Component)] struct Rock;", concat!("# let builder = ", $builder, ";"), "let _builder = builder.component::<Rock>();")]
            pub fn component<T: Component>(mut self) -> Self {
                let column = Column::of::<T>();
                if !self
                    .$description
                    .columns
                    .iter()
                    .any(|known| known.key == column.key)
                {
                    self.$description.columns.push(column);
                }
                self
            }

            #[doc = example!("Set the maximum number of live entities.", concat!("# let builder = ", $builder, ";"), "let _builder = builder.max_entities(64);")]
            pub fn max_entities(mut self, capacity: u32) -> Self {
                self.$description.capacity = capacity;
                self
            }

            #[doc = example!("Choose how a 3D game's scenes are drawn. It has `Look::standard()` unless set, and a 2D game that sets one is refused.", concat!("# let builder = ", $builder, ";"), "let _builder = builder.look(Look::standard().reflections(false));")]
            #[cfg_attr(feature = "dev", track_caller)]
            pub fn look(mut self, look: crate::Look) -> Self {
                self.$description.look = Some(look);
                #[cfg(feature = "dev")]
                {
                    self.$description.look_made = crate::made::Made::here();
                }
                self
            }

            #[doc = example!("Choose how the interface looks: every panel, button, prompt, bar and line of text. It has `Theme::new()` unless set.", concat!("# let builder = ", $builder, ";"), "let _builder = builder.theme(Theme::new().corner(4.0));")]
            pub fn theme(mut self, theme: crate::Theme) -> Self {
                self.$description.theme = theme;
                self
            }

            #[doc = example!("Set the number of ticks per simulated second.", concat!("# let builder = ", $builder, ";"), "let _builder = builder.tick_rate(30);")]
            pub fn tick_rate(mut self, hz: u32) -> Self {
                self.$description.rate = hz;
                self
            }
        }

        impl GamePart<$game> for RulesModule {
            fn apply(self, mut game: $game) -> $game {
                game.$description.labels=Arc::new(crate::ids::model::Names::from_literals(self.names));
                game.$description.rules_module = Some(self);
                game
            }
        }
    };
}

settings!(NewGame, 0, "Game::new(\"Example\")");
settings!(
    Game,
    description,
    "Game::new(\"Example\").scene(|_: &mut Scene| {})"
);

#[doc = example!("Fixtures for a headless game test.", "let setup: thrum::TestSetup = Game::new(\"Example\").scene(|_: &mut Scene| {}).test_setup();", "let _game = setup.seed(17).start().unwrap();")]
#[must_use]
pub struct TestSetup {
    settings_path: Option<std::path::PathBuf>,
    effects_dir: Option<std::path::PathBuf>,
    game: Game,
    seed: u64,
    history_ticks: NonZeroUsize,
}

impl TestSetup {
    /// Add an authored record in memory for a windowless test.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy { speed: Num }
    /// let game = Game::new("Arena").scene(|_: &mut Scene| {}).test_setup()
    ///     .with_content("bat", Enemy { speed: num(4.0) }).start().unwrap();
    /// assert_eq!(game.content(test_id::<Enemy>("bat")).unwrap().speed, 4);
    /// ```
    pub fn with_content<T: crate::ContentType>(
        mut self,
        name: impl Into<String>,
        value: T,
    ) -> Self {
        self.game
            .description
            .fixtures
            .push(crate::content::Fixture::of(name.into(), value));
        self
    }

    /// Retain this many ticks for rewinding and replay in the test.
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    /// use thrum::{Game, Scene};
    /// let setup = Game::new("Arena").scene(|_: &mut Scene| {}).test_setup();
    /// let _game = setup.history_ticks(NonZeroUsize::new(8).unwrap()).start().unwrap();
    /// ```
    pub fn history_ticks(mut self, count: NonZeroUsize) -> Self {
        self.history_ticks = count;
        self
    }

    #[doc = example!("Choose the seed used by Random in this test.", "let _game = Game::new(\"Example\").scene(|_: &mut Scene| {})", "    .test_setup().seed(17).start().unwrap();")]
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    #[doc = example!("Use an isolated machine settings file for the windowless game.", "let setup = Game::new(\"Arena\").scene(|_: &mut Scene| {}).test_setup();", "let _setup = setup.settings_file(\"settings.json\");")]
    pub fn settings_file(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.settings_path = Some(path.into());
        self
    }

    /// Load `*.effect.ron` files from `path` for a windowless test.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _setup = Game::new("Room")
    ///     .scene(|_: &mut Scene| {})
    ///     .test_setup()
    ///     .__effects_dir(std::env::temp_dir());
    /// ```
    #[doc(hidden)]
    pub fn __effects_dir(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.effects_dir = Some(path.into());
        self
    }

    #[doc = example!("Start this test with the configured fixtures.", "let setup = Game::new(\"Example\").scene(|_: &mut Scene| {}).test_setup();", "let _game = setup.start().unwrap();")]
    /// # Errors
    /// The description or its initial scene is invalid.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(unused_mut, reason = "only a native test has a settings file")
    )]
    pub fn start(mut self) -> Result<TestGame> {
        let first = (self.game.first)();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &self.settings_path {
            self.game
                .begin_with(&crate::save::file::KeptFile::at(path.clone()));
        }
        #[cfg_attr(
            target_arch = "wasm32",
            expect(unused_mut, reason = "only a native test has a settings file")
        )]
        let mut game = self.game.start(first, self.seed, self.history_ticks)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = self.effects_dir {
            let loaded = crate::frame::particle::load_effects_from_dir(&dir)?;
            game.install_effects(loaded);
        }
        if let Some(path) = self.settings_path {
            // A player's bindings and look settings are kept beside the machine's settings.
            #[cfg(not(target_arch = "wasm32"))]
            {
                use crate::save::file::KeptFile;
                let bindings = path.with_extension("bindings.json");
                game.use_bindings(KeptFile::at(bindings).in_a_test());
                game.use_settings(KeptFile::at(path).in_a_test())?;
            }
            #[cfg(target_arch = "wasm32")]
            drop(path);
        }
        Ok(game)
    }
}

/// One deterministic world. A history always belongs to the runtime and permissions that produced it.
struct WorldRun {
    global_resources: crate::runtime::Resources,
    runtime: GameRuntime<Authority>,
    authority: Authority,
    candidate: Candidate,
    history: RuntimeHistory<AuthorityState, TickInputs>,
    manual_names: RuleNames,
    history_ticks: NonZeroUsize,
}

/// A run has one home. A native rules trip moves its box to the worker,
/// leaving the presentation free to read only published facts.
struct WorldSeat(Option<Box<WorldRun>>);

impl std::ops::Deref for WorldSeat {
    type Target = WorldRun;
    fn deref(&self) -> &WorldRun {
        self.0
            .as_deref()
            .expect("join the rules trip before querying live state")
    }
}

impl std::ops::DerefMut for WorldSeat {
    fn deref_mut(&mut self) -> &mut WorldRun {
        self.0
            .as_deref_mut()
            .expect("join the rules trip before mutating live state")
    }
}

/// Immutable facts shared by a test and a bot. No edit, history or advance capability.
struct Queries<'a> {
    state: &'a AuthorityState,
    runtime: &'a GameRuntime<Authority>,
    bindings: &'a Bindings,
    program: &'a Program,
    seats: &'a [RosterChange],
}

/// One turn of a playtest bot, before input is admitted.
///
/// Only its own controls, inbox and random stream can change.
///
/// ```
/// fn wait(turn: thrum::BotTurn<'_>) -> thrum::Result {
///     let _tick = turn.committed_tick();
///     Ok(())
/// }
/// ```
pub struct BotTurn<'a> {
    queries: Queries<'a>,
    controls: TestPlayer<'a>,
    inbox: &'a mut EventBuffers,
    random: &'a mut crate::Random,
}

/// Output from one committed simulation tick.
///
/// ```
/// fn report(game: &mut thrum::TestGame) -> thrum::Result<thrum::StepReport> {
///     game.step_report()
/// }
/// ```
#[derive(Debug)]
pub struct StepReport {
    /// The tick that committed. An output warning is never a request to repeat that tick.
    ///
    /// ```
    /// fn tick(report: &thrum::StepReport) -> u64 { report.committed }
    /// ```
    pub committed: u64,
    /// Failed output, including a frame that could not be heard or a file that could not be written.
    ///
    /// ```
    /// fn clean(report: &thrum::StepReport) -> bool { report.output_warnings.is_empty() }
    /// ```
    pub output_warnings: Vec<String>,
}

/// The recording and playback cursors for one branch of this run.
struct RecordingState {
    displaced: recording::Displaced,
    #[cfg(feature = "dev")]
    trace_live: Option<Box<recording::live::Live>>,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    trace_session: Option<recording::trace::Session>,
    screen_events: Vec<observation::Observation>,
    recording: Option<Recording>,
    /// Changes made to the world between ticks, which are no input of a recording.
    #[cfg(feature = "dev")]
    edits: u64,
    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    recorded_file: Option<recording::Stream>,
    replay_finished: bool,
    /// Who a recorded play is shown to.
    audience: recording::Audience,
    playback: Option<recording::Playback>,
    #[cfg(feature = "dev")]
    carried: Option<recording::carried::Carried>,
    initial_digest: Option<u64>,
    initial_entry: Option<recording::Start>,
    initial_image: Option<reload::ReloadImage>,
}

/// Coordinates progress and the next restore for this run.
struct SaveCoordinator {
    storage: save::Storage,
    restore: Option<save::Transfer>,
}

/// Owns admission, rewind, persistence and the mode in which a world advances.
struct RunSession {
    outputs: TripOutputs,
    #[cfg(feature = "multiplayer")]
    unconfirmed: session::UnconfirmedGuessRing<EventBuffers>,
    mode: SessionMode,
    inbox: EventBuffers,
    restart_warning: Option<String>,
    /// The scene entry whose standing 3D level this code's own was refused in place of, and the
    /// level the standing one was last brought up to.
    #[cfg(feature = "dev")]
    level_behind: Option<(u64, Vec<u8>)>,
    /// What a tool held in the game before this one, until its link attaches here.
    #[cfg(feature = "dev")]
    held_before: Vec<dev::holds::Held>,
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    dev_entry: Option<fn() -> Game>,
    reload_outcome: Option<reload::ReloadOutcome>,
    pending_commands: Vec<crate::input::command::Message>,
    inputs: TickInputs,
    sampler: input::Sampler,
    input_scene: Option<u64>,
    /// The pads a test or a tool plugged in, beside those of the machine.
    pretended: Vec<(crate::PadId, crate::__derive::PadReading)>,
    pads_made: u64,
    hosted: bool,
    settings_storage: crate::settings::Storage,
    bindings_store: crate::save::file::KeptFile,
    #[cfg(feature = "multiplayer")]
    match_screen: Option<multiplayer::MatchScreen>,
    #[cfg(feature = "multiplayer")]
    connection: multiplayer::screen::MatchConnection,
    #[cfg(feature = "dev")]
    dev_link: Option<Box<crate::dev::Connection>>,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    dev_access: dev::Access,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pending_match_settings: std::collections::VecDeque<(ValueRef, u64)>,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    in_flight_setting_replies: std::collections::VecDeque<Option<u64>>,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pending_match_edits: std::collections::VecDeque<(recording::DevEdit, u64)>,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    in_flight_edit_replies: std::collections::VecDeque<u64>,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    match_network: dev::MatchNetworkState,
    #[cfg(feature = "dev")]
    dev_key: Option<crate::Key>,
    world: WorldSeat,
    record: RecordingState,
    saves: SaveCoordinator,
}

/// Validated declarations and stateless callbacks shared by runs of one installed game.
struct GameDefinition {
    program: Arc<Program>,
    blueprint: thrum_core::sim::RuntimeBlueprint<Authority>,
    defaults: crate::runtime::Resources,
    persisted: Arc<[save::Persisted]>,
    #[cfg(feature = "multiplayer")]
    lobby_checkpoint: Option<multiplayer::lobby::Continue>,
    #[cfg(not(thrum_flat))]
    assets: assets::Assets,
    #[cfg(feature = "dev")]
    dev_key: Option<crate::Key>,
    local_settings: Vec<crate::settings::Local>,
    effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    players: LocalPlayers,
    look: crate::Look,
    visible: bool,
    reads_events: bool,
    /// Includes every registered scene and the globals, even before a scene is entered.
    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    weather: bool,
    #[cfg(not(thrum_flat))]
    art: Art,
    /// What startup diagnostics, the loading screen and match messages call the game.
    name: String,
    /// The line that names the game's look.
    #[cfg(feature = "dev")]
    look_made: crate::made::Made,
    rules_digest: Option<&'static str>,
    /// Entry points for this build, including the files a listener can load.
    #[cfg(any(
        feature = "sound",
        all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_arch = "wasm32")
        )
    ))]
    rules_module: Option<RulesModule>,
    capacity: usize,
    captures: Vec<save::Capture>,
    frames: FrameTable,
    views: Vec<screen::SceneView>,
    /// How the interface looks.
    theme: crate::Theme,
    shared_settings: Vec<crate::settings::Shared>,
    #[cfg(feature = "multiplayer")]
    multiplayer: Option<Multiplayer>,
    #[cfg(feature = "multiplayer")]
    match_identity: Option<thrum_core::sim::RuleSetIdentity>,
    #[cfg(feature = "multiplayer")]
    lobby_start: Option<ValueRef>,
    #[cfg(feature = "multiplayer")]
    lobby_selector: Option<multiplayer::lobby::SetupSelector>,
}

/// Two live endpoints and one reverse identity index for every local viewer.
struct PublishedPair {
    current: crate::runtime::PublishedWorld,
    previous: Option<crate::runtime::PublishedWorld>,
    slots: thrum_core::sim::PublicationIndex,
}

impl PublishedPair {
    fn new(world: crate::runtime::PublishedWorld) -> Self {
        Self {
            slots: thrum_core::sim::PublicationIndex::new(Arc::clone(&world.page)),
            previous: None,
            current: world,
        }
    }
    fn accept(&mut self, world: crate::runtime::PublishedWorld) {
        self.slots.advance(Arc::clone(&world.page));
        if Arc::ptr_eq(&self.current.page, &world.page) {
            self.current = world;
        } else {
            self.previous = Some(std::mem::replace(&mut self.current, world));
        }
    }
}

/// What an extractor may see. The index, page, hierarchy, resources and
/// animation clock all belong to one publication, even while the world runs.
#[derive(Clone, Copy)]
struct PublishedView<'a> {
    definition: &'a GameDefinition,
    presentation: &'a Presentation,
}

impl TestGame {
    fn published_view(&self) -> PublishedView<'_> {
        PublishedView {
            definition: &self.definition,
            presentation: &self.presentation,
        }
    }
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
/// Inputs captured once at scene preparation or reload. No bindings,
/// worker executor or borrow of live simulation state escapes the host.
#[derive(Clone, Copy)]
struct RenderSetup<'a> {
    view: PublishedView<'a>,
    crew: CrewPolicy,
    cars: bool,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl TestGame {
    fn render_setup(&self) -> RenderSetup<'_> {
        RenderSetup {
            view: self.published_view(),
            crew: self.session.world.runtime.crew_policy(),
            cars: self.definition.art.cars,
        }
    }
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl<'a> PublishedView<'a> {
    fn page(self) -> &'a thrum_core::sim::PublicationPage {
        self.presentation.published.slots.page()
    }

    fn state(self) -> &'a crate::runtime::PublishedContext {
        &self.presentation.published.current.context
    }

    fn tick(self) -> u64 {
        self.state()
            .pause
            .as_ref()
            .map_or_else(|| self.page().id().tick, |pause| pause.game_tick)
    }

    #[cfg(not(thrum_flat))]
    fn viewers(self) -> &'a [ViewerScreen] {
        &self.presentation.viewers
    }
}

/// All the dependencies available while a picture is being made.
/// The session admits the completed submission once the driver is gone.
struct FrameDriver<'a> {
    viewer: usize,
    definition: &'a GameDefinition,
    presentation: &'a mut Presentation,
    hosted: bool,
}

/// The sights, sounds and feedback of one display. A redraw cannot advance the world.
struct Presentation {
    /// Screen selected by the renderer while sampling one display.
    #[cfg(thrum_play)]
    eye_index: usize,
    #[cfg(not(thrum_flat))]
    turns: Vec<input::ViewTurn>,
    published: PublishedPair,
    saves: save::SaveView,
    /// What a person or an agent set of the scenes' sky, camera and look.
    #[cfg(feature = "dev")]
    tuned: dev::tuned::Tuned,
    /// A picture follows each tick, so that its sounds are heard.
    #[cfg(feature = "sound")]
    listening: bool,
    /// How a 3D game's pictures are drawn. A 2D game's are not.
    look: crate::Look,
    effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    /// What the maker was told that nothing shows.
    idle: idle::Idle,
    test_picture_discarded: bool,
    frames_events: Option<EventRing>,
    viewers: Vec<ViewerScreen>,
    local_settings: Vec<crate::settings::Local>,
    /// Where everything stood a tick before the one a world played ahead is on its way back to.
    #[cfg(feature = "multiplayer")]
    passed: Option<multiplayer::ahead::Places>,
}

#[doc = harness_example!("The headless game harness, stepped by a test without a window.", "let _: &mut thrum::TestGame = &mut game;", "game.step().unwrap();")]
pub struct TestGame {
    session: RunSession,
    definition: Arc<GameDefinition>,
    presentation: Presentation,
}

impl TestGame {
    pub(super) fn install_effects(
        &mut self,
        effects: std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>,
    ) {
        if effects.is_empty() {
            return;
        }
        self.presentation.effects = Arc::new(effects);
        let particles_setting =
            crate::settings::Local::of::<crate::frame::particle::Particles>(For::Player);
        if !self
            .presentation
            .local_settings
            .iter()
            .any(|local| local.kind == particles_setting.kind)
        {
            self.presentation.local_settings.push(particles_setting);
            particles_setting.install(&mut self.presentation.viewers[0]);
        }
    }

    /// Read the fixed collision and marks of the committed scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.level2d().piece_count(), 0);
    /// ```
    pub fn level2d(&self) -> crate::Level2d<'_> {
        let state = &self.session.world.authority.state;
        crate::Level2d::view(
            &state.environment.level_built.0,
            &[],
            state.environment.level.count(),
            None,
            crate::Num::ratio(1, u64::from(self.definition.program.rate())),
        )
    }

    /// Read the fixed 3D collision and marks of the committed scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// let game = Game::new("Field")
    ///     .scene(|scene: &mut Scene| { scene.ground(Ground::flat().on(GROUND)); })
    ///     .test().unwrap();
    /// assert_eq!(game.level3d().ground_height(3, 4), Some(Num::ZERO));
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn level3d(&self) -> crate::Level3d<'_> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .level3d()
    }

    /// Count the fixed collision builds during this test run.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.level_builds(), 0);
    /// ```
    pub fn level_builds(&self) -> u64 {
        let flat = self.session.world.candidate.derived.level_cache.builds();
        #[cfg(not(thrum_flat))]
        let flat = flat + self.session.world.candidate.derived.level3d_cache.builds();
        flat
    }

    /// Read a record from the same immutable content a rule sees.
    ///
    /// # Errors
    /// The ID does not resolve in the game's content or the test fixtures.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// fn enemy(game: &thrum::TestGame, id: Id<Enemy>) -> Result<&Enemy> { game.content(id) }
    /// ```
    pub fn content<T: crate::ContentType>(&self, id: crate::Id<T>) -> Result<&T> {
        self.definition
            .program
            .content
            .read()
            .by_id(id)
            .ok_or_else(|| {
                Error::refused(
                    "T0602",
                    type_name::<T>(),
                    format!("no record for {id:?}"),
                    "Use a declared ID or add the fixture with TestSetup::with_content.",
                )
            })
    }

    /// Change shared settings between ticks in this test.
    ///
    /// # Errors
    /// The setting is unregistered or has an invalid value.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Settings)] struct Feel { #[toggle] assist: bool }
    /// let mut game = Game::new("Room").settings::<Feel>().scene(|_: &mut Scene| {}).test().unwrap();
    /// game.set_settings(Feel { assist: true }).unwrap();
    /// ```
    pub fn set_settings<T: crate::Settings>(&mut self, value: T) -> Result {
        value.validate()?;
        self.set_resource(value)
    }

    /// Turn the pause switch on at the next step.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.pause();
    /// game.step().unwrap();
    /// ```
    pub fn pause(&mut self) {
        self.request_pause(crate::runtime::PauseAsk::Switch(true));
    }

    /// Turn the pause switch off at the next step. The game's clock resumes
    /// unless a pausing modal is still open.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.pause();
    /// game.step().unwrap();
    /// game.unpause();
    /// game.step().unwrap();
    /// ```
    pub fn unpause(&mut self) {
        self.request_pause(crate::runtime::PauseAsk::Switch(false));
    }

    /// Queue a local pause request. Alone it is that of the player whose window this is; in a match
    /// the host admits it for the seat it came from.
    pub(crate) fn request_pause(&mut self, ask: crate::runtime::PauseAsk) {
        self.request_pause_for(self.first_here(), ask);
    }

    fn request_pause_for(&mut self, player: crate::Player, ask: crate::runtime::PauseAsk) {
        // Keep one overflow request so admission can report the refusal once.
        if self.session.inputs.pause.len() > TickInputs::MAX_PAUSES {
            return;
        }
        self.session
            .inputs
            .pause
            .push(crate::runtime::PauseRequest { player, ask });
    }

    #[doc = harness_example!("Advance the game by one tick.", "game.step().unwrap();", "assert_eq!(game.events::<Point>(), [Point]);")]
    /// # Errors
    /// A rule or transition refused the tick.
    pub fn step(&mut self) -> Result {
        self.step_report().map(drop)
    }

    /// The oldest unanswered offer of this type for a player.
    ///
    /// ```
    /// let game = thrum::Game::new("Trades").scene(|_: &mut thrum::Scene| {}).test()?;
    /// assert!(game.offer::<u32>(thrum::Player::FIRST).is_none());
    /// # Ok::<(), thrum::Error>(())
    /// ```
    pub fn offer<T: Data>(&self, player: crate::Player) -> Option<crate::Pending<T>> {
        self.session.world.authority.state.offers.pending(player)
    }

    /// Read the current players.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.players().host(), Player::FIRST);
    /// ```
    pub fn players(&self) -> crate::Players<'_> {
        crate::Players(&self.session.world.authority.state.players.roster)
    }

    /// Admit a person in the next tick and return the reserved identity.
    ///
    /// # Errors
    /// All seats are occupied by people.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// let player = game.join().unwrap();
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(player), PlayerStatus::Here);
    /// ```
    pub fn join(&mut self) -> Result<crate::Player> {
        self.reserve_player(false)
    }

    /// Admit a bot in the next tick and return the reserved identity.
    ///
    /// # Errors
    /// All seats are occupied.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// let bot = game.add_bot().unwrap();
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(bot), PlayerStatus::Bot);
    /// ```
    pub fn add_bot(&mut self) -> Result<crate::Player> {
        self.reserve_player(true)
    }

    fn reserve_player(&mut self, bot: bool) -> Result<crate::Player> {
        let mut roster = self.input_roster();
        let limit = self
            .session
            .world
            .candidate
            .seat_limit
            .unwrap_or(FIRST_SEATS);
        let seat = if bot {
            roster.bot_seat([false; SEAT_COUNT], limit)
        } else {
            roster.person_seat(limit)
        }
        .ok_or_else(|| {
            Error::refused(
                "T0506",
                "player roster",
                "the game is full",
                "Wait for a seat to become free.",
            )
        })?;
        self.session
            .inputs
            .roster
            .push(RosterChange::Join { seat, bot });
        Ok(roster.enter(seat, bot))
    }

    fn input_roster(&self) -> Roster {
        let mut roster = self.session.world.authority.state.players.roster.clone();
        for change in &self.session.inputs.roster {
            change.preview(&mut roster);
        }
        roster
    }

    /// Have this player leave in the next tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.leave(Player::FIRST);
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(Player::FIRST), PlayerStatus::Gone);
    /// ```
    pub fn leave(&mut self, player: crate::Player) {
        self.session.inputs.roster.push(RosterChange::Leave(player));
    }

    /// Have this player go away in the next tick, retaining their seat.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.away(Player::FIRST);
    /// game.step().unwrap();
    /// assert!(matches!(game.players().status(Player::FIRST), PlayerStatus::Away { .. }));
    /// ```
    pub fn away(&mut self, player: crate::Player) {
        self.session.inputs.roster.push(RosterChange::Away(player));
    }

    /// Have this player return to their seat in the next tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.away(Player::FIRST);
    /// game.step().unwrap();
    /// game.back(Player::FIRST);
    /// game.step().unwrap();
    /// assert_eq!(game.players().status(Player::FIRST), PlayerStatus::Here);
    /// ```
    pub fn back(&mut self, player: crate::Player) {
        self.session.inputs.roster.push(RosterChange::Back(player));
    }

    /// Read this player's current character.
    ///
    /// # Errors
    /// The player is still joining, has no character, or has left.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.character(Player::FIRST).is_err());
    /// ```
    pub fn character(&self, player: crate::Player) -> Result<Entity> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .character(player)
    }

    /// Re-admit one retained tick after rewinding.
    ///
    /// # Errors
    /// A retained input or rule refused the replayed tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.step().unwrap();
    /// let before = game.digest();
    /// game.rewind(1).unwrap();
    /// assert!(game.replay_next().unwrap());
    /// assert_eq!(game.digest(), before);
    /// ```
    pub fn replay_next(&mut self) -> Result<bool> {
        let stepped = self.session.world.replay_next(&mut self.session.outputs)?;
        if stepped {
            let mut committed = self.session.outputs.take();
            self.collect_step_events(&mut committed);
            self.settle_seats();
            self.settle_replay(&committed.save_requests);
            self.session.outputs.recycle(committed);
            self.rejoin_recording();
            self.session
                .sampler
                .resume(&self.session.world.authority.state.players.input);
            self.sync_input_state();
            #[cfg(feature = "dev")]
            self.publish_dev_tick();
        }
        Ok(stepped)
    }

    // A replay, like a replica, steps the input it was given. It must not
    // sample the screen, read the local save slot, or re-admit commands.
    fn step_admitted(&mut self, input: &TickInputs) -> Result {
        #[cfg(feature = "multiplayer")]
        let publish = !self.presentation.viewers[0].prediction.whole.on();
        #[cfg(not(feature = "multiplayer"))]
        let publish = true;
        #[cfg(feature = "multiplayer")]
        let checkpoints = matches!(self.session.mode, SessionMode::MatchHost { .. });
        #[cfg(not(feature = "multiplayer"))]
        let checkpoints = false;
        self.session.world.advance(
            AdmittedInput::check(input)?,
            publish,
            CommitPolicy {
                checkpoints,
                digest: false,
            },
            &mut self.session.outputs,
        )?;
        let mut committed = self.session.outputs.take();
        self.collect_step_events(&mut committed);
        if checkpoints {
            self.save_committed_requests(&committed.save_requests);
        }
        self.session.outputs.recycle(committed);
        self.sync_input_state();
        Ok(())
    }

    fn collect_step_events(&mut self, committed: &mut CommittedTickRecord) {
        self.record_offer_notices();
        #[cfg(feature = "multiplayer")]
        let ahead = self.presentation.viewers[0].prediction.whole.on();
        #[cfg(not(feature = "multiplayer"))]
        let ahead = false;
        if ahead {
            #[cfg(feature = "multiplayer")]
            self.show_confirmed_tick(committed);
        } else {
            if committed.entering {
                self.presentation
                    .finish_scene(&self.definition, self.session.hosted);
            }
            if let Some(published) = committed.published.take() {
                self.presentation.published.accept(published);
            }
            self.presentation.accept_pose_cuts(&committed.pose_cuts);
            #[cfg(not(thrum_flat))]
            self.sample_figures();
            self.collect_frame_events(committed);
        }
        let read = self
            .session
            .mode
            .deliver(committed.fresh_emissions.lengths());
        if !self.session.hosted && read {
            self.session.inbox.collect(&mut committed.fresh_emissions);
        }
    }

    fn record_pose_cuts(&mut self) {
        self.presentation.accept_pose_cuts(
            self.session
                .world
                .authority
                .state
                .hierarchy
                .cuts
                .identities(),
        );
    }

    fn collect_frame_events(&mut self, sent: &CommittedTickRecord) {
        let Some(events) = &mut self.presentation.frames_events else {
            return;
        };
        let tick = sent.endpoint.tick();
        if sent.entering {
            #[cfg(feature = "multiplayer")]
            self.presentation.viewers[0].predicted_events.reset();
            let before = events.counts_through(tick.checked_sub(1));
            for callback in &self.definition.frames[self.session.world.authority.state.stage.scene]
            {
                for screen in &mut self.presentation.viewers {
                    callback.enter_scene(screen, tick, &before);
                }
            }
        }
        let skip = sent.unseen_from();
        let capacity = self.definition.program.rate() as usize;
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &sent.control_emissions {
            let ahead = &self.presentation.viewers[0].predicted_events;
            let news =
                |kind, index| index >= skip(kind) && ahead.is_news(tick, ranges, kind, index);
            events.push(
                tick,
                capacity,
                &sent.fresh_emissions,
                &sent.answered,
                &sent.departed,
                Keep::News(&news),
            );
            let screen = &mut self.presentation.viewers[0].predicted_events;
            screen.confirm(tick);
            if screen.early {
                screen.certain(&sent.fresh_emissions, skip);
            }
            return;
        }
        events.push(
            tick,
            capacity,
            &sent.fresh_emissions,
            &sent.answered,
            &sent.departed,
            Keep::After(&skip),
        );
    }

    #[doc = harness_example!("Advance the game by the requested number of ticks.", "game.step_ticks(3).unwrap();", "assert_eq!(game.events::<Point>().len(), 3);")]
    /// # Errors
    /// A rule or transition refused one of the ticks.
    pub fn step_ticks(&mut self, count: u64) -> Result {
        for _ in 0..count {
            self.step()?;
        }
        Ok(())
    }

    #[doc = harness_example!("Advance through the requested time without waiting on a clock.", "game.step_for(seconds(2)).unwrap();", "assert_eq!(game.events::<Point>().len(), 2);")]
    /// # Errors
    /// A rule or transition refused one of the ticks.
    pub fn step_for(&mut self, time: Seconds) -> Result {
        self.step_ticks(time.ticks(self.definition.program.rate()))
    }

    #[doc = harness_example!("Advance to the first state accepted by the predicate, within the time limit.", "let start = game.digest();", "game.step_until(seconds(2), |game| Ok(game.digest() != start)).unwrap();")]
    /// # Errors
    /// The predicate was unsatisfied before the limit, or a rule or the predicate refused.
    pub fn step_until(
        &mut self,
        limit: Seconds,
        mut condition: impl FnMut(&Self) -> Result<bool>,
    ) -> Result {
        if condition(self)? {
            return Ok(());
        }
        for _ in 0..limit.ticks(self.definition.program.rate()) {
            self.step()?;
            if condition(self)? {
                return Ok(());
            }
        }
        Err(Error::refused(
            "T0501",
            format!("tick {}", self.session.world.runtime.tick()),
            "the step_until predicate was false at the time limit",
            "Check the predicate or allow more simulated time.",
        ))
    }

    #[doc = harness_example!("Return to an earlier tick in the test's retained history.", "let start = game.digest();", "game.step().unwrap();", "game.rewind(1).unwrap();", "assert_eq!(game.digest(), start);")]
    /// # Errors
    /// The requested tick is outside the retained history.
    pub fn rewind(&mut self, ticks: usize) -> Result {
        self.session.saves.storage.check_rewind()?;
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        if self.session.record.recorded_file.is_some() {
            return Err(Error::invalid(
                "recording",
                "cannot rewind a live recording",
            ));
        }
        crate::fault::quietly(|| self.session.world.rewind(ticks))?;
        let tick = self.session.world.runtime.tick();
        if let Some(recording) = &mut self.session.record.recording {
            if recording.first_tick() > tick {
                self.restart_recording_after_change()?;
            } else {
                self.session.record.displaced.rewind(
                    recording,
                    tick,
                    self.session.world.history_ticks.get(),
                );
            }
        }
        self.session.pending_commands.clear();
        self.session.inputs = TickInputs::default();
        self.session.record.screen_events.clear();
        let screen = &mut self.presentation.viewers[0];
        screen.submission.outbox.get_mut().clear();
        screen.submission.replies.get_mut().clear();
        screen.submission.asked_options.get_mut().clear();
        screen.submission.requested_pause.set(None);
        self.session
            .saves
            .storage
            .rewind(&self.session.world.authority.state, tick)?;
        self.session.saves.restore = None;
        self.presentation.viewers[0].reset_pose_cuts();
        self.presentation.viewers[0]
            .speaker
            .get_mut()
            .drop_travelling();
        self.presentation.viewers[0].drop_kicks();
        self.publish_screen_page();
        self.record_pose_cuts();
        self.session.inbox.clear();
        if let Some(events) = &mut self.presentation.frames_events {
            let tick = self.session.world.runtime.tick();
            let lost_counts = events.truncate(tick);
            let restored = events.counts_through(Some(tick));
            for callback in self.definition.frames.iter().flatten() {
                for screen in &mut self.presentation.viewers {
                    callback.rewind(screen, tick, &restored, lost_counts);
                }
            }
        }
        *self.presentation.viewers[0]
            .submission
            .requested_scene
            .get_mut() = None;
        self.session
            .sampler
            .resume(&self.session.world.authority.state.players.input);
        self.settle_seats();
        self.sync_input_state();
        Ok(())
    }

    #[doc = harness_example!("Count layer index builds during this test.", "assert_eq!(game.space_index_builds(), 0);")]
    /// # Panics
    /// Only if an internal space update panicked while holding its lock.
    pub fn space_index_builds(&self) -> u64 {
        let flat = self
            .session
            .world
            .candidate
            .derived
            .space
            .lock()
            .expect("test space")
            .builds();
        #[cfg(not(thrum_flat))]
        let flat = flat
            + self
                .session
                .world
                .candidate
                .derived
                .space3d
                .lock()
                .expect("test space")
                .builds();
        flat
    }

    #[doc(hidden)]
    /// Count the places worked out for things on or under a parent, by every game of this thread.
    /// A chain costs a few for each of its links in a tick or a picture, however long it is.
    ///
    /// ```
    /// use thrum::{TestGame, prelude::*};
    /// let mut game = Game::new("Loose").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.spawn((Transform2d::ORIGIN,)).unwrap();
    /// let before = TestGame::attached_places();
    /// game.step().unwrap();
    /// assert_eq!(TestGame::attached_places(), before);
    /// ```
    pub fn attached_places() -> usize {
        crate::entity::family::places_worked()
    }

    /// Count builds of one layer's spatial grid during this test.
    ///
    /// # Panics
    /// Only if an internal space update panicked while holding its lock.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Arena").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.space_layer_builds(Layer::new("walls")), 0);
    /// ```
    pub fn space_layer_builds(&self, layer: crate::Layer) -> u64 {
        let flat = self
            .session
            .world
            .candidate
            .derived
            .space
            .lock()
            .expect("test space")
            .layer_builds(layer);
        #[cfg(not(thrum_flat))]
        let flat = flat
            + self
                .session
                .world
                .candidate
                .derived
                .space3d
                .lock()
                .expect("test space")
                .layer_builds(layer);
        flat
    }

    #[doc = harness_example!("Digest the committed world and its resources.", "let start = game.digest();", "game.set_resource(Score(2)).unwrap();", "assert_ne!(game.digest(), start);")]
    /// # Panics
    /// Only if an engine registration invariant is broken.
    pub fn digest(&self) -> u64 {
        self.session
            .world
            .runtime
            .world_digest(&self.session.world.authority.state, |_, _| {})
            .expect("all SDK columns have canonical encoding")
    }

    #[doc = harness_example!("Spawn a tuple of components at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.alive(entity));")]
    /// # Errors
    /// The bundle is invalid or the world is full.
    /// # Panics
    /// Only if an internal harness rule is invoked more than once.
    pub fn spawn(&mut self, bundle: impl Spawn) -> Result<Entity> {
        let mut bundle = Some(bundle);
        self.run(move |mut entities: Entities<'_>| {
            entities.spawn(bundle.take().expect("rule runs once"))
        })
    }

    #[doc = harness_example!("Despawn this entity at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.despawn(entity).unwrap());", "assert!(!game.alive(entity));")]
    /// # Errors
    /// The edit was refused.
    pub fn despawn(&mut self, entity: Entity) -> Result<bool> {
        self.run(move |mut entities: Entities<'_>| entities.despawn(entity))
    }

    #[doc = harness_example!("Set a component at the current tick.", "let entity = game.spawn((Health(3),)).unwrap();", "game.set(entity, Health(5)).unwrap();", "assert_eq!(game.get::<Health>(entity).unwrap().0, 5);")]
    /// # Errors
    /// The entity is gone or the component value was refused.
    /// # Panics
    /// Only if an internal harness rule is invoked more than once.
    pub fn set<T: crate::data::WritableComponent>(&mut self, entity: Entity, value: T) -> Result {
        self.get::<T>(entity)?;
        let mut value = Some(value);
        self.run(move |mut entities: Entities<'_>| {
            entities.insert(entity, value.take().expect("rule runs once"));
        })
    }

    #[doc = harness_example!("Read a copy of this entity's component.", "let entity = game.spawn((Health(3),)).unwrap();", "assert_eq!(game.get::<Health>(entity).unwrap().0, 3);")]
    /// # Errors
    /// The entity is gone or the component is absent.
    pub fn get<T: Component>(&self, entity: Entity) -> Result<T> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .get::<T>(entity)
    }

    #[doc = harness_example!("Read a copy of a resource in the current world.", "assert_eq!(game.resource::<Score>().unwrap().0, 0);")]
    /// # Errors
    /// The resource is absent.
    pub fn resource<T: Data>(&self) -> Result<T> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .resource::<T>()
    }

    #[doc = harness_example!("Change a registered resource at the current tick.", "game.set_resource(Score(2)).unwrap();", "assert_eq!(game.resource::<Score>().unwrap().0, 2);")]
    /// # Errors
    /// The resource is missing or the value is invalid.
    pub fn set_resource<T: Resource>(&mut self, value: T) -> Result {
        let mut value = Some(value);
        self.run(move |mut resource: ResMut<'_, T>| {
            if let Some(value) = value.take() {
                *resource = value;
            }
        })
    }

    #[doc = harness_example!("Whether this entity is still alive.", "let entity = game.spawn((Health(3),)).unwrap();", "assert!(game.alive(entity));")]
    pub fn alive(&self, entity: Entity) -> bool {
        self.session.world.runtime.handle(entity.stable()).is_some()
    }

    #[doc = harness_example!("Find all matching live entities in spawn order.", "let a = game.spawn((Health(3),)).unwrap();", "let b = game.spawn((Health(5),)).unwrap();", "assert_eq!(game.find::<With<Health>>(), [a, b]);")]
    pub fn find<F: Filter>(&self) -> Vec<Entity> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .find::<F>()
    }

    #[doc = harness_example!("Count live entities that match a filter.", "game.spawn((Health(3),)).unwrap();", "assert_eq!(game.count::<With<Health>>(), 1);")]
    pub fn count<F: Filter>(&self) -> u32 {
        u32::try_from(self.find::<F>().len()).unwrap_or(u32::MAX)
    }

    #[doc = harness_example!("Find the sole entity that matches a filter.", "let entity = game.spawn((Health(3),)).unwrap();", "assert_eq!(game.single::<With<Health>>().unwrap(), entity);")]
    /// # Errors
    /// The filter matches zero entities or more than one.
    pub fn single<F: Filter>(&self) -> Result<Entity> {
        self.session
            .world
            .queries(&self.session.inputs.roster)
            .single::<F>()
    }

    #[doc = harness_example!("Read the current phase's typed value.", "assert_eq!(game.phase::<Stage>().unwrap(), Stage::Play);")]
    /// # Errors
    /// The running scene has no phase of this type.
    pub fn phase<P: PhaseType>(&self) -> Result<P> {
        let state = &self.session.world.authority.state;
        state
            .stage
            .phase
            .and_then(|phase| {
                self.definition
                    .program
                    .names()
                    .phase_value(state.stage.scene, phase)
            })
            .cloned()
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<P>(),
                    "no phase of that type is running",
                    "Enter a scene with the requested phase type.",
                )
            })
    }

    #[doc = harness_example!("Read the value with which the running scene was entered.", "game.go_to(Finished(8)).unwrap();", "assert_eq!(game.scene::<Finished>().unwrap().0, 8);")]
    /// # Errors
    /// The requested scene is not the running scene.
    pub fn scene<S: SceneType>(&self) -> Result<S> {
        self.session
            .world
            .authority
            .state
            .stage
            .scene_value
            .as_ref()
            .and_then(|value| value.0.any().downcast_ref::<S>())
            .cloned()
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<S>(),
                    "this scene is not running",
                    "Check in_scene or enter the requested scene.",
                )
            })
    }

    #[doc = harness_example!("Whether a scene of this type is running.", "assert!(game.in_scene::<()>());", "assert!(!game.in_scene::<Finished>());")]
    pub fn in_scene<S: SceneType>(&self) -> bool {
        self.definition.program.names().scene::<S>()
            == Some(self.session.world.authority.state.stage.scene)
    }

    #[doc = harness_example!("Enter the named scene immediately, without advancing a tick.", "game.go_to(Finished(8)).unwrap();", "assert_eq!(game.scene::<Finished>().unwrap().0, 8);")]
    /// # Errors
    /// The scene is not registered or its transition was refused.
    pub fn go_to<S: SceneType>(&mut self, value: S) -> Result {
        let index = self
            .definition
            .program
            .names()
            .scene::<S>()
            .ok_or_else(|| {
                Error::refused(
                    "T0305",
                    type_name::<S>(),
                    "the requested scene was never registered",
                    "Add its description with Game::scene(..).",
                )
            })?;
        self.edit(Operation::Transition(Transition::Scene(
            index,
            Arc::new(value),
        )))
    }

    #[doc = harness_example!("Enter another phase of the running scene without advancing a tick.", "game.go_to_phase(Stage::Overtime).unwrap();", "assert_eq!(game.phase::<Stage>().unwrap(), Stage::Overtime);")]
    /// # Errors
    /// The phase does not belong to the running scene or the transition was refused.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "phase requests take a phase value like scene requests"
    )]
    pub fn go_to_phase<P: PhaseType>(&mut self, phase: P) -> Result {
        let index = self
            .definition
            .program
            .names()
            .phase(self.session.world.authority.state.stage.scene, &phase)
            .ok_or_else(|| {
                Error::refused(
                    "T0503",
                    type_name::<P>(),
                    "the running scene has no such phase",
                    "Add a phase block to the scene description.",
                )
            })?;
        self.edit(Operation::Transition(Transition::Phase(index)))
    }

    #[doc = harness_example!("Read events of this type since the preceding read.", "game.step().unwrap();", "assert_eq!(game.events::<Point>(), [Point]);", "assert!(game.events::<Point>().is_empty());")]
    pub fn events<E: Event>(&mut self) -> Vec<E> {
        self.session.inbox.take::<E>()
    }

    #[doc = harness_example!("Run one rule or closure immediately at the current tick.", "game.run(|mut score: ResMut<Score>| score.0 += 1).unwrap();", "assert_eq!(game.resource::<Score>().unwrap().0, 1);")]
    /// # Errors
    /// The rule cannot acquire its parameters, returns an error as a rule
    /// result, or proposes an invalid edit.
    ///
    /// For a rule that takes [`crate::Random`], pass the named function
    /// directly. Each call draws as that function's first run at this tick.
    ///
    /// # Panics
    /// Only if an internal harness invariant is broken.
    pub fn run<M, O: Send + 'static>(
        &mut self,
        function: impl RuleShape<M, O> + RuleFunction<M, O>,
    ) -> Result<O> {
        self.run_invocation(function.compile())
    }

    fn run_invocation<O: Send + 'static>(&mut self, mut invocation: Invocation<O>) -> Result<O> {
        invocation.name_sdk_step();
        let random_identity = invocation.random_identity()?;
        if let Some(identity) = random_identity {
            self.definition.program.rule_names.check(
                invocation.name,
                identity,
                RuleOrigin::Manual,
            )?;
            self.session
                .world
                .manual_names
                .check(invocation.name, identity, RuleOrigin::Manual)?;
        }
        self.definition
            .program
            .prepare_manual(&invocation, &self.session.world.authority.state)?;
        let output = Arc::new(Mutex::new(None));
        let result = Arc::clone(&output);
        let name = invocation.name;
        let signature = invocation.signature.clone();
        let identity = invocation.identity;
        let stream = invocation.stream;
        let invoke = move |context: &mut Context<'_, '_>, parts: &ReadContextParts<'_>| {
            let mut value = invocation.call(context, parts)?;
            let outcome: &mut dyn Any = &mut value;
            if let Some(outcome) = outcome.downcast_mut::<Result>() {
                std::mem::replace(outcome, Ok(()))?;
            }
            *result.lock().expect("manual result") = Some(value);
            Ok(())
        };
        self.edit(Operation::Manual(Invocation {
            name,
            signature,
            stream,
            identity,
            invoke: Box::new(invoke),
        }))?;
        if let Some(identity) = random_identity {
            self.session
                .world
                .manual_names
                .remember(name, identity, RuleOrigin::Manual);
        }
        Ok(output
            .lock()
            .expect("manual result")
            .take()
            .expect("manual rule ran"))
    }

    fn edit(&mut self, operation: Operation) -> Result {
        let changed = self
            .session
            .world
            .apply_edit(operation, &self.session.inputs)?;
        self.record_offer_notices();
        if matches!(
            self.session.world.candidate.transition,
            Some(Transition::Scene(..))
        ) {
            *self.presentation.viewers[0]
                .submission
                .requested_scene
                .get_mut() = None;
            self.presentation.viewers[0]
                .submission
                .requested_pause
                .set(None);
            self.session.inputs.pause.clear();
            self.presentation
                .finish_scene(&self.definition, self.session.hosted);
        }
        self.session.world.emit(
            false,
            CommitPolicy {
                digest: false,
                checkpoints: false,
            },
            &mut self.session.outputs,
        );
        let mut edit = self.session.outputs.take();
        if edit.entering {
            self.collect_frame_events(&edit);
        }
        self.session.inbox.collect(&mut edit.fresh_emissions);
        self.session.outputs.recycle(edit);
        if changed {
            self.session.world.rebaseline();
            self.sync_input_state();
            // The ring can be fully leased by readers. In that case the
            // next draw seals the same baseline when a page becomes free.
            self.publish_screen_page();
            self.record_pose_cuts();
            self.restart_recording_after_change()?;
        }
        Ok(())
    }
}

impl WorldRun {
    /// A guest may already be showing a later tick. Read the confirmed
    /// resources directly, without restoring, sampling or running a rule.
    #[cfg(feature = "multiplayer")]
    fn state_at(&self, tick: u64) -> Option<&AuthorityState> {
        let behind = self.history.latest_tick().checked_sub(tick)?;
        self.history.state_behind(usize::try_from(behind).ok()?)
    }

    /// All runs, including predictions, commit through the same history.
    /// A failed attempt can recycle scratch but cannot displace the future.
    fn advance(
        &mut self,
        input: AdmittedInput<'_>,
        publish: bool,
        policy: CommitPolicy,
        out: &mut TripOutputs,
    ) -> Result<thrum_core::sim::RuntimeEndpoint> {
        let input = input.value();
        self.candidate
            .discard_levels_before(self.history.oldest_tick());
        let result = if publish {
            self.history.step(
                &mut self.runtime,
                &mut self.authority,
                &mut self.candidate,
                input,
            )
        } else {
            self.history.step_unpublished(
                &mut self.runtime,
                &mut self.authority,
                &mut self.candidate,
                input,
            )
        };
        self.candidate.end_motion();
        result.map_err(history_error)?;
        self.emit(publish, policy, out);
        Ok(self.runtime.endpoint())
    }

    fn emit(&mut self, publish: bool, policy: CommitPolicy, out: &mut TripOutputs) {
        out.commit(
            &self.runtime,
            &self.authority,
            &mut self.candidate,
            publish,
            policy,
        );
    }

    fn replay_next(&mut self, out: &mut TripOutputs) -> Result<bool> {
        self.candidate
            .discard_levels_before(self.history.oldest_tick());
        let stepped =
            self.history
                .replay_next(&mut self.runtime, &mut self.authority, &mut self.candidate);
        self.candidate.end_motion();
        let committed = stepped.map_err(history_error)?;
        if committed {
            self.emit(
                true,
                CommitPolicy {
                    checkpoints: true,
                    digest: false,
                },
                out,
            );
        }
        Ok(committed)
    }

    fn apply_edit(&mut self, operation: Operation, input: &TickInputs) -> Result<bool> {
        // Between-tick rules can see only the committed roster, but they
        // cannot take a seat already promised for the next tick.
        for change in &input.roster {
            if let RosterChange::Join { seat, .. } = *change {
                self.candidate.reserved_seats[seat] = true;
            }
        }
        self.authority.operation = operation;
        let result = self.runtime.edit_current_if_changed(
            &mut self.authority,
            &mut self.candidate,
            |authority, candidate| authority.state != candidate.state,
        );
        self.authority.operation = Operation::Tick;
        self.candidate.reserved_seats.fill(false);
        result.map_err(operation_result)
    }

    fn rewind(&mut self, ticks: usize) -> Result {
        self.history
            .rewind(&mut self.runtime, &mut self.authority, ticks)
            .map_err(history_error)
    }

    fn publish_current(&mut self) -> bool {
        self.runtime
            .publish_current_if_available(&mut self.authority, &mut self.candidate)
    }

    fn rebaseline(&mut self) {
        self.history = RuntimeHistory::new(&self.runtime, &self.authority, self.history_ticks);
    }
}

#[cfg(test)]
mod tests;

impl Presentation {
    fn accept_pose_cuts(&mut self, cuts: &[Entity]) {
        if cuts.is_empty() {
            return;
        }
        for screen in &mut self.viewers {
            let pending = &mut screen.pending_pose_cuts;
            // If no picture runs for a long time, retired entities must not
            // accumulate in the screen's pending set.
            pending.retain(|entity| self.published.slots.handle(entity.stable()).is_some());
            // Some commits deliberately carry no page. Cuts from them must still reach a later picture.
            pending.extend(cuts.iter().copied());
        }
    }
}
