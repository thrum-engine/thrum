//! Read rule and phase names without holding an admitted world.
use crate::execution::Rule;
use crate::execution::program::Program;
impl Program {
    pub(crate) fn profile_rows(
        &self,
        scene: usize,
        profile: &crate::observation::profile::Profile,
    ) -> Vec<crate::observation::profile::RuleTime> {
        let starting_scene = profile.starting_scene();
        let mut rows: Vec<_> = self
            .slots()
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let step = slot.step.as_ref();
                let (at, phase, rule) = step.profile_rule()?;
                (starting_scene == at || scene == at).then(|| {
                    (
                        (at != starting_scene, rule.written_order),
                        crate::observation::profile::RuleTime {
                            scene: crate::names::presented(self.plans()[at].label),
                            phase: self.profile_phase(at, phase, rule),
                            rule: crate::names::presented(rule.invoke.name),
                            nanos: profile.nanos(index),
                        },
                    )
                })
            })
            .collect();
        rows.sort_unstable_by_key(|row| row.0);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// The rules timed since the host last took them, in the order the scenes write them.
    pub(crate) fn call_costs(
        &self,
        ticks: u32,
        timed: &[crate::observation::profile::Ran],
    ) -> thrum_link::costs::Call {
        let mut rows: Vec<_> = timed
            .iter()
            .filter_map(|ran| {
                let step = self.slots()[ran.index].step.as_ref();
                let (at, phase, rule) = step.profile_rule()?;
                Some((
                    (at, rule.written_order),
                    thrum_link::costs::RuleCost {
                        scene: crate::names::presented(self.plans()[at].label).into_owned(),
                        phase: self.profile_phase(at, phase, rule),
                        rule: crate::names::presented(rule.invoke.name).into_owned(),
                        nanos: ran.nanos,
                        runs: ran.runs,
                    },
                ))
            })
            .collect();
        rows.sort_unstable_by_key(|row| row.0);
        thrum_link::costs::Call {
            ticks,
            rules: rows.into_iter().map(|(_, row)| row).collect(),
        }
    }

    /// The name of the rule in a slot of the profile.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(crate) fn rule_name(&self, slot: usize) -> String {
        let step = self.slots()[slot].step.as_ref();
        let rule = step.profile_rule();
        rule.map_or_else(String::new, |(.., rule)| {
            crate::names::presented(rule.invoke.name).into_owned()
        })
    }

    fn profile_phase(
        &self,
        scene: usize,
        phase: Option<usize>,
        rule: &Rule,
    ) -> Option<crate::ids::FieldValue> {
        let phases = &self.names().ordered()[scene].phase_values;
        if let Some(index) = phase {
            return Some(phases[index].read_fields(&self.layers));
        }
        if rule.phases.is_empty() {
            return None;
        }
        let mut selected = phases
            .iter()
            .filter(|phase| {
                rule.phases
                    .iter()
                    .all(|selection| selection.has(phase.any()))
            })
            .map(|phase| phase.read_fields(&self.layers));
        let first = selected.next()?;
        if let Some(second) = selected.next() {
            Some(serde_json::Value::Array(
                [first, second].into_iter().chain(selected).collect(),
            ))
        } else {
            Some(first)
        }
    }

    pub(crate) fn profile_slots(&self) -> usize {
        self.slots().len()
    }

    /// Each scene's label, phases and entry fields, for the catalogue of a running game.
    pub(crate) fn dev_scenes(&self) -> serde_json::Value {
        self.plans()
            .iter()
            .zip(self.names().ordered())
            .map(|(scene, names)| {
                let phases: Vec<_> = names.phase_values.iter().map(|p| p.read_fields(&self.layers)).collect();
                serde_json::json!({"name": crate::names::presented(scene.label), "phases": phases, "fields": (names.shape)()})
            })
            .collect()
    }

    /// The running scene's label and phase.
    pub(crate) fn dev_place(&self, scene: usize, phase: Option<usize>) -> serde_json::Value {
        let phase = phase.map(|phase| {
            self.names().ordered()[scene].phase_values[phase].read_fields(&self.layers)
        });
        serde_json::json!({"name": crate::names::presented(self.plans()[scene].label), "phase": phase})
    }
}
