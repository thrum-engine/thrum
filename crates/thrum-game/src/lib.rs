#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
// Whether what draws may be sent to another thread is asked through every type of a device.
#![recursion_limit = "256"]
// What only 3D scenes reach is left out of a 2D game's export, and is no fault here.
#![cfg_attr(
    any(thrum_flat, not(thrum_display)),
    expect(
        dead_code,
        reason = "headless and 2D sets omit the presentation code that consumes the remaining SDK declarations"
    )
)]
#![expect(
    clippy::implied_bounds_in_impls,
    reason = "rustc names the parameter that is wrong when the looser bound stands first"
)]

extern crate self as thrum;

mod choice;
mod content;
mod data;
mod definition;
#[cfg(feature = "dev")]
mod dev;
#[cfg(not(thrum_flat))]
pub use simulation::doors3d;
mod entity;
mod error;
mod execution;
mod fault;
mod frame;
mod game;
mod ids;
mod input;
mod level;
#[cfg(not(thrum_flat))]
mod level3d;
mod library;
mod list;
mod logging;
mod names;
mod notice;
mod number;
mod observation;
pub mod physics;
#[cfg(not(thrum_flat))]
pub mod physics3d;
mod player;
mod prefab;
mod presentation;
mod rule;
mod run;
mod runtime;
mod save;
pub use frame::saves::Saves;
pub use save::{Keep, Kept, Loaded, Restored, SaveStatus, SaveType, Saving, Slot};
mod scene;
#[cfg(not(thrum_flat))]
mod scenery;
mod settings;
mod simulation;
pub mod sketch;
mod sound;
/// What one submitted frame cost, for the dev link's `frame_costs` request.
#[cfg(feature = "dev")]
#[doc(hidden)]
pub use dev::costs as __frame_costs;
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub use game::__verify_cooked_music;
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
#[doc(hidden)]
pub use game::play::{__dev_deliver_game, __dev_run_mac_host};
#[doc(hidden)]
pub use library::{__declarations_of, __library_load_scope};
#[cfg(feature = "sound")]
#[doc(hidden)]
pub use sound::output::Heard as __Heard;
#[cfg(feature = "sound")]
pub use sound::{Heard, HeardGroup, HeardSound};
mod space;
#[cfg(not(thrum_flat))]
mod space3d;
mod time;
mod transform;
#[cfg(not(thrum_flat))]
pub mod walkers3d;
mod weather;

