//! One attempt at the next state and the scratch reused between attempts.
//! The schedule supplies its inputs. This value never holds the schedule.
use super::state::AuthorityState;
#[cfg(not(thrum_flat))]
use crate::definition::resources::Resources;
use crate::{
    Entity, Event,
    definition::restore::SaveRequest,
    ids::LiveDirectory,
    player::SEAT_COUNT,
    run::{
        events::{Answer, EventBuffers},
        requests::{Requests, SceneValues, Transition},
    },
};
use std::{
    any::TypeId,
    sync::{Arc, Mutex},
};
use thrum_core::{Handle, sim::WorldRead};

/// Acceleration owned by a single world alongside its candidate. It
/// follows neither the authority into history nor a picture to a viewer.
#[derive(Default)]
pub(crate) struct DerivedCaches {
    pub(crate) space: Mutex<crate::space::SpaceRows>,
    #[cfg(not(thrum_flat))]
    pub(crate) space3d: Mutex<crate::space3d::SpaceRows>,
    pub(crate) level_cache: crate::level::Cache,
    #[cfg(not(thrum_flat))]
    pub(crate) level3d_cache: crate::level3d::Cache,
    pub(crate) hierarchy_rows: crate::entity::family::rows::HierarchyRows,
    #[cfg(not(thrum_flat))]
    pub(crate) navigation: crate::walkers3d::NavCache,
}

#[cfg(not(thrum_flat))]
impl DerivedCaches {
    pub(crate) fn level_changed(
        &self,
        resources: &mut Resources,
        before: &crate::Level3d<'_>,
        after: &crate::Level3d<'_>,
    ) {
        if let Some(source) = resources.get::<crate::walkers3d::WalkersGround3d>() {
            let mut work = self.navigation.take(source);
            work.level_changed(before, after);
            resources.replace(self.navigation.finish(work));
        }
    }

