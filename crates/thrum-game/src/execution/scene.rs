//! The rule and world declarations of one scene, in the order written.
//! No camera, frame callback or viewer state enters the execution plan.
pub(crate) mod check;
pub(crate) mod players;

use crate::{
    Error, PhaseType, Result,
    data::value::ValueRef,
    execution::{
        Rule, Rules,
        callbacks::{Duration, SpawnCallback},
    },
};
use std::{any::TypeId, sync::Arc};

#[derive(Default)]
pub(crate) struct Plan {
    #[cfg(feature = "dev")]
    written_rules: usize,
    pub(crate) label: &'static str,
    pub(crate) resources: Vec<ValueRef>,
    pub(crate) space_cell: Option<crate::CellSize>,
    pub(crate) tiles: Arc<crate::Tileset>,
    pub(crate) level_limit: Option<usize>,
    /// The level files it brings in.
    #[cfg(not(thrum_flat))]
    pub(crate) files: Vec<Arc<crate::level3d::file::Plan>>,
    pub(crate) phase_values: Vec<ValueRef>,
    pub(crate) first_phase: Option<usize>,
    pub(crate) known_phases: crate::definition::scene::Phases,
    pub(crate) phases: Vec<PhaseDefinition>,
    pub(crate) main: Vec<(Option<usize>, Rule)>,
    pub(crate) enter: Vec<Rule>,
    pub(crate) exit: Vec<Rule>,
    pub(crate) invalid: Option<Error>,
    pub(crate) player_spawn: Option<(usize, Arc<SpawnCallback>)>,
    pub(crate) away: crate::Away,
    /// The scene says what its players are, so it is no menu.
    pub(crate) players: bool,
    pub(crate) accepts: std::collections::BTreeMap<TypeId, &'static str>,
    pub(crate) deals: Vec<crate::execution::Deal>,
    pub(crate) ground: Option<crate::Ground>,
}

impl Plan {
    pub(crate) fn named(label: &'static str) -> Self {
        Self {
            label,
            ..Self::default()
        }
    }

    /// Whether the named callback runs in the main sequence.
    pub(crate) fn calls(&self, name: &str) -> bool {
        self.main.iter().any(|(_, rule)| rule.invoke.name == name)
    }

    /// Check the order once, before a game starts, and install what each step provides.
    pub(crate) fn complete_steps(&mut self) -> Result {
        for (name, settings, place) in crate::definition::steps::step_defaults() {
            let mut named = self
                .main
                .iter()
                .filter(|(_, rule)| rule.invoke.name == name);
            let Some((_, step)) = named.next() else {
                continue;
            };
            if named.next().is_some() {
                let short = name.trim_start_matches("thrum::");
                return Err(Error::refused(
                    "T0250",
                    self.label,
                    format!("{short} is named more than once in the scene's rules"),
                    place,
                ));
            }
            // Only the step's own signature leads to its contacts, so that a game without it does
            // not carry the solver that reads them.
            let provided = step
                .invoke
                .signature
                .provided()
                .chain(std::iter::once_with(settings));
            for value in provided {
                let id = value.any().type_id();
                let known = &mut self.resources;
                if !known.iter().any(|known| known.any().type_id() == id) {
                    known.push(value);
                }
            }
        }
        Ok(())
    }

    /// Bring in a level file before any rule of the scene, as it is entered and whenever the world
    /// holds something else than the file does.
    #[cfg(not(thrum_flat))]
    pub(crate) fn bring_in(
        &mut self,
        level: crate::LevelAsset,
        layer: crate::SolidLayer,
        made: crate::ids::location::Made,
    ) -> crate::LevelFile<'_> {
        let plan = crate::level3d::file::Plan::new(level, layer, made);
        self.files.push(Arc::new(plan));
        let plan = Arc::get_mut(self.files.last_mut().expect("just inserted"))
            .expect("file is still being described");
        crate::LevelFile { plan }
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn bind_files(
        &mut self,
        labels: &Arc<crate::ids::model::Names>,
        scenery: &Arc<crate::ids::scenery::SceneryCatalog>,
        models: &mut Vec<crate::ModelAsset>,
    ) {
        for at in 0..self.files.len() {
            let plan = &mut self.files[at];
            Arc::get_mut(plan)
                .expect("a scene is completed once")
                .bind(labels, scenery);
            models.extend(plan.models());
            let plan = Arc::clone(plan);
            self.install_file(at, plan);
        }
    }

