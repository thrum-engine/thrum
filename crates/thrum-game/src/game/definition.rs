//! The validated, immutable description shared by every run of a build.

#[cfg(not(thrum_flat))]
use super::Art;
use super::assets;
use super::{LocalPlayers, save};
#[cfg(feature = "multiplayer")]
use super::{Multiplayer, multiplayer};
#[cfg(any(feature = "dev", feature = "multiplayer"))]
use crate::data::value::ValueRef;
use crate::{frame::FrameTable, runtime::Authority, scene::Program};
use std::sync::Arc;

/// Rule schedule, initial authority, and durable state declarations.
pub(super) struct WorldPlan {
    pub(super) program: Arc<Program>,
    pub(super) blueprint: thrum_core::sim::RuntimeBlueprint<Authority>,
    pub(super) defaults: crate::runtime::Resources,
    pub(super) persisted: Arc<[save::Persisted]>,
    pub(super) capacity: usize,
    pub(super) captures: Vec<save::Capture>,
    pub(super) shared_settings: Vec<crate::settings::Shared>,
}

/// The picture and sound declarations a viewer can execute.
pub(super) struct ViewPlan {
    pub(super) assets: Arc<assets::Assets>,
    pub(super) local_settings: Vec<crate::settings::Local>,
    pub(super) effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    pub(super) players: LocalPlayers,
    pub(super) look: crate::Look,
    pub(super) visible: bool,
    pub(super) reads_events: bool,
    /// Includes every registered scene and the globals, even before a scene is entered.
    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) weather: bool,
    #[cfg(not(thrum_flat))]
    pub(super) art: Art,
    pub(super) frames: FrameTable,
    pub(super) views: Vec<SceneView>,
    /// How the interface looks.
    pub(super) theme: crate::Theme,
}

/// The build identity and pure factory for the first scene value.
pub(super) struct Build {
    /// What startup diagnostics, the loading screen and match messages call the game.
    pub(super) name: String,
    /// The line that names the game's look.
    #[cfg(feature = "dev")]
    pub(super) look_made: crate::ids::location::Made,
    pub(super) rules_digest: Option<&'static str>,
    #[cfg(feature = "dev")]
    pub(super) dev_key: Option<crate::Key>,
    #[cfg(feature = "dev")]
    pub(super) first: fn() -> ValueRef,
}

/// Slots and handshakes shared by the hosts and guests of this build.
#[cfg(feature = "multiplayer")]
pub(super) struct MatchPlan {
    pub(super) multiplayer: Option<Multiplayer>,
    pub(super) match_identity: Option<thrum_core::sim::RuleSetIdentity>,
    pub(super) lobby_start: Option<ValueRef>,
    pub(super) lobby_selector: Option<multiplayer::lobby::SetupSelector>,
    pub(super) lobby_checkpoint: Option<multiplayer::lobby::Continue>,
}

/// Validated declarations and stateless callbacks shared by runs of one installed game.
pub(super) struct GameDefinition {
    world: WorldPlan,
    views: ViewPlan,
    build: Build,
    #[cfg(feature = "multiplayer")]
    network: MatchPlan,
}

impl GameDefinition {
    pub(super) fn assemble(
        world: WorldPlan,
        views: ViewPlan,
        build: Build,
        #[cfg(feature = "multiplayer")] network: MatchPlan,
    ) -> Arc<Self> {
        Arc::new(Self {
            world,
            views,
            build,
            #[cfg(feature = "multiplayer")]
            network,
        })
    }

    pub(super) fn rule_schedule(&self) -> serde_json::Value {
        self.world.program.rule_schedule()
    }

    pub(super) fn program(&self) -> &Arc<Program> {
        &self.world.program
    }

    pub(super) fn blueprint(&self) -> &thrum_core::sim::RuntimeBlueprint<Authority> {
        &self.world.blueprint
    }

    pub(super) fn defaults(&self) -> crate::runtime::Resources {
        self.world.defaults.clone()
    }

