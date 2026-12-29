//! The hand adjustments carried into a fresh scene or a replacement game.
use crate::ids::location::Made;
use serde::{Deserialize, Serialize};

/// What was set by hand in the scenes of this game, which the next build of it takes over.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Tuned(Vec<Turned>);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Turned {
    /// By its name, since the next build may have another scene before it.
    scene: String,
    key: String,
    value: f32,
    /// What the scene itself has there, where that is known. It may lie outside what a slider usually
    /// needs, and the way back to it stays open.
    own: Option<f32>,
}

impl Tuned {
    pub(crate) const NONE: Self = Self(Vec::new());

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn for_each(&mut self, mut apply: impl FnMut(&str, &str, f32, &mut Option<f32>)) {
        for setting in &mut self.0 {
            apply(
                &setting.scene,
                &setting.key,
                setting.value,
                &mut setting.own,
            );
        }
    }

    pub(crate) fn at(&self, scene: &str, key: &str) -> Option<&Turned> {
        self.0
            .iter()
            .find(|setting| setting.key == key && setting.scene == scene)
    }

    pub(crate) fn set(&mut self, scene: String, key: &str, value: Option<f32>, own: Option<f32>) {
        self.0
            .retain(|setting| setting.key != key || setting.scene != scene);
        if let Some(value) = value {
            self.0.push(Turned {
                scene,
                key: key.to_owned(),
                value,
                own,
            });
        }
    }
}

impl Turned {
    pub(crate) fn own(&self) -> Option<f32> {
        self.own
    }
}

/// The lines that say how a scene is seen.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lines {
    pub(crate) sky: Made,
    pub(crate) camera: Made,
}
