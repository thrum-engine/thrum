//! The display's submitted picture, grading and outline.
use super::surface::Block;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use thrum_shader_check::{BLOCK, HookValue, PictureShader, pack_shader_inputs};

/// How a picture is graded, once the scene is lit and shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradePicture {
    /// From blue at −1 to orange at 1, with nothing at 0.
    pub warmth: f32,
    /// How much colour there is: none at 0, and as much as there was at 1.
    pub saturation: f32,
    /// How far light and dark part about middle grey: as they were at 1.
    pub contrast: f32,
    /// What the dark parts are multiplied by, and what the light ones, in linear light.
    pub shadows: [f32; 3],
    /// What the light parts are multiplied by.
    pub highlights: [f32; 3],
}

impl GradePicture {
    /// The grade that changes nothing.
    pub const PLAIN: Self = Self {
        warmth: 0.0,
        saturation: 1.0,
        contrast: 1.0,
        shadows: [1.0; 3],
        highlights: [1.0; 3],
    };
}

impl Default for GradePicture {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// What is done to one finished picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PictureChange {
    /// This screen's clock in seconds, which runs through a pause.
    pub time: f32,
    /// The scene's clock at the picture's own moment, which stands in a pause.
    pub scene_time: f32,
    /// Which of [`PictureShaders`]' shaders draws it over, if any does.
    pub shader: Option<usize>,
    /// Its grade.
    pub grade: GradePicture,
}

impl PictureChange {
    /// Whether the picture stays as the scene made it.
    pub(crate) fn is_nothing(&self) -> bool {
        self.shader.is_none() && self.grade == GradePicture::PLAIN
    }
}

#[derive(Default)]
struct Held {
    shaders: Vec<PictureShader>,
    /// Goes up when a shader is replaced.
    version: u64,
    change: PictureChange,
    values: Vec<Block>,
}

/// What a game does to the finished pictures of a 3D scene. Clones share it: a game writes one, the display
/// reads another. A scene without it prepares none of what draws it.
#[derive(Clone, Default)]
pub struct PictureShaders(Arc<Mutex<Held>>);

impl std::fmt::Debug for PictureShaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.held();
        f.debug_struct("PictureShaders")
            .field("shaders", &held.shaders.len())
            .field("change", &held.change)
            .finish_non_exhaustive()
    }
}

impl PartialEq for PictureShaders {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PictureShaders {
    /// The shaders that pictures may be drawn over with, in the order that [`PictureChange::shader`] counts.
    /// There may be none, in a game that grades its pictures or marks things in them.
    #[must_use]
    pub fn new(shaders: Vec<PictureShader>) -> Self {
        Self(Arc::new(Mutex::new(Held {
            values: vec![[0; BLOCK]; shaders.len()],
            shaders,
            ..Held::default()
        })))
    }

    /// A time-dependent hook needs a new sample even over a still world.
    #[must_use]
    pub(crate) fn keeps_changing(&self) -> bool {
        self.held()
            .shaders
            .iter()
            .any(PictureShader::keeps_changing)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Say what is done to the next picture.
    pub fn show(&self, change: PictureChange) {
        self.held().change = change;
    }

    /// The values of a shader's `Inputs`.
    pub fn give(&self, shader: usize, values: &[HookValue<'_>]) {
        let mut held = self.held();
        let held = &mut *held;
        if let (Some(shader), Some(block)) = (held.shaders.get(shader), held.values.get_mut(shader))
        {
            pack_shader_inputs(shader.inputs(), values, block);
        }
    }

    /// Draw with other files from the next picture on, in the places of the old ones.
    pub fn install(&self, shaders: Vec<PictureShader>) {
        let mut held = self.held();
        if held.shaders != shaders {
            held.values = vec![[0; BLOCK]; shaders.len()];
            held.shaders = shaders;
            held.version += 1;
        }
    }

    /// The shaders, and a number that goes up when one of them is replaced.
    pub(crate) fn shaders(&self) -> (u64, Vec<PictureShader>) {
        let held = self.held();
        (held.version, held.shaders.clone())
    }

    pub(crate) fn version(&self) -> u64 {
        self.held().version
    }

    /// What is done to the next picture, and the values of the shader that does it.
    pub(crate) fn change(&self) -> (PictureChange, Block) {
        let held = self.held();
        let values = held
            .change
            .shader
            .and_then(|shader| held.values.get(shader));
        (held.change, values.copied().unwrap_or([0; BLOCK]))
    }
}
