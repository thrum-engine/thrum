pub(crate) mod births;
mod controller;
pub(in crate::game) use controller::ControllerRules;
mod emissions;
mod snapshot;
pub(crate) mod told;
pub(crate) mod whole;
pub(crate) use emissions::{Happened, ScreenEmissions};
use snapshot::EventHistory;
pub(crate) use snapshot::Snapshot;
pub(crate) mod presentation;
pub(crate) use presentation::Presentation;

use std::sync::Arc;

use crate::{
    Data, PlayerStatus,
    definition::column::controller::Columns,
    input::frame::session::{Sample, admitted},
    run::WorldRun,
};
use thrum_network::session::{ControllerInput, ControllerView};
/// Bind each selected column once at the controller boundary. Both the
/// interpolated pose and the character run sample these same endpoints.
#[expect(
    clippy::cast_possible_truncation,
    reason = "playout fraction is within 0..=1"
)]
pub(in crate::game) fn project(view: &ControllerView<Snapshot>) -> presentation::Character<'_> {
    fn motion<T: Data>(view: &ControllerView<Snapshot>) -> Option<presentation::Motion<'_, T>> {
        Some(presentation::Motion {
            to: view.current.columns.get()?,
            from: view.previous.columns.get(),
        })
    }

    let entity = view.current.entity;
    let scene_entry = view.current.state.stage.scene_entry;
    presentation::Character {
        entity,
        scene_entry,
        tick: view.tick,
        predicted: view.predicted,
        alpha: view.interpolation as f32,
        cut: view.previous.entity != entity
            || view.previous.state.stage.scene_entry != scene_entry
            || view.current.state.hierarchy.cuts.contains(entity),
        two: motion(view),
        three: motion(view),
    }
}

/// Prediction borrows the session's diagnostic output, not its world.
#[derive(Clone)]
pub(crate) struct Rules {
    pub(in crate::game) controller: Arc<ControllerRules>,
    #[cfg(feature = "dev")]
    pub(in crate::game) diagnostics: crate::fault::Diagnostics,
}

impl Snapshot {
    pub(in crate::game) fn available(&self) -> bool {
        !self.failed
    }

    pub(in crate::game) fn capture(
        world: &WorldRun,
        tick: u64,
        slot: usize,
        controller: &ControllerRules,
    ) -> Option<Self> {
        let confirmed = world.state();
        let occupant = confirmed.players.roster.occupant(slot)?;
        let entity = occupant
            .character
            .filter(|_| occupant.status == PlayerStatus::Here)?;
        let handle = world.runtime().handle(entity.stable())?;
        let reads = controller.reads(confirmed.stage.scene);
        let bindings = world.authority().bindings();
        let view = world.read();
        let columns = Columns::read(&reads.columns, bindings, &view, handle);
        let state = confirmed.for_controller(occupant.player, entity);
        let resources = confirmed.resources.project(&reads.resources);
        let player = occupant.player;
        Some(Snapshot {
            tick,
            entity,
            player,
            state,
            columns,
            resources: Arc::new(resources),
            failed: false,
            emissions: EventHistory::default(),
        })
    }
    pub(in crate::game) fn step(
        mut snapshot: Snapshot,
        input: &ControllerInput<'_, Sample>,
        rules: &Rules,
    ) -> Snapshot {
        snapshot.tick += 1;
        if !snapshot.state.paused()
            && let Some(pause) = &mut snapshot.state.pause
        {
            pause.begin_tick();
        }
        if !snapshot.state.rules_wait() {
            if let Some(pause) = &mut snapshot.state.pause {
                pause.game_tick += 1;
            }
            if snapshot.state.stage.phase.is_some() {
                snapshot.state.stage.phase_clock.advance();
            }
            // A control rule that reads the wind must read what the host's will.
            if snapshot.resources.get::<crate::Weather>().is_some() {
                let resources = Arc::make_mut(&mut snapshot.resources);
                crate::weather::step(resources);
            }
            snapshot.state.players.input.admit(
                snapshot.player,
                &admitted(input.axes, input.actions),
                false,
            );
        }
        if !snapshot.failed {
            #[cfg(feature = "dev")]
            let _silent = rules.diagnostics.silent();
            snapshot.failed = rules.controller.step(&mut snapshot).is_err();
        }
        snapshot
    }

    pub(in crate::game) fn same_bits(first: &Snapshot, second: &Snapshot) -> bool {
        let a = &first.state;
        let b = &second.state;
        #[cfg(not(thrum_flat))]
        if !a.environment.level3d.same(&b.environment.level3d) {
            return false;
        }
        !first.failed
            && !second.failed
            && first.tick == second.tick
            && first.player == second.player
            && first.entity == second.entity
            && first.columns.matches(&second.columns)
            && a.stage.scene == b.stage.scene
            && a.stage.scene_value == b.stage.scene_value
            && a.stage.scene_entry == b.stage.scene_entry
            && a.stage.scene_entered == b.stage.scene_entered
            && a.stage.phase == b.stage.phase
            && a.stage.phase_clock.same_encoding(&b.stage.phase_clock)
            && a.pause == b.pause
            && a.random.seed == b.random.seed
            && (Arc::ptr_eq(&first.resources, &second.resources)
                || first.resources == second.resources)
            && a.players
                .input
                .controller_matches(&b.players.input, first.player.seat())
            && (Arc::ptr_eq(&a.environment.level, &b.environment.level)
                || a.environment.level.same_recipe(&b.environment.level))
    }
}
