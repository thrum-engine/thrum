//! Maker controls cross the window one way as local edits and the other as
//! published settings. A stale report must never erase a pending edit.

use thrum_app::Edits;
use thrum_controls::Controls;

#[derive(Clone, Default)]
pub(in crate::game::play) struct ScreenEdits {
    pub(super) settings: Vec<(String, serde_json::Value)>,
    #[cfg(thrum_ui)]
    pub(super) output: Option<thrum_app::OutputMetrics>,
}

impl Edits for ScreenEdits {
    fn merge(self, newer: Self) -> Self {
        let mut settings = self.settings;
        settings.extend(newer.settings);
        Self {
            settings,
            #[cfg(thrum_ui)]
            output: newer.output.or(self.output),
        }
    }

    fn is_empty(&self) -> bool {
        #[cfg(thrum_ui)]
        {
            self.output.is_none() && self.settings.is_empty()
        }
        #[cfg(not(thrum_ui))]
        {
            self.settings.is_empty()
        }
    }
}

pub(super) struct Panel {
    controls: Controls,
    settings_revision: u64,
    settings_count: usize,
}

impl Panel {
    fn new(controls: Controls, settings_count: usize) -> Self {
        Self {
            settings_revision: controls.revision(),
            controls,
            settings_count,
        }
    }

    #[cfg(not(feature = "dev"))]
    pub(super) fn empty() -> Self {
        Self::new(Controls::default(), 0)
    }

    /// What the maker edits beside the running game: its settings and the profiler.
    #[cfg(feature = "dev")]
    pub(super) fn of(mut controls: Controls) -> crate::Result<Self> {
        let settings = controls.specs().len();
        if settings != 0 {
            thrum_app::profile::declare(&mut controls)
                .map_err(|error| crate::Error::invalid("game panel", error.to_string()))?;
        }
        Ok(Self::new(controls, settings))
    }

    pub(super) fn controls(&self) -> &Controls {
        &self.controls
    }

    pub(super) fn controls_mut(&mut self) -> &mut Controls {
        &mut self.controls
    }

    #[cfg_attr(
        not(thrum_ui),
        expect(
            clippy::needless_update,
            reason = "without the interface, settings is the only field"
        )
    )]
    pub(super) fn edits(&mut self) -> ScreenEdits {
        let changes = self
            .controls
            .changed_since(self.settings_revision)
            .filter(|id| id.index() < self.settings_count)
            .filter_map(|id| {
                let spec = &self.controls.specs()[id.index()];
                let value = match (spec.kind(), self.controls.value(id)) {
                    (
                        thrum_controls::Kind::Slider { display, .. },
                        thrum_controls::Value::Number(n),
                    ) => serde_json::json!(display.to_display(*n)),
                    (thrum_controls::Kind::Toggle, thrum_controls::Value::Flag(on)) => {
                        serde_json::json!(on)
                    }
                    _ => return None,
                };
                Some((spec.key().to_owned(), value))
            })
            .collect();
        self.settings_revision = self.controls.revision();
        ScreenEdits {
            settings: changes,
            ..ScreenEdits::default()
        }
    }

    pub(super) fn reload(&mut self, settings: Option<Controls>) {
        let profiler_on = self
            .controls
            .find("profiler.enabled")
            .is_some_and(|id| matches!(self.controls.value(id), thrum_controls::Value::Flag(true)));
        let mut next = settings.unwrap_or_default();
        self.settings_count = next.specs().len();
        if self.settings_count != 0 {
            drop(thrum_app::profile::declare(&mut next));
            if profiler_on && let Some(id) = next.find("profiler.enabled") {
                drop(next.edit_value(id, thrum_controls::Value::Flag(true)));
            }
        }
        self.controls.replace_from(next);
        self.settings_revision = self.controls.revision();
    }

    pub(super) fn publish(&mut self, settings: Option<Controls>) {
        if let Some(settings) = settings
            && !self
                .controls
                .changed_since(self.settings_revision)
                .any(|id| id.index() < self.settings_count)
        {
            self.controls.publish_from(&settings);
            self.settings_revision = self.controls.revision();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Controls, Edits, Panel};
    use thrum_controls::Value;

    fn settings(name: &str) -> Controls {
        let mut settings = Controls::default();
        settings.toggle(name, "Sound", false).expect("toggle");
        settings
    }

    #[test]
    fn only_a_local_setting_reaches_the_game_and_it_survives_a_stale_report() {
        let mut panel = Panel::new(Controls::default(), 0);
        panel.reload(Some(settings("music")));
        let music = panel.controls().find("music").expect("music");
        let profiler = panel.controls().find("profiler.enabled").expect("profiler");
        for id in [music, profiler] {
            panel
                .controls_mut()
                .edit_value(id, Value::Flag(true))
                .expect("edit");
        }
        panel.publish(Some(settings("music")));
        assert_eq!(panel.edits().settings, [("music".to_owned(), true.into())]);
        assert!(panel.edits().is_empty());
        panel.publish(Some(settings("music")));
        assert!(matches!(panel.controls().value(music), Value::Flag(false)));
        assert!(panel.edits().is_empty());

        panel.reload(Some(settings("wind")));
        assert!(panel.controls().find("music").is_none());
        let next = panel
            .controls()
            .find("profiler.enabled")
            .expect("new profiler");
        assert!(matches!(panel.controls().value(next), Value::Flag(true)));
        assert!(panel.edits().is_empty());
    }
}
