use std::{any::TypeId, sync::Arc};

use thrum_core::sim::Executor;

use crate::definition::{
    program::{Program, Step},
    scene::{Landing, Names},
};
use crate::game::multiplayer::prediction::Snapshot;
use crate::{
    Result, Tick, TickNumber,
    fault::{self, At},
    rule::{
        Invocation, ReadContextParts,
        access::{Bindings, Column},
        params::Context,
    },
    run::edits::Changes,
    runtime::Candidate,
};

#[derive(Default)]
pub(crate) struct Reads {
    pub(crate) columns: Vec<Column>,
    pub(crate) resources: Vec<TypeId>,
}

pub(crate) struct ControllerRules {
    scenes: Vec<Vec<(usize, Arc<Step>)>>,
    reads: Vec<Reads>,
    /// The first control function that a copy of its character alone cannot answer, and what in it asks for more.
    waits: Option<(&'static str, String)>,
    names: Arc<Names>,
    content: Arc<crate::content::Catalog>,
    rate: u32,
}

impl Program {
    pub(crate) fn controller_rules(&self) -> ControllerRules {
        let mut scenes = vec![Vec::new(); self.plans().len()];
        let mut reads: Vec<_> = (0..scenes.len()).map(|_| Reads::default()).collect();
        let mut waits = None;
        for (id, slot) in self.slots().iter().enumerate() {
            let step = &slot.step;
            let Step::Main(scene, _, rule) = step.as_ref() else {
                continue;
            };
            if !rule.control || rule.unpredicted {
                continue;
            }
            if let Some(more) = std::iter::once(&rule.invoke.signature)
                .chain(rule.conditions.iter().map(|condition| &condition.signature))
                .find_map(|signature| {
                    signature.needs_the_world(|id| crate::physics::Hooks::for_column(id).is_some())
                })
            {
                waits.get_or_insert_with(|| (rule.invoke.name, more.to_owned()));
                continue;
            }
            scenes[*scene].push((id, Arc::clone(&slot.step)));
            let reads = &mut reads[*scene];
            for signature in std::iter::once(&rule.invoke.signature)
                .chain(rule.conditions.iter().map(|condition| &condition.signature))
            {
                for (column, _) in signature.columns() {
                    if !reads.columns.iter().any(|entry| entry.key == column.key) {
                        reads.columns.push(column);
                    }
                }
                for kind in signature.prediction_resources() {
                    if !reads.resources.contains(&kind) {
                        reads.resources.push(kind);
                    }
                }
            }
        }
        ControllerRules {
            scenes,
            reads,
            waits,
            names: Arc::clone(self.shared_names()),
            content: Arc::clone(&self.content),
            rate: self.rate(),
        }
    }
}

impl ControllerRules {
    pub(crate) fn reads(&self, scene: usize) -> &Reads {
        &self.reads[scene]
    }

    pub(crate) fn waits(&self) -> Option<&(&'static str, String)> {
        self.waits.as_ref()
    }

    pub(crate) fn enabled(&self) -> bool {
        self.scenes.iter().any(|scene| !scene.is_empty())
    }

    pub(crate) fn step(&self, snapshot: &mut Snapshot) -> Result {
        let state = std::mem::take(&mut snapshot.state);
        let mut candidate = Candidate {
            notes: thrum_core::noted::Notes::default(),
            state,
            content: Arc::clone(&self.content),
            control_emissions: Some(Vec::new()),
            ..Candidate::default()
        };
        let result = if candidate.state.rules_wait() {
            Ok(())
        } else {
            self.run(snapshot, &mut candidate)
        };
        candidate
            .state
            .hierarchy
            .cuts
            .gather(&candidate.state.hierarchy.tree, None, |cuts| {
                candidate
                    .derived
                    .space
                    .get_mut()
                    .expect("prediction paths")
                    .cuts(cuts);
                #[cfg(not(thrum_flat))]
                candidate
                    .derived
                    .space3d
                    .get_mut()
                    .expect("prediction paths")
                    .cuts(cuts);
            });
        let still = candidate
            .requests
            .lock()
            .expect("prediction requests")
            .still;
        candidate.state.stand_still(still, snapshot.tick);
        snapshot.state = candidate.state;
        if result.is_ok() {
            snapshot.emissions.record(
                snapshot.tick,
                crate::game::multiplayer::prediction_ticks(self.rate),
                candidate.events,
                candidate.control_emissions.expect("predicted emissions"),
                candidate.answered,
            );
        }
        result
    }

