//! The finished picture in a game's own hands: what the file is given, and what the display is told in a
//! picture.

use crate::preamble::private_values;
use crate::{
    scan::{Declared, ShaderInputField, scan},
    source::{Function, HookError, Placed},
};
use std::sync::Arc;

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
    /// Does this file read the display clock or the scene clock?
    #[must_use]
    pub fn keeps_changing(&self) -> bool {
        self.declared.keeps_changing()
    }

    /// Check a file, natively by the renderer's own compiler. A browser takes a file that was checked
    /// when the game was built or saved.
    ///
    /// # Errors
    /// A declaration, signature or syntax error has a location in the file.
    ///
    /// ```
    /// use thrum_shader_check::PictureShader;
    ///
    /// let grey = "fn shade_picture(sample: PictureSample) -> vec3<f32> {
    ///     return vec3(dot(sample.colour, vec3(0.2, 0.7, 0.1)));
    /// }";
    /// let error = PictureShader::new("assets/grey.wgsl", grey).unwrap_err();
    /// assert_eq!((error.line, error.column), (2, 28));
    /// # Ok::<(), thrum_shader_check::HookError>(())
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
            use crate::check::{check, check_layout, floats, own_function};
            let placed = shader.placed();
            own_function(
                &placed,
                &format!("{}{ASKED}", shader.head),
                (Function::Picture.name(), "PictureSample"),
                floats(naga::VectorSize::Tri),
                Function::Picture.signature(),
            )?;
            let input = if shader.declared.inputs.is_some() {
                "@group(0) @binding(12) var<uniform> made_values: Inputs;"
            } else {
                ""
            };
            let text = format!(
                "{}{ASKED}{input}\n@fragment fn made_by_the_game() -> @location(0) vec4f {{ return vec4f(shade_picture(PictureSample()), 1.0); }}",
                shader.head
            );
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
    pub fn head(&self) -> &str {
        &self.head
    }

    /// Location of the file in a compiled module.
    pub fn placed(&self) -> Placed<'_> {
        Placed {
            name: &self.file,
            hook: &self.hook,
            function: Function::Picture,
            prefix: BEFORE.len(),
        }
    }
}
