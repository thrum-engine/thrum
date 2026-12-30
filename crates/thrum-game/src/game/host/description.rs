//! Assemble one author's declarations without opening a session.
use super::scene::{SceneDescription, definition::Definition};
#[cfg(feature = "multiplayer")]
use crate::game::{Multiplayer, multiplayer};
use crate::{
    Component, Resource, Result, Scene, SceneType, TestGame,
    game::{DEFAULT_HISTORY, LocalPlayers, restart, rules_module, save, session::SessionMode},
    prefab::{Authored, Fields},
    rule::access::Column,
    runtime::ValueRef,
    scene::SceneNames,
    settings::For,
};
use std::{num::NonZeroUsize, sync::Arc};
use thrum_core::sim::CrewPolicy;

/// The module whose named functions a checked game may register.
///
/// ```standalone_crate
/// use thrum::{Game, Scene, rules_module};
/// mod rules { pub fn step() {} }
/// fn main() {
/// let _game = Game::new("Checked").add(rules_module!(crate::rules))
///     .scene(|scene: &mut Scene| scene.rules(rules::step));
/// }
/// ```
pub type RulesModule = rules_module::Declaration<fn() -> Game>;

pub(in crate::game) struct Description {
    pub(in crate::game) labels: Arc<crate::ids::model::Names>,
    #[cfg(not(thrum_flat))]
    pub(in crate::game) scenery: Result<Arc<crate::ids::scenery::SceneryCatalog>>,
    pub(in crate::game) name: String,
    pub(in crate::game) scenes: Vec<Result<(SceneNames, Definition)>>,
    pub(in crate::game) columns: Vec<Column>,
    pub(in crate::game) resources: Vec<ValueRef>,
    pub(in crate::game) prefabs: Vec<Authored>,
    pub(in crate::game) content: Vec<crate::content::Source>,
    pub(in crate::game) fixtures: Vec<crate::content::Fixture>,
    pub(in crate::game) settings: Vec<Result>,
    pub(in crate::game) local_settings: Vec<crate::settings::Local>,
    pub(in crate::game) shared_settings: Vec<crate::settings::Shared>,
    pub(in crate::game) capacity: u32,
    /// How a 3D game says its scenes are drawn, if it does.
    pub(in crate::game) look: Option<crate::Look>,
    #[cfg(feature = "dev")]
    pub(in crate::game) look_made: crate::ids::location::Made,
    pub(in crate::game) theme: crate::Theme,
    /// How many may play at one machine, if the game says.
    pub(in crate::game) local_players: Option<LocalPlayers>,
    pub(in crate::game) rate: u32,
    pub(in crate::game) library_set: usize,
    pub(in crate::game) rules_module: Option<RulesModule>,
    pub(in crate::game) persisted: Vec<save::Persisted>,
    pub(in crate::game) captures: Vec<save::Capture>,
    pub(in crate::game) save_setup: save::Setup,
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) multiplayer: Option<Multiplayer>,
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) lobby_start: Option<ValueRef>,
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) lobby_checkpoint: Option<multiplayer::lobby::Continue>,
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) lobby_setup: Option<multiplayer::lobby::SetupWire>,
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) lobby_selector: Option<multiplayer::lobby::SetupSelector>,
    #[cfg(feature = "dev")]
    pub(in crate::game) dev_key: Option<crate::Key>,
    #[cfg(feature = "dev")]
    pub(in crate::game) playtests: Vec<super::playtest::Scenario>,
}

#[doc = example!("A game described in Rust, ready to start in a test.", "let game: Game = Game::new(\"Example\").scene(|_: &mut Scene| {});")]
#[must_use]
pub struct Game {
    #[cfg(feature = "dev")]
    pub(in crate::game) diagnostics: crate::fault::Diagnostics,
    pub(in crate::game) description: Description,
    pub(in crate::game) mode: SessionMode,
    pub(in crate::game) crew: Option<CrewPolicy>,
    pub(in crate::game) first: fn() -> ValueRef,
}

/// Inputs owned by one launch. None of the live save backend, trial counters
/// or process scheduling choices enter the shared game definition.
pub(in crate::game) struct Launch {
    #[cfg(feature = "dev")]
    pub(in crate::game) diagnostics: crate::fault::Diagnostics,
    pub(in crate::game) value: ValueRef,
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(in crate::game) trial_settings: thrum_playtest::protocol::Settings,
    pub(in crate::game) setup: save::Setup,
    pub(in crate::game) crew: Option<CrewPolicy>,
    pub(in crate::game) mode: SessionMode,
}

#[doc = example!("A game before its first scene is registered.", "let game: thrum::NewGame = Game::new(\"Example\");", "let _game = game.scene(|_: &mut Scene| {});")]
#[must_use]
pub struct NewGame(pub(in crate::game) Description);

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

