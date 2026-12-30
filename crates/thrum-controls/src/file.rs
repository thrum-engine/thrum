//! Parameter files: authored values that hot reload into a running demo.

use crate::{ControlError, Controls, FileReport, Kind, Value, display::tidy};

impl Controls {
    /// Apply a parameter file: one JSON object of control keys to **display** values (the
    /// numbers a person sees in the panel, such as hours or degrees), booleans or strings.
    ///
    /// Authored content validates with tolerances: a slider value within half a step of the
    /// range is clamped; anything else invalid is reported and skipped.
    ///
    /// # Errors
    /// Refuses text that is not a JSON object; nothing is applied.
    pub fn apply_file(&mut self, json: &str) -> Result<FileReport, ControlError> {
        let entries: serde_json::Map<String, serde_json::Value> = serde_json::from_str(json)
            .map_err(|error| ControlError::InvalidFile(std::sync::Arc::new(error)))?;
        let mut report = FileReport::default();
        let mut edits = Vec::new();
        for (key, value) in entries {
            let edited = report.record(self.apply_entry(&key, &value));
            if self.resolver.is_some()
                && let Some(id) = self.find(&key)
            {
                edits.push((id, edited));
            }
        }
        self.resolve_edits(&edits);
        Ok(report)
    }

    fn apply_entry(&mut self, key: &str, value: &serde_json::Value) -> Result<bool, ControlError> {
        let id = self.lookup(key)?;
        let invalid = |cause: String| ControlError::InvalidValue {
            key: key.to_owned(),
            cause,
        };
        match (self.specs[id.index()].kind.clone(), value) {
            (
                Kind::Slider {
                    min,
                    max,
                    step,
                    display,
                },
                serde_json::Value::Number(number),
            ) => {
                let shown = number.as_f64().unwrap_or(f64::NAN);
                let engine = display.to_engine(shown);
                let tolerance = (step * 0.5).max((max - min) * 1e-4);
                if !engine.is_finite() || engine < min - tolerance || engine > max + tolerance {
                    return Err(invalid(format!(
                        "{shown} is outside {}–{} (display units); choose a value in that range",
                        tidy(display.to_display(min)),
                        tidy(display.to_display(max))
                    )));
                }
                self.edit_display_value(id, shown)
            }
            (Kind::Toggle, serde_json::Value::Bool(on)) => {
                self.edit_value_in_batch(id, Value::Flag(*on))
            }
            (Kind::Text, serde_json::Value::String(text)) => {
                if text.len() > crate::MAX_TEXT_BYTES || text.contains(['\n', '\r']) {
                    return Err(invalid(format!(
                        "text must be one line of at most {} bytes",
                        crate::MAX_TEXT_BYTES
                    )));
                }
                self.edit_value_in_batch(id, Value::Text(text.clone()))
            }
            (Kind::Table, _) => Err(invalid(
                "is a read-only table the app publishes; remove it from the file".to_owned(),
            )),
            (Kind::Readout { .. }, _) => Err(invalid(
                "is a readout the game publishes; remove it from the file".to_owned(),
            )),
            (Kind::Slider { .. }, _) => Err(invalid("needs a number in display units".to_owned())),
            (Kind::Toggle, _) => Err(invalid("needs true or false".to_owned())),
            (Kind::Text, _) => Err(invalid("needs a string".to_owned())),
        }
    }
}
