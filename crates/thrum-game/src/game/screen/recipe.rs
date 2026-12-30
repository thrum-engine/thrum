//! The gates to the drawing and animation adapters are fixed at compilation.
//! A viewer borrows callbacks and the current scene description without any
//! access to the world blueprint, save backend or tool transport.
#[cfg(all(
    not(thrum_flat),
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
use crate::game::adapters;
#[cfg(not(thrum_flat))]
use crate::game::figures;
use crate::{execution::program::Program, frame::FrameTable, game::definition::GameDefinition};
/// Only declarations can reach the constructors. In particular a replacement
/// library cannot change an already compiled game's drawing or movement.
#[derive(Clone, Copy, Default)]
#[cfg(not(thrum_flat))]
pub(in crate::game) struct Art {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) cars: bool,
    pub(in crate::game) figures: Option<figures::host::Make>,
    pub(in crate::game) cloths: Option<figures::cloths::Make>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) models: Option<adapters::MakeModels>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) drawn: Option<adapters::Initializer>,
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) bank: Option<fn() -> thrum_render::cloud_sea::Bank>,
}

pub(in crate::game) struct FrameSchedule {
    #[cfg(not(thrum_flat))]
    pub(in crate::game) art: Art,
    pub(in crate::game) frames: FrameTable,
    pub(in crate::game) views: Vec<SceneView>,
}
impl<G: thrum_core::sim::TickGame, P, C> GameDefinition<G, FrameSchedule, P, C> {
    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn art(&self) -> Art {
        self.schedule().art
    }

    pub(in crate::game) fn frames(&self) -> &FrameTable {
        &self.schedule().frames
    }

    pub(in crate::game) fn views(&self) -> &[SceneView] {
        &self.schedule().views
    }
}
/// Borrow just what frame callbacks can read. No session, live runtime or
/// save backend is needed to draw a second picture from a published pair.
#[derive(Clone, Copy)]
pub(crate) struct FrameRecipe<'a> {
    program: &'a Program,
    schedule: &'a FrameSchedule,
    #[cfg(not(thrum_flat))]
    pub(super) assets: &'a std::sync::Arc<crate::game::assets::Assets>,
    #[cfg(all(
        thrum_play,
        not(thrum_flat),
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    weather: bool,
    settings: &'a [crate::settings::Shared],
}

impl<G: thrum_core::sim::TickGame, C> GameDefinition<G, FrameSchedule, Program, C> {
    pub(in crate::game) fn recipe(&self) -> FrameRecipe<'_> {
        FrameRecipe {
            program: self.program(),
            schedule: self.schedule(),
            #[cfg(not(thrum_flat))]
            assets: self.assets(),
            #[cfg(all(
                thrum_play,
                not(thrum_flat),
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            weather: self.weather(),
            settings: self.shared_settings(),
        }
    }
}

impl<'a> FrameRecipe<'a> {
    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn art(self) -> Art {
        self.schedule.art
    }
    #[cfg(all(
        thrum_play,
        not(thrum_flat),
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) fn weather(self) -> bool {
        self.weather
    }

    pub(crate) fn program(self) -> &'a Program {
        self.program
    }
    pub(crate) fn views(self) -> &'a [SceneView] {
        &self.schedule.views
    }
    pub(crate) fn frames(self) -> &'a FrameTable {
        &self.schedule.frames
    }
    pub(crate) fn shared_settings(self) -> &'a [crate::settings::Shared] {
        self.settings
    }
}

/// What a scene does to its finished pictures besides a shader of the game's own.
#[derive(Clone, Copy)]
pub(in crate::game) struct Finish {
    pub(in crate::game) grade: Option<crate::Grade>,
    /// A frame function draws outlines.
    #[cfg_attr(not(thrum_play), expect(dead_code, reason = "a device draws them"))]
    pub(in crate::game) outlined: bool,
}

#[derive(Clone)]
pub(crate) struct SceneView {
    pub(in crate::game) shader: Option<crate::ShaderAsset>,
    pub(in crate::game) camera: crate::Camera2d,
    pub(in crate::game) camera3d: Option<crate::Camera3d>,
    /// Whether the scene names its `Camera3d` or a frame function aims it. A 3D game shows any
    /// other scene over the sky.
    pub(in crate::game) aimed: bool,
    pub(in crate::game) sky: crate::Sky,
    #[cfg(feature = "dev")]
    pub(in crate::game) lines: crate::ids::tuning::Lines,
    /// The frame functions that take a value of the screen to change it, by its type.
    #[cfg(feature = "dev")]
    pub(in crate::game) setters: Vec<(std::any::TypeId, &'static str)>,
    pub(in crate::game) ground: Option<crate::Ground>,
    pub(in crate::game) acoustics: crate::Acoustics,
    pub(in crate::game) lens: Option<(crate::Lens, crate::definition::lens::Glass)>,
    pub(in crate::game) finish: Finish,
    pub(in crate::game) music: Option<crate::MusicAsset>,
    pub(in crate::game) background: crate::Color,
    pub(in crate::game) context: crate::InputContext,
    pub(in crate::game) lighting: Option<crate::Lighting2d>,
    /// Somebody plays here. Any pad works a scene that is all menus.
    pub(in crate::game) players: bool,
    pub(in crate::game) split: crate::Split,
    pub(in crate::game) max_particles: usize,
    pub(in crate::game) has_max_particles: bool,
    pub(in crate::game) label: &'static str,
    /// The models it names, and the scenes its screen may ask for.
    pub(in crate::game) models: Vec<crate::ModelAsset>,
    pub(in crate::game) leads: Vec<usize>,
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
        looks.poses.models.still();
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