pub use choice::Choice;
pub use content::{Content, ContentType, Id, test_id};
pub use data::{Component, Data, Event, PhaseType, Resource, SceneType};
pub use definition::camera::Camera2d;
pub use definition::clip::{ModelAsset, ModelClip, Play};
#[cfg(not(thrum_flat))]
pub use definition::door::{Door3d, DoorUse, DoorUsed3d};
pub use definition::grade::Grade;
pub use definition::lens::Lens;
pub use definition::light::{Light2d, Light3d, Lighting2d};
pub use definition::material::Material;
pub use definition::model::Model;
pub use definition::monitor::View3d;
#[cfg(not(thrum_flat))]
pub use definition::noises::Noises3d;
pub use definition::picture::{
    ClipAsset, Color, EffectAsset, Shape2d, Sprite, SpriteAsset, TileAsset, TilesAsset,
};
pub use definition::rain::RainOn;
pub use definition::rendering::{Contact, Edges, GivesWay, Look, WaterDetail, WeatherDetail};
pub use definition::shader::{ShaderAsset, ShaderInput, ShaderInputs, ShaderValue};
pub use definition::sky::{Below, Ground, Sky};
#[cfg(not(thrum_flat))]
pub use doors3d::Doors3d;
pub use entity::Entity;
pub use entity::family::Part;
pub use error::{Diagnostic, Error, Result};
pub use execution::input::{BotInputs, Inputs};
pub use execution::params::{Emit, Events, Random, Res, ResMut};
pub use execution::query::{
    Disabled, Filter, Iter, IterMut, Query, QueryData, Single, With, WithDisabled, Without,
};
pub use execution::tiles::Tileset;
pub use execution::{ConfiguredRules, Rules, Scheduling};
pub use execution::{
    hit_stop::HitStop,
    phase::{Phase, PhaseMut, Scenes},
    scene::players::PlayerLine,
};
pub use frame::camera3d::{Camera3d, Ray3d};
pub use frame::cloth::{ClothLook, ClothPart};
pub use frame::draw3d::{
    DrawnBurst3d,
    argument::{BurstDraw3d, Draw3d, EmitDraw3d, LightDraw3d},
    decal::{DrawnDecal, argument::DecalDraw},
    line::{
        DrawnLine3d, DrawnLineKind3d,
        argument::{LineDraw3d, TracerDraw},
    },
    trail::argument::TrailDraw,
};
pub use frame::figure::{
    Figure, FigureLook, FootLook, Footstep, Footsteps, LookTarget, Socket, Stance, Underfoot,
};
pub use frame::held::argument::HeldModel;
pub use frame::kick::{Kick, KickParts, Spring};
pub use frame::light::argument::{LightDraw, ShownLight};
pub use frame::light::{LightCone, LightLook};
pub use frame::light3d::LightLook3d;
pub use frame::light3d::argument::ShownLight3d;
pub use frame::look::argument::{BurstDraw, Draw2d, Shown, ShownSprite, SpriteDraw};
pub use frame::look::{DrawnSprite, SpriteLook};
pub use frame::menu::pause::PauseMenu;
pub use frame::menu::{Options, OptionsPart};
pub use frame::model::ModelLook;
pub use frame::model::argument::ShownModel;
pub use frame::outline::argument::Outlines;
pub use frame::particle::DrawnParticle;
pub use frame::particle::argument::EmitDraw;
pub use frame::particle::deep::DrawnParticle3d;
pub use frame::request::{Request, SceneRequest};
pub use frame::seats::{LocalPlayer, LocalSeats};
pub use frame::shape::argument::{LineDraw, RingDraw, ShapeDraw};
pub use frame::shape::{DrawnShape, DrawnShapeKind};
pub use frame::spot::Spot3d;
pub use frame::{
    Accessibility, Binding, Bindings, ButtonView, ChoiceView, Device, Frame, Holding, InputContext,
    Me, Modal, MyInput, Pad, PadId, Pause, Pointer, PointerCapture, Pose2d, Pose3d, PromptView,
    Rumble, RumblePulse, Screen, SliderView, Split, TextSize, TextView, ToggleView, Ui,
};
pub use frame::{
    Align, Anchor, BarView, BoxView, FieldView, ImageView, Map, MapPlace, MapView, MarkView,
    OverView, Panel, ShownText, Size, Skin, SlotView, Style, Theme, Words,
};
pub use game::host::hands::TestPad;
#[cfg(feature = "multiplayer")]
pub use game::host::lobby::{HostPanel, StandardLobby};
#[cfg(feature = "multiplayer")]
pub use game::host::matches::{Link, MatchPose, Peer, TestMatch, TestMatchSetup, TestService};
pub use game::host::playtest::{Playtest, PlaytestNumber};
pub use game::host::scene::{PhaseBlock, Scene, SceneCamera};
#[cfg(feature = "multiplayer")]
pub use game::{Invite, Lobby, Multiplayer, Pausing, Session, SessionState};
pub use ids::ViewName;
pub use input::actions::{Actions, LocalActions};
pub use input::aim::Aim;
pub use input::command::{Command, Commands, Delivery, Outbox};
pub use input::keys::Key;
pub use input::offer::{
    Answer, Asked, MyOffer, Offer, OfferId, OfferStatus, Offers, Pending, Tally,
};
pub use input::pull::Pull;
pub use input::zoom::Zoom;
pub use input::{Action, Axis, Button, Heading, Stick};
pub use level::{
    FoundTiles, Level2d, LevelMut2d, Tile, TileLoad,
    identity::LevelPiece,
    placement::Placed,
    tilemap::{Cell, Mark, Tilemap},
};
#[cfg(not(thrum_flat))]
pub use level3d::{
    Bounds3d, FoundPieces3d, GroundPoint, Level3d, LevelMut3d, MapAsset, Noise, Plants, Soil,
    SoilAsset, Terrain, Touched3d, Water, WaterAt,
    asset::LevelAsset,
    file::{LevelCamera, LevelFile},
};
pub use list::List;
pub use number::{Num, Rect, Vec2, num, vec2};
pub use physics::{Body2d, Contact2d, ContactKind, Physics2d};
#[cfg(not(thrum_flat))]
pub use physics3d::{
    Axle, Ball3d, Body3d, Broke3d, Car, Contact3d, Hinge3d, Limbs, Physics3d, Ragdoll, Slide3d,
    Tether3d, Weld3d, Wheel,
};
pub use player::{
    Away, CharacterSpawned, Joined, PerPlayer, Player, PlayerAway, PlayerBack, PlayerJoined,
    PlayerLeft, PlayerStatus, Players, PlayersMut, Text,
};
pub use prefab::Spawn;
pub use prefab::{Bundle, Place, Pose, Prefab, PrefabDef, PrefabSpawn, SpawnEdits};
pub use run::edits::family::Family;
pub use run::edits::{Attach, Detach, Entities, Reparenting};
pub use settings::Settings;
pub use sound::{
    Acoustics, HEARD_WITHIN, Mix, Music, MusicAsset, MusicLayer, PlayedSound, PlayingMusic, Sound,
    SoundAsset, SoundCue, SoundEnvelope, SoundLayer, SoundSpot, SoundZone, SoundingEntity, Unheard,
    UnheardSound,
    argument::{Audio, PlaySound, ShownSound},
};
pub use space::path::edit::Moving2d;
#[cfg(not(thrum_flat))]
pub use space::path::edit::Moving3d;
pub use space::{
    CellSize, Collider2d, Layer, Layers, Space2d, SpaceLoan,
    material::SolidLayer,
    movement::{Move2d, Moved2d, Side},
    query::{Found, Hit, Motion, Near, Swept},
};
#[cfg(not(thrum_flat))]
pub use space3d::{
    Collider3d, Space3d,
    movement::{Move3d, Moved3d},
    query::{Found3d, Hit3d, Motion3d, Near3d, Surface, Swept3d},
};
/// Derive a portable screen command.
///
/// ```
/// #[derive(thrum::Command)] struct Buy(u16);
/// assert_eq!(Buy(1).0, 1);
/// ```
pub use thrum_derive::Command;
pub use time::{Cooldown, PhaseClock, Seconds, Tick, TickNumber, Timer, seconds};
pub use transform::{Angle, Rot3, Transform2d, Transform3d, Vec3, vec3};
#[cfg(not(thrum_flat))]
pub use walkers3d::{Goal3d, Going, Noticed3d, Senses3d, Walkable3d, Walker3d, Walkers3d};
pub use weather::{LightningStrike, Thunderhead, Weather};
pub use {
    game::host::description::{Game, NewGame, RulesModule, TestSetup},
    game::host::handle::{TestGame, TestScreen},
    game::{BotTurn, LocalPlayers, Recording, StepReport, TestPlayer},
};

