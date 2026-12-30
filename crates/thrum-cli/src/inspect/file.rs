//! File names and cooker failures shared by model and pose inspection.
use crate::refusal::Refusal;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use thrum_cook::inspect::InspectError;

pub(super) fn resolve(directory: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        directory.join(path)
    }
}

/// The refusal of a file that cannot be inspected.
pub(crate) fn refusal(error: &InspectError) -> Refusal {
    Refusal::told(error_json(error))
}

pub(super) fn error_json(error: &InspectError) -> Value {
    match error {
        InspectError::UnsupportedFormat {
            path,
            format,
            supported_cooker_formats,
            supported_inspect_formats,
        } => json!({
            "error": error.to_string(),
            "error_code": "unsupported-format",
            "path": path.display().to_string(),
            "format": format,
            "supported_cooker_formats": supported_cooker_formats,
            "supported_inspect_formats": supported_inspect_formats,
        }),
        InspectError::MissingInputs { path, missing } => json!({
            "error": error.to_string(),
            "error_code": "missing-inputs",
            "path": path.display().to_string(),
            "missing_inputs": missing,
        }),
        InspectError::InvalidSource { path, reason } => json!({
            "error": error.to_string(),
            "error_code": "invalid-source",
            "path": path.display().to_string(),
            "reason": reason,
        }),
        InspectError::Io { path, source } => json!({
            "error": error.to_string(),
            "error_code": "io-error",
            "path": path.display().to_string(),
            "reason": source.to_string(),
        }),
    }
}
