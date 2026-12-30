//! Compile the shared trial definition once. Every seed gets its own launch and session.

use std::{num::NonZeroUsize, sync::Arc};
use thrum_playtest::protocol::Settings;

use super::{Bot, Playtest, Scenario, Source};
use {
    crate::game::host::description::Launch,
    crate::game::host::handle::GameDefinition,
    crate::game::host::recording::Hands,
    crate::game::{restart, save},
    crate::runtime::Resources,
    crate::settings::Panel,
    crate::{Game, Result, TestGame},
};

#[cfg(test)]
mod tests;

impl Game {
    /// The game's shared resources with these settings set, and the controls that hold them.
    pub(super) fn with_settings(
        &self,
        asked: &Settings,
    ) -> Result<(Vec<crate::data::value::ValueRef>, Panel)> {
        let mut world = Resources::default();
        for resource in &self.description.resources {
            world.install(resource.as_ref(), false);
        }
        Panel::for_trial(world, &self.description.shared_settings, asked)
    }

    pub(super) fn trials(mut self, epoch: crate::ids::Epoch) -> Result<Trials> {
        let scenarios = std::mem::take(&mut self.description.playtests);
        let first = self.first;
        let (definition, launch) = self.compile(first(), epoch)?;
        Ok(Trials {
            definition,
            scenarios,
            first,
            setup: launch.setup,
        })
    }
}

/// A search shares this immutable value across all its threads. Only the scenario
/// function is called again to create the bot and the measures for each seed.
pub(super) struct Trials {
    definition: Arc<GameDefinition>,
    scenarios: Vec<Scenario>,
    first: fn() -> crate::data::value::ValueRef,
    setup: save::Setup,
}

impl Trials {
    pub(super) fn scenarios(&self) -> &[Scenario] {
        &self.scenarios
    }

    pub(super) fn rate(&self) -> u32 {
        self.definition.program().rate()
    }

    pub(super) fn start_play(
        &self,
        test: &mut Playtest,
        settings: &Settings,
        hands: Option<&Hands>,
        wants_picture: bool,
    ) -> Result<TestGame> {
        let count = test
            .numbers
            .iter()
            .filter_map(|number| match number.source {
                Source::Events(kind) => Some(kind),
                _ => None,
            });
        // Old callbacks can inspect any screen. A narrow turn and event
        // counters need only the session, even when the scene declares frames.
        let viewer = wants_picture
            || hands.is_some()
            || matches!(test.bot, Some(Bot::Legacy(_)))
            || !test.ends.is_empty()
            || test
                .numbers
                .iter()
                .any(|number| !matches!(number.source, Source::Events(_)));
        #[cfg(feature = "sound")]
        let viewer = viewer || test.listens;
        let mode = crate::game::session::SessionMode::trial(count, test.bot.is_some(), viewer);
        let definition = &self.definition;
        let overrides = if settings.is_empty() {
            Vec::new()
        } else {
            Panel::for_trial(
                definition.defaults(),
                definition.shared_settings(),
                settings,
            )?
            .0
        };
        let set = !overrides.is_empty();
        let value = test.scene.take().unwrap_or_else(self.first);
        definition
            .program()
            .content
            .check_value(value.as_ref(), || value.label().to_owned())?;
        let (entry, setup) = match hands {
            Some(record) => record.entry(),
            None => (restart::Entry::Ordinary, self.setup.for_trial()?),
        };
        let launch = Launch {
            diagnostics: crate::fault::Diagnostics::default(),
            value,
            overrides,
            setup,
            crew: Some(thrum_core::sim::CrewPolicy::Serial),
            mode,
        };
        let mut world = definition.start(launch, test.seed, NonZeroUsize::MIN, &entry)?;
        if set {
            // Settings are part of the world image. The default scene alone cannot recreate them.
            world.session.record_mut().initial_entry = None;
        }
        Ok(world)
    }
}