    #[cfg(not(thrum_flat))]
    fn install_file(&mut self, at: usize, plan: Arc<crate::level3d::file::Plan>) {
        use crate::{
            Collider3d, Entities, Entity, Level3d, LevelMut3d, Light3d, Model, Query,
            execution::Scheduling,
            level3d::file::{
                Plan,
                bring::{Standing, bring_in, stands},
            },
        };
        let step = Arc::clone(&plan);
        let bring = move |mut level: LevelMut3d<'_>,
                          mut entities: Entities<'_>,
                          standing: Query<'_, (Entity, &Standing)>,
                          // What a file may give, for a game that names none of it.
                          _: Query<'_, (&Model, &Light3d, &Collider3d)>| {
            bring_in(&step, &mut level, &mut entities, &standing);
        };
        let changed = move |level: Level3d<'_>| !stands(&plan, &level);
        let mut entering = self.authored_rules(bring.clone());
        let mut keeping = self.authored_rules(bring.when(changed));
        for rule in entering.iter_mut().chain(&mut keeping) {
            rule.invoke
                .is_own::<Plan>(crate::definition::steps::BRING_NAME);
            for condition in &mut rule.conditions {
                if let Some(condition) = Arc::get_mut(condition) {
                    condition.is_own::<Plan>(crate::definition::steps::BRING_NAME);
                }
            }
        }
        self.enter.insert(at, entering.remove(0));
        if let Some((position, _)) = &mut self.player_spawn
            && *position >= at
        {
            *position += 1;
        }
        self.main.insert(at, (None, keeping.remove(0)));
    }

    /// Whether the scene says it has a level: tiles, or a count of level shapes.
    pub(crate) fn has_level(&self) -> bool {
        !self.tiles.is_empty() || self.level_limit.is_some()
    }

    pub(crate) fn level_limit(&self) -> usize {
        // A level file has places of its own, whatever a maker puts in it.
        let limit = self.level_limit.unwrap_or(256);
        #[cfg(not(thrum_flat))]
        let limit = limit + self.files.iter().map(|file| file.places()).sum::<usize>();
        limit
    }

    #[cfg(feature = "dev")]
    fn remember_rule_order(&mut self, rule: &mut Rule) {
        rule.written_order = self.written_rules;
        self.written_rules += 1;
    }

    #[cfg_attr(
        not(feature = "dev"),
        expect(
            clippy::unused_self,
            reason = "only dev builds retain authored rule order"
        )
    )]
    pub(crate) fn authored_rules<M>(&mut self, authored: impl Rules<M>) -> Vec<Rule> {
        let mut rules = Vec::new();
        authored.into_rules(&mut rules);
        #[cfg(feature = "dev")]
        for rule in &mut rules {
            self.remember_rule_order(rule);
        }
        rules
    }

    pub(crate) fn callback_names(&self, names: &mut Vec<&'static str>) {
        fn list_rules<'a>(
            rules: impl IntoIterator<Item = &'a Rule>,
            names: &mut Vec<&'static str>,
        ) {
            for rule in rules {
                names.push(rule.invoke.name);
                names.extend(rule.conditions.iter().map(|condition| condition.name));
            }
        }
        list_rules(
            self.main
                .iter()
                .map(|(_, rule)| rule)
                .chain(&self.enter)
                .chain(&self.exit),
            names,
        );
        for phase in &self.phases {
            list_rules(phase.enter.iter().chain(&phase.exit), names);
            if let Some(Duration::Read(read)) = &phase.duration {
                names.push(read.name);
            }
            if let Some(Expiry::Run(rules)) = &phase.expiry {
                list_rules(rules, names);
            }
        }
        self.auxiliary_callback_names(names);
    }

    pub(crate) fn auxiliary_callback_names(&self, names: &mut Vec<&'static str>) {
        if let Some((_, spawn)) = &self.player_spawn {
            names.push(spawn.name);
        }
        names.extend(self.deals.iter().map(|deal| deal.callback().name));
        names.extend(self.tiles.callbacks().map(|callback| callback.invoke.name));
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_player_spawn(&self) -> Option<(usize, &'static str, Option<u128>)> {
        self.player_spawn
            .as_ref()
            .map(|(position, spawn)| (*position, spawn.name, spawn.prefab))
    }
}

#[derive(Default)]
pub(crate) struct PhaseDefinition {
    pub(crate) enter: Vec<Rule>,
    pub(crate) exit: Vec<Rule>,
    pub(crate) duration: Option<Duration>,
    pub(crate) expiry: Option<Expiry>,
}

impl PhaseDefinition {
    /// Every rule the phase runs of its own: on entry, on exit and when its length is over.
    fn rules(&self) -> impl Iterator<Item = &Rule> {
        let expiry: &[Rule] = match &self.expiry {
            Some(Expiry::Run(rules)) => rules,
            _ => &[],
        };
        self.enter.iter().chain(&self.exit).chain(expiry)
    }
}

pub(crate) enum Expiry {
    Phase(usize),
    Run(Vec<Rule>),
}

pub(crate) fn phase_index<P: PhaseType>(definition: &mut Plan, phase: P) -> usize {
    if let Some(index) = definition
        .phase_values
        .iter()
        .position(|known| known.any().downcast_ref() == Some(&phase))
    {
        return index;
    }
    let index = definition.phase_values.len();
    definition.phase_values.push(Arc::new(phase));
    definition.phases.push(PhaseDefinition::default());
    index
}
