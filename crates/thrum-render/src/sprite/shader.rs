//! Game-authored sprite fragments and their checked uniform declarations.
use super::values;
use crate::{
    hook::{HookError, ShaderInputField},
    shaders::FlatShader,
};
use std::sync::Arc;

// A second entry point leaves the built-in shader and its pipeline unchanged.
// Reuse the pass's pixel-centre projection for the interpolated world point.
const ENTRY: &str = r"
override thrum_world_slots: u32 = 0u;

@fragment fn shade_world_sprite(input: Vertex) -> @location(0) vec4<f32> {
    return shade_world(input);
}

fn shade_world(input: Vertex) -> vec4<f32> {
    let base = sprite_colour(input);
    if input.row_index >= thrum_world_slots {
        return base;
    }
    let row = rows[input.row_index];
    let frame = frames[row.frame];
    let pixel = projected_pixels(input.clip.xy) / view.pixels_per_unit;
    let world_xy = (pixel + view.centre_low) + view.centre_high;
    return shade_sprite(SpriteSample(base,
        input.texel / vec2<f32>(frame.size), row.tint, world_xy));
}
";

// A lit scene's variant multiplies the shader's colour by the light buffer.
const LIT_ENTRY: &str = r"
@fragment fn shade_world_sprite_lit(input: Vertex) -> @location(0) vec4<f32> {
    return lit_colour(shade_world(input), input.row_index, input.clip);
}
";

/// A game-authored WGSL function taking a SpriteSample and returning a
/// premultiplied, linear fragment color. The interface pass is unaffected.
#[derive(Clone, Debug)]
pub struct SpriteShader {
    source: Arc<str>,
    declared: values::Declared,
}

impl SpriteShader {
    pub(super) fn declared(&self) -> &values::Declared {
        &self.declared
    }

    pub(super) fn keeps_changing(&self) -> bool {
        self.declared.0.clocks().contains(&true)
    }

    /// Link the checked CPU fragment with the renderer's sprite entry.
    /// # Errors
    /// Reports a declaration, signature or syntax error at its location in the asset.
    pub fn new(name: &str, hook: &str) -> Result<Self, HookError> {
        let checked = thrum_shader_check::SpriteShader::new(name, hook)?;
        let source = Self::compose_with(checked.head()).into();
        Ok(Self {
            source,
            declared: values::Declared(checked),
        })
    }

    /// Fields and offsets in the game's uniform block.
    pub fn inputs(&self) -> &[ShaderInputField] {
        self.declared.0.inputs()
    }

    /// Whether this file declares an input block.
    pub fn declares_inputs(&self) -> bool {
        self.declared.0.declares_inputs()
    }

    pub(crate) fn source(&self) -> &str {
        &self.source
    }
    /// The module a lit scene submits: the same module with the light applied after the hook.
    pub(crate) fn lit_source(&self) -> String {
        Self::lit(&self.source)
    }
    fn lit(module: &str) -> String {
        format!(
            "{module}{}{LIT_ENTRY}",
            crate::shaders::wgsl!("sprite/lit.wgsl")
        )
    }
    /// The module of a hook that reads none of the engine's values.
    pub(crate) fn compose(hook: &str) -> String {
        Self::compose_with(&thrum_shader_check::SpriteShader::plain(hook))
    }
    // The engine's declarations follow the hook, so the hook's lines keep their numbers.
    fn compose_with(head: &str) -> String {
        format!("{head}{}\n{ENTRY}", FlatShader::Sprite.source())
    }
    pub(crate) fn compose_lit(hook: &str) -> String {
        Self::lit(&Self::compose(hook))
    }
}
