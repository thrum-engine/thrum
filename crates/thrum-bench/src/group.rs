//! The same grouping identifies an attempt in a record and its distribution in a report.

use serde::{Deserialize, Serialize};

/// Whether a timed edit-loop observation started from an empty cache or a warm session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunWarmth {
    /// Fresh scratch project with an empty Cargo target directory.
    Cold,
    /// Warm running session with a prepared project and cache.
    Warm,
}

/// Which surface was changed in an edit-loop observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditKind {
    /// Cold start from template creation with no post-start file edit.
    None,
    /// A `.ron` gameplay-tuning content record read by a rule.
    Parameter,
    /// A `.ron` surface-look content record read by a frame function.
    Material,
    /// Simulation rule code in `src/rules.rs`.
    Rule,
    /// A `.wgsl` sprite shader hook under `assets/`.
    Shader,
    /// A sprite-sheet `.png` asset under `assets/`.
    Asset,
}

/// The five surrounding-loop actions timed separately from cold and warm edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopAction {
    /// Running a multi-frame turn from a marked tick and rewinding.
    Experiment,
    /// Pairing a candidate turn against a pinned baseline.
    Comparison,
    /// Saving a faulty edit through receiving a structured diagnostic naming cause and location.
    Diagnosis,
    /// Saving a valid replacement after diagnosis through its verified changed submission.
    Recovery,
    /// Producing a verified playable export on the target.
    Presentation,
}

/// Grouping key that keeps cold/warm, edit type, loop action, device and scene strictly apart.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GroupKey {
    /// Edit-loop group: `(warmth, edit_kind, device, scene)`.
    Edit {
        /// Cold or warm run.
        warmth: RunWarmth,
        /// Edited surface (`none` for cold starts).
        edit_kind: EditKind,
        /// Target device name.
        device: String,
        /// Scene identifier.
        scene: String,
    },
    /// Surrounding-loop group: `(action, device, scene)`.
    Loop {
        /// Surrounding-loop action.
        action: LoopAction,
        /// Target device name.
        device: String,
        /// Scene identifier.
        scene: String,
    },
}

impl GroupKey {
    /// Short human-readable label for tables and logs.
    pub fn label(&self) -> String {
        match self {
            Self::Edit {
                warmth,
                edit_kind,
                device,
                scene,
            } => format!("{warmth:?}/{edit_kind:?} ({device}, {scene})").to_lowercase(),
            Self::Loop {
                action,
                device,
                scene,
            } => format!("loop/{action:?} ({device}, {scene})").to_lowercase(),
        }
    }
}