    pub(super) fn persisted(&self) -> Arc<[save::Persisted]> {
        Arc::clone(&self.world.persisted)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_checkpoint(&self) -> Option<&multiplayer::lobby::Continue> {
        self.network.lobby_checkpoint.as_ref()
    }

    #[cfg(feature = "dev")]
    pub(super) fn first(&self) -> ValueRef {
        (self.build.first)()
    }

    pub(super) fn assets(&self) -> &Arc<assets::Assets> {
        &self.views.assets
    }

    #[cfg(feature = "dev")]
    pub(super) fn dev_key(&self) -> Option<crate::Key> {
        self.build.dev_key
    }

    pub(super) fn local_settings(&self) -> Vec<crate::settings::Local> {
        self.views.local_settings.clone()
    }

    pub(super) fn effects(
        &self,
    ) -> Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>> {
        Arc::clone(&self.views.effects)
    }

    pub(super) fn players(&self) -> LocalPlayers {
        self.views.players
    }

    pub(super) fn look(&self) -> crate::Look {
        self.views.look
    }

    pub(super) fn visible(&self) -> bool {
        self.views.visible
    }

    pub(super) fn reads_events(&self) -> bool {
        self.views.reads_events
    }

    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) fn weather(&self) -> bool {
        self.views.weather
    }

    #[cfg(not(thrum_flat))]
    pub(super) fn art(&self) -> Art {
        self.views.art
    }

    pub(super) fn name(&self) -> &str {
        &self.build.name
    }

    #[cfg(feature = "dev")]
    pub(super) fn look_made(&self) -> crate::ids::location::Made {
        self.build.look_made
    }

    pub(super) fn rules_digest(&self) -> Option<&'static str> {
        self.build.rules_digest
    }

    pub(super) fn capacity(&self) -> usize {
        self.world.capacity
    }

    pub(super) fn captures(&self) -> &[save::Capture] {
        &self.world.captures
    }

    pub(super) fn frames(&self) -> &FrameTable {
        &self.views.frames
    }

    pub(super) fn views(&self) -> &[SceneView] {
        &self.views.views
    }

    pub(super) fn theme(&self) -> crate::Theme {
        self.views.theme
    }

    pub(super) fn shared_settings(&self) -> &[crate::settings::Shared] {
        &self.world.shared_settings
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn multiplayer(&self) -> Option<&Multiplayer> {
        self.network.multiplayer.as_ref()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn match_identity(&self) -> Option<thrum_core::sim::RuleSetIdentity> {
        self.network.match_identity
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_start(&self) -> Option<ValueRef> {
        self.network.lobby_start.clone()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_selector(&self) -> Option<&multiplayer::lobby::SetupSelector> {
        self.network.lobby_selector.as_ref()
    }
}

/// Borrow just what frame callbacks can read. No session, live runtime or
/// save backend is needed to draw a second picture from a published pair.
#[derive(Clone, Copy)]
pub(crate) struct FrameRecipe<'a> {
    program: &'a Program,
    frames: &'a FrameTable,
    views: &'a [SceneView],
    settings: &'a [crate::settings::Shared],
}

impl GameDefinition {
    pub(super) fn recipe(&self) -> FrameRecipe<'_> {
        FrameRecipe {
            program: self.program(),
            frames: self.frames(),
            views: self.views(),
            settings: self.shared_settings(),
        }
    }
}

impl<'a> FrameRecipe<'a> {
    pub(crate) fn program(self) -> &'a Program {
        self.program
    }
    pub(crate) fn views(self) -> &'a [SceneView] {
        self.views
    }
    pub(crate) fn frames(self) -> &'a FrameTable {
        self.frames
    }
    pub(crate) fn shared_settings(self) -> &'a [crate::settings::Shared] {
        self.settings
    }
}

