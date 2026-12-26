//! The finished picture in a game's own hands: what the file is given, and what the display is told in a
//! picture.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    BLOCK, Block, Declared, Function, HookError, HookValue, Placed, ShaderInputField,
    pack_shader_inputs, private_values, scan,
};

/// What stands before the file, on one line, so that the file's lines are one more than their own numbers.
const BEFORE: &str = "struct PictureSample { color: vec3<f32>, uv: vec2<f32>, size: vec2<f32>, \
depth: f32, world: vec3<f32>, tag: u32, }\n";

/// The engine's functions that a file may ask, as far as its own check needs them.
#[cfg(not(target_arch = "wasm32"))]
const ASKED: &str = "
fn thrum_picture(at: vec2<f32>) -> vec3<f32> { return vec3(at, 0.0); }
fn thrum_depth(at: vec2<f32>) -> f32 { return at.x; }
fn thrum_tag(at: vec2<f32>) -> u32 { return u32(at.x); }
fn thrum_edge(at: vec2<f32>, pixels: f32) -> f32 { return at.x * pixels; }
";

/// A game's `shade_picture`, checked.
#[derive(Clone, Debug)]
pub struct PictureShader {
    head: Arc<str>,
    file: Arc<str>,
    hook: Arc<str>,
    declared: Arc<Declared>,
}

impl PartialEq for PictureShader {
    fn eq(&self, other: &Self) -> bool {
        self.hook == other.hook
    }
}

impl PictureShader {
    /// Check a file, natively by the renderer's own compiler. A browser takes a file that was checked
    /// when the game was built or saved.
    ///
    /// # Errors
    /// A declaration, signature or syntax error has a location in the file.
    ///
    /// ```
    /// use thrum_render::hook::PictureShader;
    ///
    /// let grey = "fn shade_picture(sample: PictureSample) -> vec3<f32> {
    ///     return vec3(dot(sample.colour, vec3(0.2, 0.7, 0.1)));
    /// }";
    /// let error = PictureShader::new("assets/grey.wgsl", grey).unwrap_err();
    /// assert_eq!((error.line, error.column), (2, 28));
    /// # Ok::<(), thrum_render::hook::HookError>(())
    /// ```
    pub fn new(name: &str, hook: &str) -> Result<Self, HookError> {
        let declared = scan(name, hook, Function::Picture)?;
        let head = format!("{BEFORE}{hook}{}", private_values(&declared));
        let shader = Self {
            head: head.into(),
            file: name.into(),
            hook: hook.into(),
            declared: Arc::new(declared),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use super::{check, check_layout, floats, own_function};
            let placed = shader.placed();
            own_function(
                &placed,
                &format!("{}{ASKED}", shader.head),
                (Function::Picture.name(), "PictureSample"),
                floats(wgpu::naga::VectorSize::Tri),
                Function::Picture.signature(),
            )?;
            let text = crate::synthetic::display::made::source(Some(&shader), true);
            let whole = check(&placed, &text)?;
            check_layout(&placed, &whole, shader.declared.inputs.as_deref())?;
        }
        Ok(shader)
    }

    /// The fields of the file's `Inputs`, where each lies in the block that is packed for it.
    #[must_use]
    pub fn inputs(&self) -> &[ShaderInputField] {
        self.declared.inputs.as_deref().unwrap_or_default()
    }

    /// The beginning of the module that draws with it: the file, after one line, and the private `thrum` and
    /// `inputs` that the entry sets.
    pub(crate) fn head(&self) -> &str {
        &self.head
    }

    fn placed(&self) -> Placed<'_> {
        Placed {
            name: &self.file,
            hook: &self.hook,
            function: Function::Picture,
            prefix: BEFORE.len(),
        }
    }

    /// What a browser's compiler says against the file, if anything.
    pub async fn refusal(&self, module: &wgpu::ShaderModule) -> Option<HookError> {
        let info = module.get_compilation_info().await;
        let placed = self.placed();
        let mut messages = info.messages.into_iter();
        messages.find_map(|message| placed.compiler_error(message))
    }
}

/// Every declaration that the display's text has outside its functions, which a file cannot name again.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn is_taken(name: &str) -> bool {
    use super::scan::declared_in;
    use std::{collections::BTreeSet, sync::LazyLock};
    static NAMES: LazyLock<BTreeSet<String>> =
        LazyLock::new(|| declared_in(&crate::synthetic::display::made::source(None, true)));
    name.starts_with("thrum") || name == "inputs" || NAMES.contains(name)
}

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
    pub fn replace(&self, shaders: Vec<PictureShader>) {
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