    pub(crate) fn ground(
        &self,
        resources: &Resources,
        level: &crate::Level3d<'_>,
    ) -> Option<crate::walkers3d::GroundWork> {
        let source = resources.get::<crate::walkers3d::WalkersGround3d>()?;
        Some(self.navigation.snapshot(source, level))
    }
}
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag records an independent fact about the tick being built"
)]
pub(crate) struct Candidate {
    pub(crate) shapes: crate::run::edits::ShapeEdits,
    pub(crate) notes: thrum_core::noted::Notes,
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(feature = "dev")]
    pub(crate) trace: Option<Box<crate::run::trace::RuleTrace>>,
    pub(crate) execution: crate::run::scratch::ExecutionScratch,
    pub(crate) state: AuthorityState,
    pub(crate) derived: DerivedCaches,
    pub(crate) content: Arc<crate::content::Catalog>,
    pub(crate) tiles: Arc<crate::level::layout::TileLayout>,
    pub(crate) level_limit: usize,
    pub(crate) level_order: crate::level::placement::PlacementOrder,
    pub(crate) glyphs: Vec<(crate::Placed, u64)>,
    pub(crate) replaced_glyphs: Vec<(u64, std::collections::BTreeSet<u128>)>,
    pub(crate) placed: Option<crate::Placed>,
    pub(crate) asked: Option<crate::Asked>,
    pub(crate) deal_names: Arc<[crate::input::offer::RegisteredDeal]>,
    pub(crate) events: EventBuffers,
    /// The rule that runs has read a press, or a command, that came in with this tick.
    pub(crate) answers: std::sync::atomic::AtomicBool,
    /// The events sent by rules that had, which the screen reads at once.
    pub(crate) answered: Vec<Answer>,
    #[cfg(feature = "multiplayer")]
    pub(crate) control_emissions: Option<Vec<EmissionRange>>,
    /// What this tick made, on a machine that may play it again.
    #[cfg(feature = "multiplayer")]
    pub(crate) newborns: Option<crate::run::births::Newborns>,
    pub(crate) carried_arrivals: usize,
    pub(crate) outgoing_events: Vec<(TypeId, usize)>,
    pub(crate) offer_notices: Vec<crate::input::offer::OfferNotice>,
    // The pause under which this tick admitted input, even if a scene
    // transition releases it before all the tick's rules have run.
    pub(crate) admission_paused: Option<bool>,
    // The switch and holds a dev step set aside to run its tick.
    #[cfg(feature = "dev")]
    pub(crate) stepped_pause: Option<(Option<crate::Player>, Vec<crate::Player>)>,
    pub(crate) requests: Arc<Mutex<Requests>>,
    pub(crate) transition: Option<Transition>,
    pub(crate) resumed: bool,
    pub(crate) restored: Option<crate::definition::restore::RestoredValue>,
    pub(crate) save_requests: Vec<SaveRequest>,
    pub(crate) entities: LiveDirectory,
    pub(crate) entities_valid: bool,
    /// The world and its count of lives that `entities` lists, if it lists a whole world.
    pub(crate) entities_at: Option<(u64, u64)>,
    pub(crate) changed_entities: Vec<Entity>,
    // Whether this rule boundary has a world edit staged, so the runtime's
    // barrier (`after_rule_edits`) will check `changed_entities`. A rule that
    // changes only the family tree stages none, and the SDK checks it itself.
    pub(crate) staged_world_edits: bool,
    pub(crate) spawned_entities: Vec<Entity>,
    pub(crate) retired_entities: Vec<Entity>,
    /// Where each entity that went in this tick last stood, for the game's own screen.
    pub(crate) departed: Vec<(Entity, crate::Transform3d)>,
    pub(crate) spawns: Vec<crate::run::edits::Birth>,
    pub(crate) prefabs: Arc<crate::prefab::Catalog>,
    pub(crate) staging: Arc<Mutex<crate::prefab::staging::Staging>>,
    pub(crate) staged_spawns: bool,
    pub(crate) changes: Vec<Box<dyn crate::definition::column::QueuedComponent>>,
    pub(crate) values: Arc<Mutex<SceneValues>>,
    pub(crate) edit_pool: Arc<Mutex<crate::run::edits::EditPool>>,
    pub(crate) player_edits: Vec<crate::player::PlayerEdit>,
    pub(crate) reserved_seats: [bool; SEAT_COUNT],
    pub(crate) seat_limit: Option<usize>,
}

impl Candidate {
    /// List the living entities, unless the list already is the world's.
    pub(crate) fn list_entities(&mut self, world: &WorldRead<'_>) {
        if std::mem::replace(&mut self.entities_valid, true) {
            return;
        }
        let now = Some((world.instance(), world.lives()));
        if self.entities_at != now {
            let entities = Arc::get_mut(&mut self.entities).expect("directory loans ended");
            collect_entities(world, entities);
            self.derived.hierarchy_rows.invalidate();
            self.entities_at = now;
        }
    }

    /// Whether the list of entities is all of the world's. It is not while the entities of the
    /// scene that ends are on their way out.
    pub(crate) fn lists_world(&self, world: &WorldRead<'_>) -> bool {
        self.entities_at == Some((world.instance(), world.lives()))
    }

    pub(crate) fn end_motion(&mut self) {
        self.derived
            .space
            .get_mut()
            .expect("motion scratch")
            .end_motion();
        #[cfg(not(thrum_flat))]
        self.derived
            .space3d
            .get_mut()
            .expect("motion scratch")
            .end_motion();
    }

    /// A read-only query can refuse a tick without borrowing other requests.
    /// The loan shares the candidate's existing allocation.
    pub(crate) fn refusals(&self) -> Arc<dyn crate::space::requests::Refuse> {
        Arc::<Mutex<Requests>>::clone(&self.requests)
    }

