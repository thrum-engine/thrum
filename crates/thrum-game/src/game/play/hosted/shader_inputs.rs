//! The values a picture's sprite shader reads from this screen.

use thrum_render::hook::HookValue;

impl From<&crate::definition::shader::ShaderEntry> for HookValue<'static> {
    fn from(entry: &crate::definition::shader::ShaderEntry) -> Self {
        Self {
            name: entry.field,
            components: entry.components,
            value: entry.value,
        }
    }
}

/// Read only this shader's inputs. The host gives the allocation back after submission.
pub(super) fn fill(
    shader: Option<crate::ShaderAsset>,
    inputs: Option<&crate::ShaderInputs>,
    recycled: &mut Vec<HookValue<'static>>,
) -> Vec<HookValue<'static>> {
    let mut values = std::mem::take(recycled);
    if let (Some(shader), Some(inputs)) = (shader, inputs) {
        values.extend(inputs.of(shader.0).map(HookValue::from));
    }
    values
}
