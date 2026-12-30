//! Drives the window's input handlers from a bounded fixture after an actual submission.

use std::{collections::VecDeque, path::PathBuf, time::Instant};

use serde_json::{Value, json};
use winit::event::ElementState;

use crate::KeyCode;

/// File paths for an unattended input qualification run in the ordinary window.
#[derive(Clone)]
pub struct InterfaceScript {
    /// Read the scripted actions from this JSON file.
    pub input: PathBuf,
    /// Write the game's record of those actions here.
    /// A checkpoint action also writes the steps so far with extension `checkpoint.json`.
    pub output: PathBuf,
}

pub(super) struct Script {
    steps: VecDeque<Value>,
    log: Vec<Value>,
    last: usize,
    output: PathBuf,
}

/// One admitted step. Keep the witness and timestamp with the action until it succeeds.
pub(super) struct Step {
    pub(super) action: Action,
    event_at: f64,
    witness: Value,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Key {
        code: KeyCode,
        state: ElementState,
        command: bool,
        repeat: bool,
    },
    Cursor([f64; 2]),
    Button(ElementState),
    Touch {
        point: [f64; 2],
        id: u64,
        state: ElementState,
    },
    Recover,
    Observe,
    Checkpoint,
}

impl Script {
    pub(super) fn new(config: &InterfaceScript) -> Result<Self, String> {
        let bytes = std::fs::read(&config.input).map_err(|error| error.to_string())?;
        let steps: VecDeque<Value> =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        if steps.is_empty() || steps.len() > 256 {
            return Err("interface script requires 1..=256 actions".into());
        }
        Ok(Self {
            steps,
            log: Vec::new(),
            last: 0,
            output: config.output.clone(),
        })
    }

    pub(super) fn ready(
        &self,
        presented: usize,
        origin: Instant,
        report: impl FnOnce() -> Option<String>,
    ) -> Result<Option<Step>, String> {
        let Some(step) = self.steps.front() else {
            return Ok(None);
        };
        let after = usize::try_from(step["after"].as_u64().unwrap_or(1))
            .map_err(|error| error.to_string())?;
        if presented < self.last.saturating_add(after) {
            return Ok(None);
        }
        let report = report().ok_or("missing interface witness")?;
        let witness: Value = serde_json::from_str(&report).map_err(|error| error.to_string())?;
        if witness["drawn"].is_null() {
            return Ok(None);
        }
        let event_at = origin.elapsed().as_secs_f64() * 1000.0;
        let action = step["action"]
            .as_str()
            .ok_or("interface step needs an action")?;
        Ok(Some(Step {
            action: Action::read(action, step, &witness)?,
            event_at,
            witness,
        }))
    }

    pub(super) fn record(
        &mut self,
        step: Step,
        presented: usize,
        device: u64,
        final_witness: impl FnOnce() -> Option<String>,
    ) -> Result<(), String> {
        let Step {
            action,
            event_at,
            witness,
        } = step;
        let point = match action {
            Action::Cursor(point) | Action::Touch { point, .. } => Some(point),
            _ => None,
        };
        let checkpoint = matches!(action, Action::Checkpoint);
        self.last = presented;
        self.log.push(json!({
            "step": self.steps.pop_front(), "time_ms": event_at, "presented": presented,
            "device": device, "before": witness, "position_px": point,
        }));
        if checkpoint {
            let checkpoint = json!({"steps": self.log});
            std::fs::write(
                self.output.with_extension("checkpoint.json"),
                checkpoint.to_string(),
            )
            .map_err(|error| error.to_string())?;
        }
        if self.steps.is_empty() {
            let complete = json!({"steps": self.log, "final": final_witness()});
            std::fs::write(&self.output, complete.to_string())
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

impl Action {
    fn read(action: &str, step: &Value, witness: &Value) -> Result<Self, String> {
        let state = if step["down"].as_bool().unwrap_or(true) {
            ElementState::Pressed
        } else {
            ElementState::Released
        };
        match action {
            "key" => Ok(Self::Key {
                code: step["code"]
                    .as_str()
                    .and_then(KeyCode::from_code)
                    .ok_or("unknown scripted physical key")?,
                state,
                command: step["command"].as_bool().unwrap_or(false),
                repeat: step["repeat"].as_bool().unwrap_or(false),
            }),
            "cursor" => Ok(Self::Cursor(scripted_point(step, witness)?)),
            "button" => Ok(Self::Button(state)),
            "touch" => Ok(Self::Touch {
                point: scripted_point(step, witness)?,
                id: step["id"].as_u64().ok_or("touch needs an id")?,
                state,
            }),
            "recover" => Ok(Self::Recover),
            "observe" => Ok(Self::Observe),
            "checkpoint" => Ok(Self::Checkpoint),
            _ => Err(format!("unknown interface step {action}")),
        }
    }
}

fn pair(value: &Value) -> Option<[f64; 2]> {
    Some([value[0].as_f64()?, value[1].as_f64()?])
}

fn scripted_point(step: &Value, witness: &Value) -> Result<[f64; 2], String> {
    if let Some(point) = pair(&step["point"]) {
        return Ok(point);
    }
    let id = step["control"]
        .as_u64()
        .ok_or("script needs an output pixel or control")?;
    let entry = witness["boxes"]
        .as_array()
        .and_then(|boxes| boxes.iter().find(|entry| entry[0].as_u64() == Some(id)))
        .ok_or_else(|| format!("script control {id} has no submitted box"))?;
    let origin = pair(&entry[1]).ok_or("missing control origin")?;
    let size = pair(&entry[2]).ok_or("missing control size")?;
    let scale = witness["scale"].as_f64().ok_or("missing submitted scale")?;
    Ok(std::array::from_fn(|axis| {
        (size[axis].mul_add(0.5, origin[axis]) * scale).round()
    }))
}

#[cfg(test)]
mod tests {
    use super::{Action, Script};
    use serde_json::json;
    use std::{path::PathBuf, time::Instant};

    #[test]
    fn only_a_successful_step_records_the_actual_submitted_control() {
        let start = Instant::now();
        let cursor = json!({"action":"cursor","control":5,"after":2});
        let mut script = Script {
            steps: [cursor.clone(), json!({"action":"observe"})].into(),
            log: Vec::new(),
            last: 1,
            output: PathBuf::new(),
        };
        assert!(script.ready(2, start, || None).unwrap().is_none());
        assert!(
            script
                .ready(3, start, || Some("{}".to_owned()))
                .unwrap()
                .is_none()
        );
        let shown =
            |scale| Some(json!({"drawn":1,"scale":scale,"boxes":[[5,[4,6],[8,10]]]}).to_string());
        // A refused handler leaves the action in place. Retry on a new picture.
        let first = script.ready(3, start, || shown(1)).unwrap().unwrap();
        assert!(matches!(first.action, Action::Cursor(_)));
        let next = script.ready(4, start, || shown(2)).unwrap().unwrap();
        script.record(next, 4, 9, || None).unwrap();
        assert_eq!(script.steps.len(), 1);
        assert_eq!(script.log.len(), 1);
        let entry = &script.log[0];
        assert_eq!(entry["step"], cursor);
        assert_eq!(entry["position_px"], json!([16.0, 22.0]));
        assert_eq!(entry["device"], 9);
        assert_eq!(entry["presented"], 4);
    }
}
