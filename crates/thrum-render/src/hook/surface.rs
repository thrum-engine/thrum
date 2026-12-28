//! A surface of a game's own: what the file is given, and what the scene's shaders are told in a picture.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    BLOCK, Declared, Function, HookError, HookValue, Placed, ShaderInputField, pack_shader_inputs,
    private_values, scan,
};

/// What stands before the file, on one line, so that the file's lines are one more than their own numbers.
/// A browser refuses a slope that it cannot prove every pixel of a quad to ask for, which a file that
/// branches would have to know.
const BEFORE: &str = "diagnostic(off, derivative_uniformity); \
struct Surface { color: vec3<f32>, normal: vec3<f32>, roughness: f32, metal: f32, glow: vec3<f32>, there: bool, } \
struct SurfaceSample { surface: Surface, place: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, eye: vec3<f32>, front: bool, } \
struct PointSample { place: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, }\n";

/// The most surface shaders a game may have: the material table names one in a byte.
pub const MAX_SURFACE_SHADERS: usize = 255;
/// The most values that one thing may have of its own.
pub const OWN_VALUES: usize = 4;

/// Beginnings of the engine's own names in a module that holds a surface shader.
const TAKEN_BEGINNINGS: [&str; 12] = [
    "laid_", "Laid", "LAID", "GRAIN_", "live_", "Live", "LIVE_", "model_", "shaded_", "Shaded",
    "SHADED_", "thrum_",
];
/// The engine's other names there.
const TAKEN: [&str; 23] = [
    "thrum",
    "inputs",
    "Surface",
    "SurfaceSample",
    "PointSample",
    "ThrumClocks",
    "ModelSurface",
    "ViewRecord",
    "ViewAuxRecord",
    "MeshVertex",
    "MaterialRecord",
    "VertexOutput",
    "view",
    "view_aux",
    "materials",
    "base_textures",
    "normal_textures",
    "orm_textures",
    "emissive_textures",
    "material_sampler",
    "scene_exposure",
    "read_surface_material",
    "MAX_FINITE_HALF",
];

/// Whether the engine has something of this name beside a surface shader.
#[must_use]
pub fn is_taken(name: &str) -> bool {
    TAKEN.contains(&name) || TAKEN_BEGINNINGS.iter().any(|begin| name.starts_with(begin))
}

/// A game's `shade_surface`, checked.
#[derive(Clone, Debug)]
pub struct SurfaceShader {
    head: Arc<str>,
    file: Arc<str>,
    hook: Arc<str>,
    declared: Arc<Declared>,
}

impl PartialEq for SurfaceShader {
    fn eq(&self, other: &Self) -> bool {
        self.hook == other.hook
    }
}

/// Compile the maker's functions in the stages which call them. A free
/// function can use fragment derivatives even when a vertex entry cannot.
fn harness(head: &str, declared: &Declared) -> String {
    let mut source = head.to_owned();
    if declared.inputs.is_some() {
        source.push_str(
            "struct ShadedValues { @size(256) now: Inputs, }\n\
            @group(3) @binding(7) var<storage, read> shaded_values: array<ShadedValues>;\n",
        );
    }
    if declared.reach.is_some() {
        source.push_str(
            "@vertex fn shaded_validate_move() -> @builtin(position) vec4<f32> {\n\
            let by = move_surface(PointSample());\n\
            return vec4(by * min(1.0, REACH / max(length(by), 1e-6)), 1.0);\n}\n",
        );
    }
    source.push_str(
        "@fragment fn shaded_validate_surface() -> @location(0) vec4<f32> {\n\
        let made = shade_surface(SurfaceSample());\n\
        return vec4(made.color, select(0.0, 1.0, made.there));\n}\n",
    );
    source
}

impl SurfaceShader {
    #[cfg(target_arch = "wasm32")]
    pub(super) fn validation_source(&self) -> String {
        harness(&self.head, &self.declared)
    }