/// What a scene does to its finished pictures besides a shader of the game's own.
#[derive(Clone, Copy)]
pub(super) struct Finish {
    pub(super) grade: Option<crate::Grade>,
    /// A frame function draws outlines.
    #[cfg_attr(not(thrum_play), expect(dead_code, reason = "a device draws them"))]
    pub(super) outlined: bool,
}

#[derive(Clone)]
pub(crate) struct SceneView {
    pub(super) shader: Option<crate::ShaderAsset>,
    pub(super) camera: crate::Camera2d,
    pub(super) camera3d: Option<crate::Camera3d>,
    /// Whether the scene names its `Camera3d` or a frame function aims it. A 3D game shows any
    /// other scene over the sky.
    pub(super) aimed: bool,
    pub(super) sky: crate::Sky,
    #[cfg(feature = "dev")]
    pub(super) lines: crate::ids::tuning::Lines,
    /// The frame functions that take a value of the screen to change it, by its type.
    #[cfg(feature = "dev")]
    pub(super) setters: Vec<(std::any::TypeId, &'static str)>,
    pub(super) ground: Option<crate::Ground>,
    pub(super) acoustics: crate::Acoustics,
    pub(super) lens: Option<(crate::Lens, crate::definition::lens::Glass)>,
    pub(super) finish: Finish,
    pub(super) music: Option<crate::MusicAsset>,
    pub(super) background: crate::Color,
    pub(super) context: crate::InputContext,
    pub(super) lighting: Option<crate::Lighting2d>,
    /// Somebody plays here. Any pad works a scene that is all menus.
    pub(super) players: bool,
    pub(super) split: crate::Split,
    pub(super) max_particles: usize,
    pub(super) has_max_particles: bool,
    pub(super) label: &'static str,
    /// The models it names, and the scenes its screen may ask for.
    pub(super) models: Vec<crate::ModelAsset>,
    pub(super) leads: Vec<usize>,
}

impl SceneView {
    pub(crate) fn camera3d(&self) -> Option<crate::Camera3d> {
        self.camera3d
    }
    pub(crate) fn max_particles(&self) -> usize {
        self.max_particles
    }
    pub(crate) fn label(&self) -> &'static str {
        self.label
    }
    pub(crate) fn camera(&self) -> crate::Camera2d {
        self.camera
    }
    pub(crate) fn lighting(&self) -> Option<crate::Lighting2d> {
        self.lighting
    }

    /// How high level ground lies, or none where there are hills or nothing.
    #[cfg(not(thrum_flat))]
    pub(crate) fn floor(&self) -> Option<f32> {
        self.ground.as_ref()?.level().map(|_| 0.0)
    }

    /// Give the screen what this scene starts with.
    pub(crate) fn start(
        &self,
        screen: &mut crate::frame::ViewerScreen,
        viewport: Option<[f32; 2]>,
    ) {
        let mut camera = self.camera;
        if let Some(viewport) = viewport {
            camera.observe_viewport(viewport);
        }
        screen.set_value(camera);
        screen.set_value(self.lighting.unwrap_or_default());
        if let Some(camera) = self.camera3d {
            screen.set_value(camera);
            screen.set_value(self.sky);
            screen.set_value(self.acoustics.clone());
            screen.set_value(self.lens.map_or_else(crate::Lens::clean, |pair| pair.0));
            screen.set_value(self.finish.grade.unwrap_or_default());
        }
        screen.speaker.get_mut().drop_travelling();
        let looks = screen.looks.get_mut();
        looks.particles = None;
        looks.drawn3d = None;
        looks.models.still();
        // A shader's values are this screen's, and a scene entered again starts at zero.
        if screen.with_value::<crate::ShaderInputs, _>(|slot| slot.is_some()) {
            screen.set_value(crate::ShaderInputs::default());
        }
        if let Some(track) = self.music {
            let mut music =
                screen.with_value::<crate::Music, _>(|music| music.cloned().unwrap_or_default());
            music.track = track;
            screen.set_value(music);
        }
    }
}
