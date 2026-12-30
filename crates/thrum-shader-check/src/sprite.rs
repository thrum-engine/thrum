//! Sprite inputs, clocks and the file linked into each sprite pass.
use crate::{
    scan::{Declared, ShaderInputField, scan},
    source::{Function, HookError, Placed},
};
use std::sync::Arc;

const SAMPLE: &str = "struct SpriteSample { color: vec4<f32>, uv: vec2<f32>, tint: vec4<f32>, world_xy: vec2<f32>, }\n";

const CLOCKS: &str = "struct ThrumClocks { time: f32, scene_time: f32, }\n\
@group(1) @binding(14) var<uniform> thrum: ThrumClocks;\n";
/// The game's values, declared only for a hook whose file declares `Inputs`.
const INPUTS: &str = "@group(1) @binding(15) var<uniform> inputs: Inputs;\n";

/// The engine's declarations a hook's module is composed with, placed after the hook so its
/// lines keep their numbers.
fn declarations(declared: &Declared) -> String {
    let mut text = String::new();
    if declared.clocks.contains(&true) {
        text.push_str(CLOCKS);
    }
    if declared.inputs.is_some() {
        text.push_str(INPUTS);
    }
    if declared.noise {
        text.push_str(crate::preamble::NOISE);
    }
    text
}

/// A game's checked sprite function and its uniform declarations.
#[derive(Clone, Debug)]
pub struct SpriteShader {
    head: Arc<str>,
    file: Arc<str>,
    hook: Arc<str>,
    declared: Arc<Declared>,
}

impl SpriteShader {
    /// Check the submitted function in a fragment entry with its actual uniform bindings.
    /// # Errors
    /// Reports syntax, layout, signature and stage errors at their location in the file.
    pub fn new(name: &str, hook: &str) -> Result<Self, HookError> {
        let placed = placed(name, hook);
        let expected = || placed.at_function(format!("expected {}", Function::Sprite.signature()));
        if hook.trim().is_empty() {
            return Err(expected());
        }
        // The engine's values are read from the file's own text, the same on every target,
        // so a browser binds the layout the native check proved.
        let declared = scan(name, hook, Function::Sprite)?;
        let head = format!("{SAMPLE}{hook}\n{}", declarations(&declared));
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::check::{check, check_layout, floats, own_function};

            let function = Function::Sprite;
            own_function(
                &placed,
                &head,
                (function.name(), "SpriteSample"),
                floats(naga::VectorSize::Quad),
                function.signature(),
            )?;
            let harness = format!(
                "{head}\n@fragment fn shade_world_sprite() -> @location(0) vec4f {{ return shade_sprite(SpriteSample()); }}"
            );
            let whole = check(&placed, &harness)?;
            check_layout(&placed, &whole, declared.inputs.as_deref())?;
        }
        Ok(Self {
            head: head.into(),
            file: name.into(),
            hook: hook.into(),
            declared: Arc::new(declared),
        })
    }

    /// The fields of the file's `Inputs`, where each lies in the block the pass binds. Empty
    /// for a file that declares no `Inputs`.
    #[must_use]
    pub fn inputs(&self) -> &[ShaderInputField] {
        self.declared.inputs.as_deref().unwrap_or_default()
    }

    /// Whether the file declares `Inputs`.
    #[must_use]
    pub fn declares_inputs(&self) -> bool {
        self.declared.inputs.is_some()
    }

    /// The two clocks read by this file.
    pub fn clocks(&self) -> [bool; 2] {
        self.declared.clocks
    }

    /// The line, file and uniforms that precede the renderer's own module.
    pub fn head(&self) -> &str {
        &self.head
    }

    /// Link a file without clock or value declarations.
    pub fn plain(hook: &str) -> String {
        format!("{SAMPLE}{hook}\n")
    }

    /// Location of the file in a compiled module.
    pub fn placed(&self) -> Placed<'_> {
        placed(&self.file, &self.hook)
    }
}

fn placed<'a>(name: &'a str, hook: &'a str) -> Placed<'a> {
    Placed {
        name,
        hook,
        function: Function::Sprite,
        prefix: SAMPLE.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scan(name: &str, hook: &str) -> Result<Declared, HookError> {
        crate::scan::scan(name, hook, Function::Sprite)
    }

    #[test]
    fn fields_follow_the_uniform_layout() {
        let declared = scan(
            "a.wgsl",
            "struct Inputs { a: f32, b: vec2<f32>, c: vec3f, d: f32, e: vec4<f32> }\n",
        )
        .unwrap();
        let offsets: Vec<_> = declared
            .inputs
            .unwrap()
            .iter()
            .map(|field| (field.name.clone(), field.offset))
            .collect();
        assert_eq!(
            offsets,
            [("a", 0), ("b", 8), ("c", 16), ("d", 28), ("e", 32)].map(|(n, o)| (n.into(), o))
        );
    }

    #[test]
    fn comments_hide_words() {
        let declared = scan("a.wgsl", "// thrum var\n/* struct Inputs { a: i32 } */\n").unwrap();
        assert!(declared.clocks == [false; 2] && declared.inputs.is_none());
    }
}