    /// Check a file, natively by the renderer's own compiler. A browser takes a file that was checked
    /// when the game was built or saved.
    ///
    /// # Errors
    /// A declaration, signature or syntax error has a location in the file.
    ///
    /// ```
    /// use thrum_render::hook::SurfaceShader;
    ///
    /// let worn = "fn shade_surface(sample: SurfaceSample) -> Surface {
    ///     var surface = sample.surface;
    ///     surface.roughnes = 0.1;
    ///     return surface;
    /// }";
    /// let error = SurfaceShader::new("assets/worn.wgsl", worn).unwrap_err();
    /// assert_eq!((error.line, error.column), (3, 13));
    /// # Ok::<(), thrum_render::hook::HookError>(())
    /// ```
    pub fn new(name: &str, hook: &str) -> Result<Self, HookError> {
        let placed = placed(name, hook);
        let declared = scan(name, hook, Function::Surface)?;
        let head = format!("{BEFORE}{hook}{}", private_values(&declared));
        #[cfg(not(target_arch = "wasm32"))]
        {
            use super::{MOVES, check, check_layout, floats, own_function};
            let function = Function::Surface;
            own_function(
                &placed,
                &head,
                (function.name(), "SurfaceSample"),
                |given| given.name.as_deref() == Some("Surface"),
                function.signature(),
            )?;
            if declared.reach.is_some() {
                own_function(
                    &placed,
                    &head,
                    (MOVES, "PointSample"),
                    floats(wgpu::naga::VectorSize::Tri),
                    "fn move_surface(sample: PointSample) -> vec3<f32>",
                )?;
            }
            let whole = check(&placed, &harness(&head, &declared))?;
            check_layout(&placed, &whole, declared.inputs.as_deref())?;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = placed;
        Ok(Self {
            head: head.into(),
            file: name.into(),
            hook: hook.into(),
            declared: Arc::new(declared),
        })
    }

    /// The fields of the file's `Inputs`, where each lies in the block that is packed for it.
    #[must_use]
    pub fn inputs(&self) -> &[ShaderInputField] {
        self.declared.inputs.as_deref().unwrap_or_default()
    }

    /// The beginning of every module that draws with it: the file, after one line, and the private `thrum`
    /// and `inputs` that each entry sets before it asks the file anything.
    #[must_use]
    pub fn head(&self) -> &str {
        &self.head
    }

    /// Whether a point of its surface may not be there.
    #[must_use]
    pub fn cuts(&self) -> bool {
        self.declared.cuts
    }

    /// Whether it asks which pixels show something that is seen through.
    #[must_use]
    pub fn veils(&self) -> bool {
        self.declared.veil
    }

    /// How far it may move a point, in metres, if it moves any.
    #[must_use]
    pub fn reach(&self) -> Option<f32> {
        self.declared.reach
    }

    /// Whether its shadow is another than that of the plain shape.
    #[must_use]
    pub fn casts_its_own(&self) -> bool {
        self.cuts() || self.reach().is_some()
    }

    /// Whether what it draws changes by itself while time goes on.
    #[must_use]
    pub fn keeps_changing(&self) -> bool {
        self.declared.keeps_changing()
    }

    /// Whether a picture shows it otherwise than the one before for its clocks alone.
    #[must_use]
    pub fn goes_on(&self, before: &SurfacePicture, now: &SurfacePicture) -> bool {
        let [time, scene_time] = self.declared.clocks;
        time && before.time.to_bits() != now.time.to_bits()
            || scene_time && before.scene_time.to_bits() != now.scene_time.to_bits()
    }

    /// What a browser's compiler says against the file, if anything.
    pub async fn refusal(&self, module: &wgpu::ShaderModule) -> Option<HookError> {
        let info = module.get_compilation_info().await;
        let placed = placed(&self.file, &self.hook);
        let mut messages = info.messages.into_iter();
        messages.find_map(|message| placed.compiler_error(message))
    }
}

fn placed<'a>(name: &'a str, hook: &'a str) -> Placed<'a> {
    Placed {
        name,
        hook,
        function: Function::Surface,
        prefix: BEFORE.len(),
    }
}

/// What tells one field of an `Inputs` from the others where its name is too long to keep. Never zero.
///
/// ```
/// use thrum_render::hook::field_key;
/// assert_ne!(field_key("gone"), field_key("glow"));
/// ```
#[must_use]
pub const fn field_key(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash = 0x811c_9dc5_u32;
    let mut at = 0;
    while at < bytes.len() {
        hash = (hash ^ bytes[at] as u32).wrapping_mul(0x0100_0193);
        at += 1;
    }
    if hash == 0 { 1 } else { hash }
}

/// The surface shader that one thing wears, by its place in the scene's list, and the values it has of its
/// own: the [`field_key`] of a field of one `f32`, or zero for none, and the value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Worn {
    /// Which of [`SurfaceShaders`]' shaders.
    pub shader: usize,
    /// Its own values, over those that every thing with this shader has.
    pub own: [(u32, f32); OWN_VALUES],
    /// It is ground that is laid under the camera again and again: its own places are the world's.
    pub ground: bool,
}

impl Worn {
    /// Whether it has a value of its own.
    #[must_use]
    pub fn has_own(&self) -> bool {
        self.own.iter().any(|(field, _)| *field != 0)
    }
}

/// What every surface shader reads in one picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfacePicture {
    /// This screen's clock in seconds, which runs through a pause.
    pub time: f32,
    /// The scene's clock at the picture's own moment, which stands in a pause.
    pub scene_time: f32,
    /// What a glow of 1 is worth in the material table of the scene's own shapes, and of a model, whose glow
    /// counts from the luminance that is shown as white.
    pub glow: [f32; 2],
}

/// How a row of the scene's material table is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Part {
    /// By the scene, whole.
    #[default]
    Plain,
    /// Its shader says what the camera sees. Its shadow is the plain shape's.
    Lit,
    /// Its shader says what is there at all, and where.
    Shaped,
}

#[derive(Default)]
struct Held {
    shaders: Vec<SurfaceShader>,
    /// Goes up when a shader is replaced.
    version: u64,
    picture: SurfacePicture,
    /// The values of every thing with each shader, packed as the shader lays them out.
    blocks: Vec<Block>,
    /// What the things of each material row wear.
    rows: Vec<Option<Worn>>,
    /// Goes up when a row is drawn in another part.
    parted: u64,
}

