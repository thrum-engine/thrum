//! A shader file that a game brings, and the engine's side of the bargain.
//!
//! A file holds one function, whose name says what it draws: [`Function`]. The engine says what the
//! function is given, declares the two clocks and the file's own `Inputs`, and puts the file in a module
//! of its own, whose lines keep their numbers. A file that is refused says which of its lines is wrong.

mod picture;
#[cfg(not(target_arch = "wasm32"))]
mod reserved;
mod scan;
mod sprite;
mod surface;
#[cfg(not(target_arch = "wasm32"))]
pub mod weight;

pub use picture::PictureShader;
#[cfg(not(target_arch = "wasm32"))]
pub use reserved::{TAKEN_PICTURE, TAKEN_SPRITE};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use scan::MOVES;
#[cfg(not(target_arch = "wasm32"))]
pub use scan::declared_in;
pub use scan::{BLOCK, HookValue, MAX_SHADER_INPUTS, ShaderInputField, pack_shader_inputs};
pub(crate) use scan::{Declared, scan};
pub use sprite::SpriteShader;
pub use surface::{
    MAX_SURFACE_SHADERS, OWN_VALUES, SurfacePicture, SurfaceShader, field_key, is_taken,
};

/// What a shader file draws, told by the function that it defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    /// `shade_sprite`: every sprite of a 2D scene.
    Sprite,
    /// `shade_surface`: the surface of the things in a 3D scene that wear it.
    Surface,
    /// `shade_picture`: the finished picture of a 3D scene.
    Picture,
}

impl Function {
    pub(crate) const ALL: [Self; 3] = [Self::Sprite, Self::Surface, Self::Picture];

    /// The function a file defines, or `None` for one that defines none of them.
    ///
    /// ```
    /// use thrum_shader_check::Function;
    ///
    /// let file = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
    /// assert_eq!(Function::of(file), Some(Function::Surface));
    /// assert_eq!(Function::of("// fn shade_surface\n"), None);
    /// ```
    #[must_use]
    pub fn of(file: &str) -> Option<Self> {
        scan::drawn_by(file)
    }

    /// The function's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sprite => "shade_sprite",
            Self::Surface => "shade_surface",
            Self::Picture => "shade_picture",
        }
    }

    /// How the file declares it.
    #[must_use]
    pub const fn signature(self) -> &'static str {
        match self {
            Self::Sprite => "fn shade_sprite(sample: SpriteSample) -> vec4<f32>",
            Self::Surface => "fn shade_surface(sample: SurfaceSample) -> Surface",
            Self::Picture => "fn shade_picture(sample: PictureSample) -> vec3<f32>",
        }
    }

    /// What a message calls such a file.
    pub(crate) const fn file(self) -> &'static str {
        match self {
            Self::Sprite => "a sprite shader",
            Self::Surface => "a surface shader",
            Self::Picture => "a picture shader",
        }
    }
}

/// What a file draws and the fields of its `Inputs`, once it is checked as the game that wears it checks it.
///
/// # Errors
/// What is wrong in the file, at its place there. A file that defines none of the functions is told of each.
///
/// ```
/// use thrum_shader_check::{Function, checked};
///
/// let file = "struct Inputs { gone: f32 }
/// fn shade_surface(sample: SurfaceSample) -> Surface {
///     var surface = sample.surface;
///     surface.there = thrum_noise(sample.place * 4.0) > inputs.gone;
///     return surface;
/// }";
/// let (function, inputs) = checked("assets/dissolve.wgsl", file)?;
/// assert_eq!((function, &*inputs[0].name), (Function::Surface, "gone"));
/// # Ok::<(), thrum_shader_check::HookError>(())
/// ```
pub fn checked(name: &str, hook: &str) -> Result<(Function, Vec<ShaderInputField>), HookError> {
    let function = Function::of(hook).ok_or_else(|| {
        let of = |function: Function| {
            let (what, signature) = (function.file(), function.signature());
            format!("{what} defines {signature}")
        };
        HookError {
            file: name.into(),
            line: 1,
            column: 1,
            message: format!(
                "this file draws nothing: {}",
                Function::ALL.map(of).join("; ")
            ),
        }
    })?;
    let inputs = match function {
        Function::Sprite => SpriteShader::new(name, hook)?.inputs().to_vec(),
        Function::Surface => SurfaceShader::new(name, hook)?.inputs().to_vec(),
        Function::Picture => PictureShader::new(name, hook)?.inputs().to_vec(),
    };
    Ok((function, inputs))
}