/// Declare data attached to an entity.
/// ```
/// use thrum::Component;
/// #[derive(Component)] struct Health(u32);
/// let health = Health(3);
/// let copy = health;
/// assert_eq!(health, copy);
/// ```
///
/// When a component keeps a model, clone its shared recipe when you need another handle.
/// ```
/// use thrum::{Component, Model};
/// #[derive(Component)]
/// #[component(shared)]
/// struct Display(Model);
/// let displayed = Display(Model::ring(0.5, 0.1));
/// assert_eq!(displayed, displayed.clone());
/// ```
#[doc(inline)]
pub use thrum_derive::Component;

/// Declare portable world data.
/// ```
/// use thrum::Data;
/// #[derive(Data)] struct Points(u32);
/// assert_eq!(Points(3), Points(3).clone());
/// ```
#[doc(inline)]
pub use thrum_derive::Data;

/// Declare data sent to later rules of a tick.
/// ```
/// use thrum::Event;
/// #[derive(Event)] struct Scored(u32);
/// let mut game = thrum::Game::new("Example").scene(|scene: &mut thrum::Scene| {
///     scene.rules(|mut events: thrum::Emit<Scored>| events.send(Scored(3)));
/// }).test().unwrap();
/// game.step().unwrap();
/// assert_eq!(game.events::<Scored>(), [Scored(3)]);
/// ```
#[doc(inline)]
pub use thrum_derive::Event;