/// The bytes that a shader reads its `Inputs` from.
pub type Block = [u8; BLOCK];

/// The surface shaders of a running 3D scene, and what this picture gives them. Clones share it: a game
/// writes one, the scene and whatever draws in it read the others.
#[derive(Clone, Default)]
pub struct SurfaceShaders(Arc<Mutex<Held>>);

impl std::fmt::Debug for SurfaceShaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.held();
        f.debug_struct("SurfaceShaders")
            .field("shaders", &held.shaders.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for SurfaceShaders {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl SurfaceShaders {
    /// The shaders that things in a scene may wear, in the order that [`Worn::shader`] counts.
    ///
    /// # Panics
    /// More than [`MAX_SURFACE_SHADERS`] of them.
    #[must_use]
    pub fn new(shaders: Vec<SurfaceShader>) -> Self {
        assert!(
            shaders.len() <= MAX_SURFACE_SHADERS,
            "too many surface shaders"
        );
        Self(Arc::new(Mutex::new(Held {
            blocks: vec![[0; BLOCK]; shaders.len()],
            shaders,
            ..Held::default()
        })))
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give the next picture its clocks.
    pub fn show(&self, picture: SurfacePicture) {
        self.held().picture = picture;
    }

    /// The values that every thing with a shader has, unless it has its own.
    pub fn give(&self, shader: usize, values: &[HookValue<'_>]) {
        let mut held = self.held();
        let held = &mut *held;
        if let (Some(shader), Some(block)) = (held.shaders.get(shader), held.blocks.get_mut(shader))
        {
            pack_shader_inputs(shader.inputs(), values, block);
        }
    }

    /// Say what the things of one row of the scene's material table wear.
    pub fn wear(&self, row: usize, worn: Option<Worn>) {
        let mut held = self.held();
        let held = &mut *held;
        if row >= held.rows.len() {
            if worn.is_none() {
                return;
            }
            held.rows.resize(row + 1, None);
        }
        let before = part(&held.shaders, held.rows[row].as_ref());
        held.rows[row] = worn;
        if part(&held.shaders, worn.as_ref()) != before {
            held.parted += 1;
        }
    }

    /// Draw with these from the next picture on, in the same places. Every one was checked.
    ///
    /// # Panics
    /// Another number of shaders than before.
    pub fn install(&self, shaders: Vec<SurfaceShader>) {
        let mut held = self.held();
        assert_eq!(
            held.shaders.len(),
            shaders.len(),
            "a scene keeps its shaders' places"
        );
        held.shaders = shaders;
        held.version += 1;
        held.parted += 1;
    }

    /// The shaders, and a number that is another when any of them was replaced.
    #[must_use]
    pub fn shaders(&self) -> (u64, Vec<SurfaceShader>) {
        let held = self.held();
        (held.version, held.shaders.clone())
    }

    /// The number of [`Self::shaders`] alone.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.held().version
    }

    /// What the next picture gives them.
    #[must_use]
    pub fn picture(&self) -> SurfacePicture {
        self.held().picture
    }

    /// What the things of a row of the material table wear.
    #[must_use]
    pub fn worn(&self, row: usize) -> Option<Worn> {
        self.held().rows.get(row).copied().flatten()
    }

    /// Extra world space a moving vertex can cover beyond the shape's own box.
    pub(crate) fn reach(&self, row: usize) -> Option<f32> {
        let held = self.held();
        let worn = held.rows.get(row)?.as_ref()?;
        held.shaders.get(worn.shader)?.reach()
    }

    /// The bytes that a thing's shader reads its `Inputs` from.
    #[must_use]
    pub fn block(&self, worn: &Worn) -> Block {
        let held = self.held();
        let mut block = held.blocks.get(worn.shader).copied().unwrap_or([0; BLOCK]);
        let fields = held
            .shaders
            .get(worn.shader)
            .map_or(&[][..], SurfaceShader::inputs);
        for (key, value) in worn.own.iter().filter(|(key, _)| *key != 0) {
            let mut fields = fields.iter().filter(|field| field.components == 1);
            if let Some(field) = fields.find(|field| field_key(&field.name) == *key) {
                let at = field.offset as usize;
                block[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        block
    }

    /// How the rows of the material table are drawn, if any of them is drawn in another way than when
    /// `parted` was the answer's number.
    pub(crate) fn parts(&self, parted: Option<u64>) -> Option<(u64, Vec<Part>)> {
        let held = self.held();
        if parted == Some(held.parted) {
            return None;
        }
        let parts = held
            .rows
            .iter()
            .map(|worn| part(&held.shaders, worn.as_ref()));
        Some((held.parted, parts.collect()))
    }
}

fn part(shaders: &[SurfaceShader], worn: Option<&Worn>) -> Part {
    match worn.and_then(|worn| shaders.get(worn.shader)) {
        None => Part::Plain,
        Some(shader) if shader.casts_its_own() => Part::Shaped,
        Some(_) => Part::Lit,
    }
}