/// Smooth noise, for a file that asks for it. It is the engine's, so that a dissolve or a lava flow does
/// not begin with ten lines of it.
pub(crate) const NOISE: &str = "
fn thrum_noise_corner(cell: vec3<i32>) -> f32 {
    var v = vec3<u32>(bitcast<vec3<u32>>(cell)) * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    return f32(v.x >> 8u) / 16777215.0;
}
fn thrum_noise(at: vec3<f32>) -> f32 {
    let floor_at = floor(at);
    let cell = vec3<i32>(floor_at);
    let within = at - floor_at;
    let s = within * within * (3.0 - 2.0 * within);
    var rows: array<f32, 4>;
    for (var row = 0; row < 4; row++) {
        let corner = cell + vec3<i32>(0, row & 1, row >> 1u);
        rows[row] = mix(thrum_noise_corner(corner), thrum_noise_corner(corner + vec3<i32>(1, 0, 0)), s.x);
    }
    return mix(mix(rows[0], rows[1], s.y), mix(rows[2], rows[3], s.y), s.z);
}
";

/// Which pixels show a surface that is seen through, for a file that asks. They are others in each picture, so
/// that the pictures laid over one another make a veil of it. `thrum_pixel` is set by each entry.
pub(crate) const VEIL: &str = "
var<private> thrum_pixel: vec2<f32>;
fn thrum_veil(share: f32) -> bool {
    return fract(52.9829189 * fract(dot(thrum_pixel, vec2(0.06711056, 0.00583715)))) < share;
}
";

/// The clocks and the file's own values as each entry of a 3D module sets them, declared after the file.
pub(crate) fn private_values(declared: &Declared) -> String {
    let mut text = String::from(
        "\nstruct ThrumClocks { time: f32, scene_time: f32, }\nvar<private> thrum: ThrumClocks;\n",
    );
    if declared.inputs.is_some() {
        text.push_str("var<private> inputs: Inputs;\n");
    }
    if declared.noise {
        text.push_str(NOISE);
    }
    if declared.veil {
        text.push_str(VEIL);
    }
    text
}

/// Why a shader file was refused, at its place in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookError {
    /// Path supplied when the file was checked.
    pub file: String,
    /// One-based line number.
    pub line: usize,
    /// One-based column number.
    pub column: usize,
    /// Why it was refused.
    pub message: String,
}

impl std::fmt::Display for HookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

impl std::error::Error for HookError {}

/// A file in the module it is checked in: after one line of the engine's.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub(crate) name: &'a str,
    pub(crate) hook: &'a str,
    pub(crate) function: Function,
    /// Bytes of the engine's line before it.
    pub(crate) prefix: usize,
}

impl Placed<'_> {
    /// A refusal at the function itself, for what no line of the file is to blame for.
    pub(crate) fn at_function(&self, message: impl Into<String>) -> HookError {
        let hook = self.hook;
        let before = &hook[..scan::function_offset(hook, self.function).unwrap_or(0)];
        HookError {
            file: self.name.into(),
            line: 1 + before.matches('\n').count(),
            column: 1 + before.rsplit('\n').next().unwrap_or("").chars().count(),
            message: message.into(),
        }
    }

    /// The error of a browser's compiler, if it lies in the file.
    #[must_use]
    pub fn compiler_error(
        &self,
        line: u32,
        column: u32,
        offset: u32,
        message: String,
    ) -> Option<HookError> {
        (line > 1
            && offset as usize >= self.prefix
            && offset as usize <= self.prefix + self.hook.len())
        .then(|| HookError {
            file: self.name.into(),
            line: (line - 1) as usize,
            column: column as usize,
            message,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod check;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use check::{check, check_layout, floats, own_function};

#[cfg(test)]
mod tests;
