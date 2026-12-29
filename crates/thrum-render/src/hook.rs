//! Game shader modules and the values carried from a picture into its GPU passes.
//! File syntax and input layout are shared with the CPU-only tool through `thrum-shader-check`.
mod judge;
mod picture;
mod surface;

pub use judge::Judged;
pub(crate) use judge::refusal;
pub use picture::{GradePicture, PictureChange, PictureShaders};
pub(crate) use surface::Part;
pub use surface::{Block, SurfaceShaders, Worn};
pub(crate) use thrum_shader_check::BLOCK;
pub use thrum_shader_check::{
    Function, HookError, HookValue, MAX_SHADER_INPUTS, MAX_SURFACE_SHADERS, OWN_VALUES,
    PictureShader, ShaderInputField, SurfacePicture, SurfaceShader, checked, field_key, is_taken,
    pack_shader_inputs,
};

#[cfg(test)]
mod tests;