/// Bundle named rule parameters into one user-defined parameter.
/// ```
/// use thrum::Params;
/// #[derive(thrum::Resource)] struct Score(u32);
/// #[derive(Params)] struct Access<'a> { score: thrum::ResMut<'a, Score> }
/// fn score(mut access: Access<'_>) { access.score.0 += 1; }
/// let mut game = thrum::Game::new("Example").resource(Score(0))
///     .scene(|scene: &mut thrum::Scene| { scene.rules(score); }).test().unwrap();
/// game.step().unwrap();
/// assert_eq!(game.resource::<Score>().unwrap().0, 1);
/// ```
#[doc(inline)]
pub use thrum_derive::Params;

/// Declare the phases of a scene.
/// ```
/// use thrum::Phase;
/// #[derive(Phase)] enum Stage { Play }
/// let game = thrum::Game::new("Example").scene(|scene: &mut thrum::Scene| {
///     scene.phases(Stage::Play);
/// }).test().unwrap();
/// assert_eq!(game.phase::<Stage>().unwrap(), Stage::Play);
/// ```
#[doc(inline)]
pub use thrum_derive::Phase;

/// Declare data shared across rules.
/// ```
/// use thrum::Resource;
/// #[derive(Resource)] struct Score(u32);
/// let game = thrum::Game::new("Example").resource(Score(3))
///     .scene(|_: &mut thrum::Scene| {}).test().unwrap();
/// assert_eq!(game.resource::<Score>().unwrap().0, 3);
/// ```
#[doc(inline)]
pub use thrum_derive::Resource;

/// Declare the data a scene is entered with.
/// ```
/// use thrum::Scene;
/// #[derive(Scene, Default)] struct Play;
/// let game = thrum::Game::new("Example")
///     .scene(|_: &mut thrum::Scene<Play>| {}).test().unwrap();
/// assert!(game.in_scene::<Play>());
/// ```
#[doc(inline)]
pub use thrum_derive::Scene;

/// Declare a map of actions shared with rules.
#[doc(inline)]
///
/// ```
/// use thrum::{Actions, Axis};
/// #[derive(Actions)] struct Driving { #[bind(Keys::A_D)] turn: Axis }
/// assert_eq!(Driving::default().turn, thrum::Num::ZERO);
/// ```
pub use thrum_derive::Actions;

/// Declare a map of actions available to the local screen.
#[doc(inline)]
///
/// ```
/// use thrum::{Button, LocalActions};
/// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] close: Button }
/// assert!(!Menu::default().close.held);
/// ```
pub use thrum_derive::LocalActions;

/// Declare a type that a game reads from a RON record.
///
/// ```
/// use thrum::{Content, Num};
/// #[derive(Content)]
/// struct Enemy { speed: Num }
/// ```
#[doc(inline)]
pub use thrum_derive::Content;

/// Declare a shared setting with authored defaults.
///
/// ```
/// use thrum::{Num, Settings};
/// #[derive(Settings)]
/// struct Feel { #[slider(4.0..=14.0, default = 9.0)] speed: Num }
/// assert_eq!(Feel::default().speed, 9);
/// ```
#[doc(inline)]
pub use thrum_derive::Settings;

/// Declare a versioned save.
///
/// ```
/// #[derive(thrum::Save)] struct Progress(u32);
/// ```
pub use thrum_derive::Save;