    fn run(&self, snapshot: &mut Snapshot, candidate: &mut Candidate) -> Result {
        let scene = candidate.state.stage.scene;
        let phase = candidate.state.stage.phase;
        let mut changes = Changes::default();
        for (id, slot) in &self.scenes[scene] {
            let Step::Main(_, when_phase, rule) = slot.as_ref() else {
                unreachable!("controller schedule holds only control steps");
            };
            if when_phase.is_some() && *when_phase != phase {
                continue;
            }
            let state = &candidate.state;
            let elapsed = if when_phase.is_some() {
                state.stage.phase_clock.elapsed
            } else {
                state
                    .tick_number(snapshot.tick)
                    .saturating_sub(state.stage.scene_entered)
            };
            if rule
                .skipped_for(
                    self.names.phase_at(state.stage.scene, state.stage.phase),
                    elapsed,
                    self.rate,
                )
                .is_some()
            {
                continue;
            }

            candidate.heard_a_hand();
            let before = candidate.events.lengths().collect::<Vec<_>>();
            let result = (|| {
                for condition in &rule.conditions {
                    if !self.invoke(&condition.invocation, snapshot, candidate, &mut changes)? {
                        return Ok(());
                    }
                }
                self.invoke(&rule.invoke, snapshot, candidate, &mut changes)
            })();
            result?;
            crate::runtime::EmissionRange::record(
                candidate
                    .control_emissions
                    .as_mut()
                    .expect("predicted emissions"),
                snapshot.player,
                *id,
                &before,
                &candidate.events,
            );
        }
        if candidate.state.stage.phase_clock.remaining == Some(0) {
            candidate.state.stage.phase_clock.remaining = None;
        }
        Ok(())
    }

    fn invoke<O>(
        &self,
        invocation: &Invocation<O>,
        snapshot: &mut Snapshot,
        candidate: &mut Candidate,
        changes: &mut Changes,
    ) -> Result<O> {
        let state = &candidate.state;
        let parts = ReadContextParts {
            entities: &Arc::default(),
            executor: Executor::serial(),
            tick: Tick {
                number: TickNumber(state.tick_number(snapshot.tick)),
                rate: self.rate,
                scene_entered: TickNumber(state.stage.scene_entered),
                phase_time: state.stage.phase_clock.time(self.rate),
            },
            seed: state.random.seed,
            stage: Landing::Rules,
            stream: invocation.stream,
            run: snapshot.player.control_stream(),
            names: &self.names,
            read_answers: crate::input::offer::ReadAnswers::None,
            player: Some((snapshot.player, Some(snapshot.entity))),
        };
        let mut context = Context {
            world: None,
            controller: Some(&mut snapshot.columns),
            controller_resources: Some(&snapshot.resources),
            bindings: &Bindings::default(),
            candidate,
            columns: &[],
            changes,
            name: invocation.name,
        };
        let at = At::rule(invocation.name, snapshot.tick);
        // The tick that the host makes says it too.
        let output = fault::invoke(
            #[cfg(feature = "dev")]
            &fault::Diagnostics::here(),
            at,
            || invocation.call(&mut context, &parts),
        )
        .map_err(|error| error.failed(at))?;
        if let Some(error) = candidate
            .requests
            .lock()
            .expect("prediction requests")
            .error
            .take()
        {
            return Err(error.failed(at));
        }
        Ok(output)
    }
}
