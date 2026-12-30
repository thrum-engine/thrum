//! Sections exposed by the tool and the printed shape of a tool's arguments.

use serde_json::{Value, json};
use std::fmt::Write as _;

pub(crate) const SECTIONS: &[&str] = &["capabilities", "commands", "tools", "errors", "settings"];

/// List a tool's arguments and the shapes inside them.
pub(crate) fn arguments(text: &mut String, schema: &Value, depth: usize) {
    shape(text, schema, "", depth);
}

fn shape(text: &mut String, schema: &Value, path: &str, depth: usize) {
    let required = schema["required"].as_array();
    for (name, field) in schema["properties"].as_object().into_iter().flatten() {
        let path = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}.{name}")
        };
        let mut kind = match &field["type"] {
            Value::String(kind) => kind.clone(),
            Value::Array(kinds) => kinds
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" or "),
            _ => "any value".to_owned(),
        };
        if let Some(allowed) = field["enum"].as_array() {
            let names: Vec<_> = allowed.iter().filter_map(Value::as_str).collect();
            kind = names.join("|");
        }
        if let (Some(least), Some(most)) = (field["minimum"].as_f64(), field["maximum"].as_f64()) {
            let _written = write!(kind, " {least} to {most}");
        }
        if required.is_some_and(|required| required.contains(&json!(name))) {
            kind.push_str(", required");
        }
        let about = field["description"].as_str().unwrap_or_default();
        let _written = write!(text, "\n{}- `{path}` ({kind}): {about}", "  ".repeat(depth));
        shape(text, field, &path, depth + 1);
        shape(text, &field["items"], &format!("{path}[]"), depth + 1);
    }
}