/// Game data derives and their marker traits.
/// ```
/// use thrum::prelude::*;
/// #[derive(Resource)]
/// struct Score(u32);
/// assert_eq!(Score(3).0, 3);
/// ```
pub mod prelude {
    /// Say something from a rule or a frame function while the game is made.
    ///
    /// It takes what `println!` takes, after the entity it is about if there is one. What it says is kept
    /// with the tick, the rule and the line, for the terminal, for an agent's `log` and for the tools page.
    /// It is no part of the world. A finished game leaves it out, and does not work out its values.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Fuel(u32);
    /// fn burn(mut tanks: Query<(Entity, &mut Fuel)>) {
    ///     for (tank, fuel) in &mut tanks {
    ///         fuel.0 = fuel.0.saturating_sub(1);
    ///         if fuel.0 == 3 {
    ///             log!(tank, "nearly empty, {} left", fuel.0);
    ///         }
    ///     }
    /// }
    /// ```
    #[macro_export]
    macro_rules! log {
    ($text:literal $($values:tt)*) => {
        if $crate::__derive::SAYS {
            $crate::__derive::said(
                ::core::option::Option::None,
                ::core::format_args!($text $($values)*),
            );
        }
    };
    ($of:expr, $($text:tt)+) => {
        if $crate::__derive::SAYS {
            $crate::__derive::said(
                ::core::option::Option::Some($of),
                ::core::format_args!($($text)+),
            );
        }
    };
}

