//! Game shader modules and the values carried from a picture into its GPU passes.
//! File syntax and input layout are shared with the CPU-only tool through `thrum-shader-check`.
mod judge;
mod picture;
mod surface;

pub use judge::Judged;
pub use picture::{GradePicture, PictureChange, PictureShaders};
pub(crate) use surface::Part;
pub use surface::{Block, SurfaceShaders, Worn};
pub(crate) use thrum_shader_check::BLOCK;
pub use thrum_shader_check::{
    Function, HookError, HookValue, MAX_SHADER_INPUTS, MAX_SURFACE_SHADERS, OWN_VALUES,
    PictureShader, ShaderInputField, SurfacePicture, SurfaceShader, checked, field_key, is_taken,
    pack_shader_inputs,
};

/// Only a message within the author's source belongs to the asset.
pub(crate) async fn refusal(
    placed: thrum_shader_check::Placed<'_>,
    module: &wgpu::ShaderModule,
) -> Option<HookError> {
    let info = module.get_compilation_info().await;
    info.messages.into_iter().find_map(|message| {
        if message.message_type != wgpu::CompilationMessageType::Error {
            return None;
        }
        let at = message.location?;
        placed.compiler_error(at.line_number, at.line_position, at.offset, message.message)
    })
}

#[cfg(test)]
mod tests;