    /// Lend only the row stores that can record cuts and bends. A
    /// transform can also need a cut for a picture with no spatial rules.
    pub(crate) const fn path_writer(&self) -> crate::space::path::Writer<'_> {
        let tracking = self.state.environment.space_cell.is_some()
            || self.state.environment.space3d
            || self.state.presentation;
        crate::space::path::Writer::new(
            tracking,
            &self.derived.space,
            #[cfg(not(thrum_flat))]
            &self.derived.space3d,
        )
    }

    /// Forget the built levels of ticks the game can no longer go back to.
    pub(crate) fn discard_levels_before(&mut self, oldest: u64) {
        self.derived.level_cache.discard_before(oldest);
        #[cfg(not(thrum_flat))]
        self.derived.level3d_cache.discard_before(oldest);
    }

    /// What is made from here on is this rule's work, for one player if the rule runs once for each.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            unused_variables,
            clippy::unused_self,
            reason = "only a match plays a tick again"
        )
    )]
    pub(crate) const fn made_by(&mut self, rule: usize, player: Option<crate::Player>) {
        #[cfg(feature = "multiplayer")]
        if let Some(newborns) = &mut self.newborns {
            newborns.maker = crate::run::births::Maker { rule, player };
        }
    }

    /// A rule reads what a player did in this tick: what it sends is an answer that a hand waits for.
    pub(crate) fn hear_a_hand(&self) {
        self.answers
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the calls since the last question read what a player did.
    pub(crate) fn heard_a_hand(&mut self) -> bool {
        std::mem::take(self.answers.get_mut())
    }

    /// Keep what a rule sent, and that it answers a hand if it does.
    pub(crate) fn send_events<E: Event>(&mut self, events: &mut Vec<E>) {
        if *self.answers.get_mut() && !events.is_empty() {
            let from = self.events.read::<E>().len();
            let answer = (TypeId::of::<E>(), from..from + events.len());
            self.answered.push(answer);
        }
        self.events.extend(events.drain(..));
    }

    pub(super) fn recycle_edits(&mut self) {
        if !self.spawns.is_empty() || !self.changes.is_empty() {
            let mut pool = self.edit_pool.lock().expect("structural edit pool");
            for spawn in self.spawns.drain(..) {
                spawn.recycle(&mut pool);
            }
            pool.components.append(&mut self.changes);
        }
    }
}

pub(crate) fn collect_entities(world: &WorldRead<'_>, entities: &mut Vec<(Entity, Handle)>) {
    entities.clear();
    for slot in world.live_slots() {
        entities.push((Entity(slot.stable_id().0), slot.handle()));
    }
    world.look_at(entities.len());
    entities.sort_unstable_by_key(|&(entity, _)| entity);
}
/// One invocation's contributions to a control tick.
#[cfg(feature = "multiplayer")]
pub(crate) struct EmissionRange {
    pub(crate) player: crate::Player,
    pub(crate) invocation: usize,
    pub(crate) kind: TypeId,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

#[cfg(feature = "multiplayer")]
impl EmissionRange {
    pub(crate) fn record(
        ranges: &mut Vec<Self>,
        player: crate::Player,
        invocation: usize,
        before: &[(TypeId, usize)],
        events: &EventBuffers,
    ) {
        for (kind, end) in events.lengths() {
            let start = before
                .iter()
                .find(|(key, _)| *key == kind)
                .map_or(0, |(_, len)| *len);
            if start < end {
                ranges.push(Self {
                    player,
                    invocation,
                    kind,
                    start,
                    end,
                });
            }
        }
    }
}

#[cfg(feature = "dev")]
impl Candidate {
    /// Say what made the things of a world that was read from an image.
    pub(crate) fn give_makers(
        &self,
        state: &mut AuthorityState,
        made: &crate::run::makers::Carried,
    ) {
        let mut pool = self.edit_pool.lock().expect("structural edit pool");
        made.give(state, &mut pool.makers);
    }
}