    /// Declare the rules module of a checked game at its entry point.
    ///
    /// ```standalone_crate
    /// mod rules { pub fn advance() {} }
    /// fn main() {
    /// let _game = thrum::Game::new("Rockfall").add(thrum::rules_module!(crate::rules))
    ///     .scene(|scene: &mut thrum::Scene| scene.rules(rules::advance));
    /// }
    /// ```
    #[macro_export]
    #[expect(
        clippy::crate_in_macro_def,
        reason = "a local rules module belongs to the game invoking the macro"
    )]
    macro_rules! rules_module {
        (crate::rules) => {{
            use crate::rules as _;
            let (layers,names):(&[&str],&[(&str,&str)])=$crate::__derive::layer_names!();
            let (source, tokens, entry, water) = $crate::__derive::rules_sources!(rules);
            $crate::RulesModule::declared(
                module_path!(),
                "crate::rules",
                source,
                option_env!("THRUM_CHECKED_RULES_DIGEST"),
                (option_env!("THRUM_SDK_CATALOG_JSON"), option_env!("THRUM_SDK_CONTENT_JSON"), match option_env!("CARGO_PKG_NAME") { Some(name) => name, None => "" }, option_env!("THRUM_SDK_STORE")),
            ).__with_pass_digest(tokens,entry).__with_water(water).__with_names(names).__with_layers(layers)
        }};
        (crate::$($module:ident)::+) => {{
            use crate::$($module)::+ as _;
            let (layers,names):(&[&str],&[(&str,&str)])=$crate::__derive::layer_names!();
            $crate::RulesModule::declared(module_path!(), stringify!(crate::$($module)::+), None, None, (None, None, match option_env!("CARGO_PKG_NAME") { Some(name) => name, None => "" }, option_env!("THRUM_SDK_STORE"))).__with_names(names).__with_layers(layers)
        }};
        ($dependency:ident) => {{
            use ::$dependency as _;
            let (layers,names):(&[&str],&[(&str,&str)])=$crate::__derive::layer_names!();
            let (name, (source,tokens,entry,water)) = $crate::__derive::rules_dependency!($dependency);
            $crate::RulesModule::dependency(
                stringify!($dependency),
                (name,source),
                option_env!("THRUM_CHECKED_RULES_DIGEST"),
                (option_env!("THRUM_SDK_CATALOG_JSON"), option_env!("THRUM_SDK_CONTENT_JSON"), match option_env!("CARGO_PKG_NAME") { Some(name) => name, None => "" }, option_env!("THRUM_SDK_STORE")),
            ).__with_pass_digest(tokens,entry).__with_water(water).__with_names(names).__with_layers(layers)
        }};
    }

    pub use crate::execution::Scheduling as _;
    pub use crate::log;
    pub use crate::{
        Accessibility, Acoustics, Action, Actions, Aim, Align, Angle, Answer, Asked, Audio, Away,
        Axis, Below, Binding, Bindings, Body2d, BotInputs, Bundle, Button, Camera2d, Camera3d,
        CharacterSpawned, ClipAsset, Collider2d, Color, Command, Commands, Component, Contact2d,
        ContactKind, Content, Cooldown, Data, Delivery, Device, Disabled, Draw2d, Draw3d,
        EffectAsset, Emit, Entities, Entity, Error, Event, Events, Family, Figure, Footsteps,
        Frame, Game, Ground, Heading, Id, InputContext, Inputs, Joined, Key, Layer, Layers,
        Level2d, LevelMut2d, LevelPiece, Light2d, Light3d, Lighting2d, List, LocalActions,
        LocalPlayer, LocalPlayers, LocalSeats, Look, LookTarget, Map, Mark, Material, Mix, Model,
        ModelAsset, ModelClip, Moving2d, Music, MusicAsset, MusicLayer, MyInput, MyOffer, Num,
        Offer, OfferId, OfferStatus, Offers, Options, OptionsPart, Outbox, Outlines, Pad, PadId,
        Panel, Params, Part, Pause, PauseMenu, Pending, PerPlayer, Phase, PhaseClock, PhaseMut,
        Physics2d, Placed, Player, PlayerAway, PlayerBack, PlayerJoined, PlayerLeft, PlayerStatus,
        Players, PlayersMut, Pointer, Pose2d, Pose3d, Prefab, PrefabDef, Pull, Query, Random,
        Ray3d, Rect, Request, Res, ResMut, Resource, Result, Rot3, Rules, Rumble, Scene, Scenes,
        Screen, Seconds, Settings, ShaderAsset, ShaderInput, ShaderInputs, Shape2d, Shown, Side,
        Single, Size, Skin, Sky, Socket, SolidLayer, Sound, SoundAsset, SoundCue, SoundEnvelope,
        SoundLayer, SoundZone, Space2d, Spawn, Split, Sprite, SpriteAsset, Stance, Stick, Style,
        Tally, Text, Theme, Tick, TickNumber, TileAsset, Tilemap, TilesAsset, Tileset, Timer,
        Transform2d, Transform3d, Ui, Unheard, Vec2, Vec3, View3d, ViewName, Weather, With,
        WithDisabled, Without, Words, Zoom, ids, num, physics, prefabs, rules_module, seconds,
        sketch, test_id, vec2, vec3,
    };
    #[cfg(not(thrum_flat))]
    pub use crate::{
        Axle, Ball3d, Body3d, Bounds3d, Broke3d, Car, Collider3d, Contact3d, Hinge3d, Hit3d,
        Level3d, LevelAsset, LevelCamera, LevelFile, LevelMut3d, Limbs, Moving3d, Noise, Physics3d,
        Ragdoll, Slide3d, Soil, SoilAsset, Space3d, Terrain, Tether3d, Weld3d, physics3d,
    };
    #[cfg(not(thrum_flat))]
    pub use crate::{
        Door3d, DoorUse, DoorUsed3d, Doors3d, Goal3d, Going, Noises3d, Noticed3d, Senses3d,
        Walkable3d, Walker3d, Walkers3d, doors3d, walkers3d,
    };
    pub use crate::{Grade, HitStop, Kick, KickParts, Lens, Me, Spot3d, Spring};
    #[cfg(feature = "multiplayer")]
    pub use crate::{
        Invite, Link, Lobby, Multiplayer, Pausing, Peer, Session, SessionState, StandardLobby,
        TestMatch, TestMatchSetup, TestService,
    };
    pub use crate::{
        Keep, Kept, Loaded, Restored, Save, SaveStatus, SaveType, Saves, Saving, Slot,
    };
    #[cfg(not(thrum_flat))]
    pub use crate::{Plants, Water, WaterAt};
}