/// Make the game with its own function `game`, which can fail and hang as a rule does.
///
/// ```
/// use thrum::{Game, Scene};
/// let game = || Game::new("Sketch").scene(|_: &mut Scene| {});
/// assert!(thrum::__derive::made(game).is_ok());
/// ```
#[cfg(feature = "dev")]
#[doc(hidden)]
pub fn made(game: impl FnOnce() -> Game) -> Result<Game> {
    let setup = crate::fault::Diagnostics::default();
    let made = crate::fault::invoke(&setup, crate::fault::At::making(), || Ok(game()))?;
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    made.diagnostics.before(setup.waiting());
    Ok(made)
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
            settings: Vec::new(),
            local_settings: Vec::new(),
            shared_settings: Vec::new(),
            capacity: Self::DEFAULT_MAX_ENTITIES,
            look: None,
            #[cfg(feature = "dev")]
            look_made: crate::ids::location::Made::default(),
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

    pub(in crate::game) fn start(
        self,
        value: ValueRef,
        seed: u64,
        history_ticks: NonZeroUsize,
    ) -> Result<TestGame> {
        self.start_with_entry(value, seed, history_ticks, &restart::Entry::Ordinary)
    }

    pub(in crate::game) fn start_with_entry(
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
            #[cfg(feature = "dev")]
            diagnostics: crate::fault::Diagnostics::default(),
            description: self.0,
            mode: SessionMode::Solo,
            crew: None,
            first: || Arc::new(S::first_value()),
        }
    }
}

/// Keep the same simulation in the shipping page and on its native authority.
/// A rule can read a 3D component in a game without a 3D camera.
pub(in crate::game) struct PageNeeds {
    pub(in crate::game) spatial: bool,
    pub(in crate::game) weather: bool,
    pub(in crate::game) water: bool,
}

impl Description {
    pub(in crate::game) fn page_needs(&self) -> PageNeeds {
        let scenes = || self.scenes.iter().flatten().map(|(_, scene)| scene);
        let weather = scenes().any(|scene| scene.declares_weather(&self.resources));
        #[cfg(not(thrum_flat))]
        let ids = crate::library::ids(self.library_set);
        #[cfg(not(thrum_flat))]
        let water = self
            .rules_module
            .and_then(|rules| rules.water)
            .unwrap_or_else(|| scenes().any(Definition::can_edit_level))
            || self.content.iter().any(|source| source.water)
            || ids.iter().any(|id| (id.water)());
        #[cfg(not(thrum_flat))]
        let water = water
            || scenes()
                .flat_map(|scene| &scene.plan.files)
                .any(|file| file.declares_water());
        #[cfg(thrum_flat)]
        let water = false;
        let spatial = water || weather || scenes().any(Definition::needs_spatial);
        #[cfg(not(thrum_flat))]
        let spatial = spatial
            || self.spatial_values()
            || self.content.iter().any(|source| source.spatial)
            || ids.iter().any(|id| (id.spatial)());
        PageNeeds {
            spatial,
            weather,
            water,
        }
    }

    #[cfg(not(thrum_flat))]
    fn spatial_values(&self) -> bool {
        #[cfg(feature = "multiplayer")]
        if self
            .lobby_checkpoint
            .as_ref()
            .is_some_and(multiplayer::lobby::Continue::needs_spatial_set)
        {
            return true;
        }
        let resource = |v: &ValueRef| v.spatial();
        self.columns.iter().any(Column::needs_spatial_set)
            || self.resources.iter().any(resource)
            || self.persisted.iter().any(save::Persisted::has_spatial_data)
            || self.captures.iter().any(save::Capture::needs_spatial_set)
            || self.prefabs.iter().any(Authored::needs_spatial_set)
            || self.scenes.iter().flatten().any(|(_, scene)| {
                !scene.plan.files.is_empty()
                    || scene.plan.resources.iter().any(resource)
                    || scene
                        .frames
                        .iter()
                        .flat_map(|frame| frame.columns.iter())
                        .any(Column::needs_spatial_set)
            })
    }

    fn scene<S: SceneType, M>(&mut self, description: impl SceneDescription<S, M>) {
        let mut scene = Scene::default();
        description.describe(&mut scene);
        scene.name_steps(crate::simulation::steps::name);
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
                    self.$description.look_made = crate::ids::location::Made::here();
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
    pub(in crate::game) settings_path: Option<std::path::PathBuf>,
    pub(in crate::game) effects_dir: Option<std::path::PathBuf>,
    pub(in crate::game) game: Game,
    pub(in crate::game) seed: u64,
    pub(in crate::game) history_ticks: NonZeroUsize,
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
