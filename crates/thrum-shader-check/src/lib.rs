//! A shader file that a game brings, and the engine's side of the bargain.
//!
//! A file holds one function, whose name says what it draws: [`Function`]. The engine says what the
//! function is given, declares the two clocks and the file's own `Inputs`, and puts the file in a module
//! of its own, whose lines keep their numbers. A file that is refused says which of its lines is wrong.

#[cfg(not(target_arch = "wasm32"))]
mod check;
mod picture;
mod preamble;
mod reserved;
mod scan;
mod source;
mod sprite;
mod surface;
#[cfg(not(target_arch = "wasm32"))]
pub mod weight;

pub use picture::PictureShader;
pub use reserved::is_taken;
#[cfg(not(target_arch = "wasm32"))]
pub use reserved::{TAKEN_PICTURE, TAKEN_SPRITE};
#[cfg(not(target_arch = "wasm32"))]
pub use scan::declared_in;
pub use scan::{BLOCK, HookValue, MAX_SHADER_INPUTS, ShaderInputField, pack_shader_inputs};
pub use source::{Function, HookError, Placed};
pub use sprite::SpriteShader;
pub use surface::{MAX_SURFACE_SHADERS, OWN_VALUES, SurfacePicture, SurfaceShader, field_key};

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

#[cfg(test)]
mod tests;