/// Implementation details used by the game SDK's derives.
/// ```
/// use thrum::Data;
/// #[derive(Data)]
/// struct Amount(u32);
/// assert_eq!(Amount(2), Amount(2));
/// ```
#[doc(hidden)]
pub mod __derive {
    #[cfg(feature = "dev")]
    pub use crate::fault::said::said;
    #[cfg(feature = "dev")]
    pub use crate::game::host::description::made;
    /// Whether [`log!`](crate::log) says anything in this build.
    /// ```
    /// assert!(thrum::__derive::SAYS || !thrum::__derive::SAYS);
    /// ```
    pub const SAYS: bool = cfg!(feature = "dev");
    /// A finished game says nothing.
    /// ```
    /// thrum::__derive::said(None, format_args!("hello"));
    /// ```
    #[cfg(not(feature = "dev"))]
    pub fn said(_: Option<crate::Entity>, _: std::fmt::Arguments<'_>) {}

    // The development launcher is generated inside the game crate. Do not
    // require a separate binding-generator dependency in every game.
    pub use crate::__thrum_dev_fields as dev_fields;
    pub use crate::content::{
        Catalog as ContentCatalog, ContentField, ContentFields, ContentInput, ContentShape,
        FieldCheck, IdDeclaration, ValidateContent, written,
    };
    pub use crate::definition::respawn::Respawn;
    pub use crate::definition::shader::shader_input;
    #[cfg(feature = "dev")]
    #[cfg_attr(docsrs, doc(cfg(feature = "dev")))]
    pub use crate::dev::{ActionEdit, FieldValue, field_unknown, fields_value, variants_shape};
    pub use crate::execution::tiles::{GlyphSpawn, TileSpawn};
    pub use crate::rule::{PhaseSelection, RuleShape};
    pub use crate::save::{SaveCheck, SaveHeader, read_save_data, read_saved};
    #[cfg(feature = "dev")]
    #[cfg_attr(docsrs, doc(cfg(feature = "dev")))]
    pub use serde_json::Value as DevValue;
    #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
    pub use wasm_bindgen as WebBinding;

    pub use crate::data::{
        DataReader, DataWriter, FrameComponent, InvalidData, PlayerSeats, WritableComponent,
        schema_id, surface_storage,
    };
    pub use crate::execution::params::{
        Context, ControlArgument, Param, ParameterList, ReadContext, ReadOnly, StepWork,
    };
    pub use crate::execution::query::Rows;
    pub use crate::execution::{
        Deal, Deals, Invocation, ReadFunction, Rule, RuleFunction, ScheduledFunction,
    };
    pub use crate::execution::{
        callbacks::{Duration, SpawnCallback},
        hit_stop::StillRequests,
        phase::{PhaseRequests, SceneRequests},
        scene::players::PlayerSpawn,
    };
    pub use crate::frame::actions::ActionMap;
    pub use crate::frame::input::{BoundField, DeviceInput, Field, Look, ScreenActions};
    pub use crate::frame::pad::{FieldBinding, PadReading};
    pub use crate::frame::touch::TouchBinding;
    pub use crate::frame::{
        EventCursor, FrameArgument, FrameCallback, FrameContext, FrameFunction, FrameFunctions,
        FrameShape, FrameTime, MakeValue, Need,
    };
    pub use crate::game::host::art::{link_cloths, link_figures, link_models};
    pub use crate::game::host::playtest::Measured;
    pub use crate::game::host::scene::{PhaseDuration, SceneDescription};
    #[cfg(feature = "dev")]
    pub use crate::ids::layer::{EditNames, LayerNames};
    pub use crate::ids::prefab::{Declaration, PrefabNames};
    #[cfg(not(thrum_flat))]
    pub use crate::ids::scenery::ScenerySource;
    pub use crate::input::aim::AimLimits;
    pub use crate::input::packet::{
        Admission as InputAdmission, Cursor as InputCursor, OriginalField,
    };
    pub use crate::input::zoom::ZoomLimits;
    pub use crate::input::{ActionField, command::CommandRead, offer::OfferScratch};
    pub use crate::prefab::{MultipleInputs, SpawnInput};
    pub use crate::rule::access::Column;
    pub use crate::rule::{Function, Group, RuleOutput};
    pub use crate::run::edits::{Changes, family::FamilyRows};
    pub use crate::scene::authored::{AuthoredField, OwnDefault, ReadSceneField, SceneField};
    #[cfg(not(thrum_flat))]
    pub use crate::scenery::{NO_SCENERY, carry_scenery};
    pub use crate::settings::{
        Panel, ReadoutField, SettingFields, SettingValue, SliderField, StoredReadout,
    };
    pub use thrum_derive::{layer_names, rules_dependency, rules_sources};
    pub use {
        crate::game::Steering,
        crate::game::host::description::{FirstScene, GamePart},
    };
}
