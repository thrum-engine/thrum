//! A guest's world, played ahead of its match and taken back when a guess was wrong.
//!
//! The session says when to guess, how many guesses to take back and which to keep. This is what a guess is to a game:
//! an ordinary tick whose rules may ask nothing of the machine, and whose screen hears of each thing once.
use std::{any::TypeId, collections::VecDeque, time::Duration};

use thrum_core::sim::InputFrame;
use thrum_network::session::{PlayedAhead, SLOTS};

use super::{
    Result,
    prediction::{Happened, told, whole::Stood},
    world::MatchWorld,
};
use crate::{
    Component, Entity, Error, TestGame, Transform2d, Transform3d,
    frame::events::{moment_of, moments, reached},
    input::frame::session::{Sample, admitted},
    run::input::{AdmittedInput, TickInputs},
    runtime::{CommitPolicy, CommittedTickRecord, Transition},
    transform::Places,
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// The last ticks whose cost is kept. Their middle one speaks for all, so that a stall of the machine does not.
const COSTS: usize = 32;
/// What a tick in a row of ticks is taken to cost of one by itself, before any row has been stepped. It is hopeful: the
/// two cost about the same. A world that proves too dear is given up in half a second, and one that is never tried
/// is never found out.
const IN_A_ROW: f64 = 0.5;

/// What a tick of this world costs here, where it is one of the row of ticks that a wrong guess takes back.
pub(super) enum Cost {
    /// By the machine's clock.
    Measured {
        /// Of ticks stepped one at a time, each a sixtieth of a second after the last.
        alone: VecDeque<Duration>,
        /// Of the ticks of each row that was stepped again.
        again: VecDeque<Duration>,
        /// Such a row so far, with the time it took to go back.
        row: Option<(Duration, u32)>,
    },
    /// A test's own word, in microseconds.
    Said(f64),
}

impl Default for Cost {
    fn default() -> Self {
        Self::Measured {
            alone: VecDeque::new(),
            again: VecDeque::new(),
            row: None,
        }
    }
}

fn push(costs: &mut VecDeque<Duration>, cost: Duration) {
    if costs.len() == COSTS {
        costs.pop_front();
    }
    costs.push_back(cost);
}

/// The middle one of these, in microseconds.
fn middle(costs: &VecDeque<Duration>) -> f64 {
    let mut costs: Vec<_> = costs.iter().copied().collect();
    costs.sort_unstable();
    costs
        .get(costs.len() / 2)
        .map_or(0.0, |cost| cost.as_secs_f64() * 1e6)
}

impl Cost {
    #[expect(clippy::cast_precision_loss, reason = "a tick is not years long")]
    pub(super) fn said(cost: crate::Seconds) -> Self {
        Self::Said(cost.ticks(1_000_000) as f64)
    }

    pub(super) fn micros(&self) -> f64 {
        match self {
            Self::Said(micros) => *micros,
            Self::Measured { alone, again, .. } => {
                if again.is_empty() {
                    middle(alone) * IN_A_ROW
                } else {
                    middle(again)
                }
            }
        }
    }

    /// A tick was stepped, and it is one of a row that is stepped `again` or not.
    fn stepped(&mut self, took: Duration, now_there: bool) {
        let Self::Measured { alone, again, row } = self else {
            return;
        };
        let Some((time, ticks)) = row else {
            return push(alone, took);
        };
        *time += took;
        *ticks += 1;
        if now_there {
            push(again, *time / *ticks);
            *row = None;
        }
    }

    fn went_back(&mut self, took: Duration) {
        if let Self::Measured { row, .. } = self {
            row.get_or_insert((Duration::ZERO, 0)).0 += took;
        }
    }
}

/// What a guest needs to play ahead besides its world.
#[derive(Default)]
pub(super) struct Guesses {
    pub(super) cost: Cost,
    /// The first control line that only the whole world can answer, and what in it asks for that.
    pub(super) waits: Option<(&'static str, String)>,
    /// The choice that a maker was last told of.
    #[cfg(feature = "dev")]
    pub(super) told: Option<bool>,
    /// Each confirmed tick with its world's digest, for a test that compares machines.
    pub(super) endpoints: Option<VecDeque<(u64, u64)>>,
}

impl Guesses {
    /// What this guest plays ahead of its host, and why no more.
    #[cfg_attr(
        not(feature = "dev"),
        expect(dead_code, reason = "only a maker is told")
    )]
    pub(super) fn explain(&self, ahead: PlayedAhead, alone: bool) -> String {
        let ms = |micros: f64| format!("{:.2} ms", micros / 1e3);
        let ticks = ahead.ticks + 1;
        let Some(cost) = ahead.tick_cost else {
            return "Nothing is played ahead of the host: this game keeps too few ticks of history to go back over."
                .to_owned();
        };
        let (bill, allowed) = (ms(cost * ticks as f64), ms(ahead.allowance));
        let cost = ms(cost);
        if ahead.world {
            return format!(
                "The whole world is played ahead of the host: a tick costs {cost} here, so a wrong guess costs {bill} for its {ticks} ticks, and {allowed} are allowed."
            );
        }
        let dear = format!(
            "a tick of the whole world costs {cost} here, and a wrong guess would cost {bill} for its {ticks} ticks, where {allowed} are allowed"
        );
        match &self.waits {
            Some((rule, more)) if !alone => format!(
                "Nothing is played ahead of the host: {dear}, and {rule} takes {more}, so a character cannot be played ahead alone."
            ),
            _ if alone => {
                format!("Only this player's character is played ahead of the host: {dear}.")
            }
            _ => format!(
                "Nothing is played ahead of the host: {dear}, and no control line is to be run alone."
            ),
        }
    }

    pub(super) fn retain(&mut self, tick: u64, digest: u64) {
        let Some(endpoints) = &mut self.endpoints else {
            return;
        };
        if endpoints.len() >= 512 {
            endpoints.pop_front();
        }
        endpoints.push_back((tick, digest));
    }
}

impl MatchWorld {
    /// Step once, and learn what it cost.
    pub(super) fn timed(&mut self, step: impl FnOnce(&mut Self) -> Result) -> Result {
        let started = Instant::now();
        let stepped = step(self);
        let took = started.elapsed();
        let there = self
            .game
            .screens
            .active()
            .primary()
            .prediction
            .whole
            .waits_for()
            .is_none();
        self.guesses.cost.stepped(took, there);
        stepped
    }

    /// Whether this copy of the world can go back over as many ticks as a match lets it guess.
    pub(super) fn can_go_back(&self) -> bool {
        let rate = self.game.definition.program().rate();
        !self.is_authority()
            && self.game.session.world().history_ticks().get() as u64
                > super::prediction_ticks(rate) + 1
    }

    pub(super) fn guess_once(&mut self, frames: &[InputFrame<Sample>; SLOTS], due: bool) -> Result {
        if self.game.session.network().unconfirmed.full() {
            return Err(Error::invalid(
                "guess",
                "the next tick waits for a host confirmation",
            ));
        }
        if !self.game.screens.active().primary().prediction.whole.on() {
            let screen = self.game.screens.active_mut().primary_mut();
            let rate = self.game.definition.program().rate();
            let tick = self.game.session.world().tick();
            screen.prediction.play_whole(tick, rate);
            screen.predicted_events.play_ahead(tick);
        }
        let input = TickInputs {
            frames: Box::new(
                frames
                    .each_ref()
                    .map(|frame| admitted(frame.axes, &frame.actions)),
            ),
            ..TickInputs::default()
        };
        self.game
            .guess(&input, due || self.guesses.endpoints.is_some())
    }

    pub(super) fn go_back(&mut self, ticks: u64) -> Result {
        let started = Instant::now();
        let ticks = usize::try_from(ticks).expect("a bounded number of guesses");
        self.game.take_back(ticks)?;
        self.game.session.network_mut().unconfirmed.clear();
        self.guesses.cost.went_back(started.elapsed());
        Ok(())
    }

    /// Confirm only the oldest prediction. The save belongs to the retained
    /// endpoint, even if the screen and authority are several ticks ahead.
    pub(super) fn keep_guess(&mut self, tick: u64) -> bool {
        #[cfg(feature = "dev")]
        self.game.__dev_pump();
        #[cfg(feature = "dev")]
        if let Some(link) = &self.game.session.link()
            && !(link.watches.is_empty() && link.profiles.is_empty())
        {
            return false;
        }
        let game = &mut self.game;
        if game.session.record().recording.is_some() {
            return false;
        }
        let Some((mut events, digest)) = game.session.confirm_guess(tick, self.local_stay) else {
            return false;
        };
        game.report_notices();
        if let Some(digest) = digest {
            self.guesses.retain(tick, digest);
        }
        self.game.settle_told(tick);
        self.game
            .screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .certain(&events, |_| 0);
        if !self.game.session.services().hosted {
            self.game.session.inbox().collect(&mut events);
        }
        true
    }

    /// Take the picture's place between the last two ticks, and the page it is drawn from.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a fraction of a tick"
    )]
    pub(super) fn show_ahead(&mut self, position: Option<f64>) {
        let game = &mut self.game;
        game.tell_again();
        let whole = &mut game.screens.active_mut().primary_mut().prediction.whole;
        if whole.on() {
            let last = game.session.world().tick().saturating_sub(1) as f64;
            whole.sample(position.map_or(1.0, |at| (at - last).clamp(0.0, 1.0) as f32));
            let behind = 1.0 - f64::from(whole.alpha());
            let shown = reached(game.session.world().tick(), behind);
            game.screens
                .active_mut()
                .primary_mut()
                .predicted_events
                .reach(shown);
            game.publish_screen_page();
        }
    }

    /// Tell a maker what this guest plays ahead, for the tools at any time and in the terminal when it is less than
    /// everything.
    #[cfg(feature = "dev")]
    pub(super) fn tell_what_is_ahead(&mut self, ahead: Option<PlayedAhead>) {
        let Some(ahead) = ahead.filter(|_| self.game.my_player().is_ok()) else {
            return;
        };
        let why = self.guesses.explain(ahead, self.controller_rules.is_some());
        if self.guesses.told.replace(ahead.world) != Some(ahead.world)
            && !ahead.world
            && self.game.session.services().hosted
        {
            crate::notice::say(&why);
        }
        let net = &mut self.game.session.network_mut().match_network;
        net.taken_back = self
            .game
            .screens
            .active()
            .primary()
            .predicted_events
            .ledger
            .effects
            .taken_back();
        net.whole = ahead.world;
        net.why = why;
    }

    /// The world is the match's again and no more.
    pub(super) fn stop_playing_ahead(&mut self) {
        if self.game.screens.active().primary().prediction.whole.on() {
            self.game.tell_again();
            let screen = self.game.screens.active_mut().primary_mut();
            screen.prediction.whole.stop();
            screen.predicted_events.early = self.controller_rules.is_some();
            self.game.hear_from_here();
        }
    }
}

impl TestGame {
    /// Step a tick that may be taken back.
    fn guess(&mut self, input: &TickInputs, digest: bool) -> Result {
        self.session.advance(
            AdmittedInput::check(input)?,
            false,
            CommitPolicy {
                checkpoints: false,
                digest,
            },
        )?;
        let mut committed = self.session.outputs().take();
        // Nothing takes back a scene that has begun: its picture, its music, its menus. It waits for the match's word.
        if matches!(
            self.session.world().candidate().transition,
            Some(Transition::Scene(..))
        ) {
            self.session.outputs().recycle(committed);
            self.session.world_mut().rewind(1)?;
            self.screens
                .active_mut()
                .primary_mut()
                .prediction
                .whole
                .undid();
            return Err(Error::invalid("guess", "another scene waits for the host"));
        }
        drop(self.session.world_mut().drain_offer_notices());
        self.show_tick(false, &mut committed);
        self.session.network_mut().unconfirmed.remember(
            committed.endpoint,
            committed.digest,
            std::mem::take(&mut committed.fresh_emissions),
        );
        self.session.outputs().recycle(committed);
        self.sync_input_state();
        Ok(())
    }

    fn take_back(&mut self, ticks: usize) -> Result {
        let tick = self.session.world().tick();
        let scene_entry = self.session.world().state().stage.scene_entry;
        let now = self.places();
        // One tick first, for how fast everything went.
        self.rewind_guesses(1)?;
        let last = self.places();
        let mut steps = 1;
        if ticks > 1 {
            self.rewind_guesses(ticks - 1)?;
            steps = 2;
        }
        let stood = Stood {
            two: paired(&last.0, &now.0),
            three: paired(&last.1, &now.1),
        };
        let after = self.session.world().tick();
        let whole = &mut self.screens.active_mut().primary_mut().prediction.whole;
        whole.go_back([after, tick], scene_entry, stood, steps);
        self.screens
            .active_mut()
            .remember_places((ticks == 1).then_some(last));
        self.screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .play_again(after);
        Ok(())
    }

    fn rewind_guesses(&mut self, ticks: usize) -> Result {
        self.session.world_mut().rewind(ticks)
    }

    /// Where everything with a place of its own stands, in entity order.
    fn places(&mut self) -> Places {
        self.session.world_mut().refresh_entities();
        (
            self.standing_by::<Transform2d>(),
            self.standing_by::<Transform3d>(),
        )
    }

    fn standing_by<T: Component + Copy>(&self) -> Vec<(Entity, T)> {
        let world = self.session.world().read();
        let column = self.session.world().authority().bindings().try_read::<T>();
        let Some(Ok(column)) = column.map(|permit| world.column(permit)) else {
            return Vec::new();
        };
        let place = |&(entity, handle): &(Entity, thrum_core::Handle)| {
            Some((entity, column.at_slot(handle.slot)?.0))
        };
        self.session
            .world()
            .candidate()
            .entities
            .iter()
            .filter_map(place)
            .collect()
    }

    /// Give the screen what a tick of a world played ahead has for it, once.
    fn show_tick(&mut self, confirmed: bool, committed: &mut CommittedTickRecord) {
        let tick = committed.endpoint.tick();
        let entering = committed.entering;
        let born = self
            .session
            .world()
            .candidate()
            .newborns
            .as_ref()
            .map(|newborns| {
                let standing = self.committed();
                newborns.placed(|entity| {
                    let deep = standing
                        .stands::<Transform3d>(entity)
                        .map(|at| at.position.f32());
                    let flat = || {
                        let at = standing.stands::<Transform2d>(entity)?.position;
                        Some([at.x.float(), at.y.float(), 0.0])
                    };
                    deep.or_else(flat).map(glam::Vec3::from_array)
                })
            });
        let whole = &mut self.screens.active_mut().primary_mut().prediction.whole;
        whole.births.note(tick, born.unwrap_or_default());
        whole.jumps(committed.pose_cuts.iter().copied());
        // The world is on its way back to where the screen last had it.
        let there = whole.waits_for();
        if there.is_some_and(|there| tick + 1 == there) {
            let places = self.places();
            self.screens.active_mut().remember_places(Some(places));
        }
        if let Some(events) = self.screens.active_mut().events_mut() {
            events.note_departed(
                tick,
                self.definition.program().rate() as usize,
                &committed.departed,
            );
        }
        let mut happened = Self::happened(committed, confirmed);
        if entering {
            self.tell_again();
            self.enter_scene_ahead(tick);
        } else if there.is_some_and(|there| tick < there) {
            // Which of the things made by now are ones that the screen knows is seen once all of them are made.
            let events = happened.events.select(|_, _| true);
            committed.fresh_emissions = std::mem::replace(&mut happened.events, events);
            self.screens
                .active_mut()
                .primary_mut()
                .predicted_events
                .again
                .push(happened);
            return;
        }
        self.recognize(there.is_some());
        if there.is_some() {
            let now = self.places();
            let last = self.screens.active_mut().take_places().unwrap_or_default();
            let now = Stood {
                two: paired(&last.0, &now.0),
                three: paired(&last.1, &now.1),
            };
            let entry = self.session.world().state().stage.scene_entry;
            self.screens
                .active_mut()
                .primary_mut()
                .prediction
                .whole
                .arrive(entry, &now);
        }
        #[cfg(not(thrum_flat))]
        if self
            .screens
            .active_mut()
            .primary_mut()
            .prediction
            .whole
            .reaches(tick)
        {
            self.sample_figures();
        }
        for before in std::mem::take(
            &mut self
                .screens
                .active_mut()
                .primary_mut()
                .predicted_events
                .again,
        ) {
            self.tell(&before);
        }
        self.tell(&happened);
        committed.fresh_emissions = happened.events;
    }

    /// Take what the tick that was just stepped has to tell.
    fn happened(committed: &mut CommittedTickRecord, confirmed: bool) -> Happened {
        Happened {
            tick: committed.endpoint.tick(),
            confirmed,
            events: std::mem::take(&mut committed.fresh_emissions),
            ranges: committed
                .control_emissions
                .as_mut()
                .map_or_else(Vec::new, std::mem::take),
            answered: std::mem::take(&mut committed.answered),
            skip: committed.outgoing.clone(),
            cuts: std::mem::take(&mut committed.pose_cuts),
        }
    }

    /// Tell the ticks that were played again so far, though the world is not back where it was.
    fn tell_again(&mut self) {
        let again = std::mem::take(
            &mut self
                .screens
                .active_mut()
                .primary_mut()
                .predicted_events
                .again,
        );
        if !again.is_empty() {
            self.recognize(true);
        }
        for happened in &again {
            self.tell(happened);
        }
    }

    /// Give what the screen holds of a thing that a guess made to the number that the thing has now, and when ticks
    /// were played `again`, find where everybody's values are.
    fn recognize(&mut self, again: bool) {
        #[cfg(thrum_flat)]
        let _ = again;
        let near = told::near(self.definition.program().rate());
        let renumbered = self
            .screens
            .active_mut()
            .primary_mut()
            .prediction
            .whole
            .births
            .recognize(near);
        if !renumbered.is_empty() {
            self.screens
                .active_mut()
                .primary_mut()
                .renumber(&renumbered);
        }
        #[cfg(not(thrum_flat))]
        if again {
            let rows = |entity: Entity| self.session.world().runtime().handle(entity.stable());
            self.screens.active_mut().primary_mut().figures.find(&rows);
        }
    }

    fn enter_scene_ahead(&mut self, tick: u64) {
        self.screens
            .active_mut()
            .finish_scene(&self.definition, self.session.services().hosted);
        self.screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .reset();
        self.screens
            .active_mut()
            .primary_mut()
            .prediction
            .whole
            .births
            .forget();
        if let Some(events) = self.screens.active_mut().events_mut() {
            let before = events.counts_through(tick.checked_sub(1));
            for callback in &self.definition.frames()[self.session.world().state().stage.scene] {
                callback.enter_scene(self.screens.active_mut().primary_mut(), tick, &before);
            }
        }
    }

    /// Let the screen hear what happened in a tick, but for what it has heard of.
    fn tell(&mut self, happened: &Happened) {
        let tick = happened.tick;
        let near = told::near(self.definition.program().rate());
        let listens = self.screens.active().events().is_some();
        let screen = self.screens.active_mut().primary_mut();
        let names = &screen.prediction.whole.births.names;
        let heard = &mut screen.predicted_events;
        for &entity in &happened.cuts {
            // A picture shows a jump whenever it comes.
            let at = (tick, 0);
            if self
                .session
                .world()
                .runtime()
                .handle(entity.stable())
                .is_some()
                && heard
                    .ledger
                    .effects
                    .tell(at, TypeId::of::<Jump>(), low(names.of(entity)), near)
            {
                screen.pending_pose_cuts.insert(entity);
            }
        }
        if listens {
            let who = |entity| names.of(entity);
            for moment in moments(tick) {
                let news = happened.events.select(|kind, index| {
                    happened.is_for(kind, index)
                        && moment_of(tick, &happened.answered, kind, index) == moment
                        && heard
                            .ledger
                            .announce(happened, (kind, index), moment, near, &who)
                });
                heard.deliver(moment, news);
            }
        }
        if happened.confirmed {
            self.settle_told(tick);
        }
    }

    /// Show a tick of the match itself, and pass what it bears out to what waited for that.
    pub(in crate::game) fn show_confirmed_tick(&mut self, committed: &mut CommittedTickRecord) {
        self.show_tick(true, committed);
        self.screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .certain(&committed.fresh_emissions, committed.unseen_from());
    }

    fn settle_told(&mut self, tick: u64) {
        let near = told::near(self.definition.program().rate());
        self.screens
            .active_mut()
            .primary_mut()
            .predicted_events
            .ledger
            .settle(tick, near);
        let lives = |entity: Entity| {
            self.session
                .world()
                .runtime()
                .handle(entity.stable())
                .is_some()
        };
        let births = &mut self
            .screens
            .active_mut()
            .primary_mut()
            .prediction
            .whole
            .births;
        births.settle(tick, near, lives);
    }

    /// The screen's functions hear of ticks from the world's own again, after the ones they have.
    fn hear_from_here(&mut self) {
        let tick = self.session.world().tick();
        if let Some(events) = self.screens.active_mut().events_mut() {
            let lost = events.truncate(tick);
            let restored = events.counts_through(Some(tick));
            for callback in self.definition.frames().iter().flatten() {
                callback.rewind(
                    self.screens.active_mut().primary_mut(),
                    tick,
                    &restored,
                    lost,
                );
            }
        }
    }
}

/// Marks a jump among the things a screen is told.
struct Jump;

/// The low half of a number or a name, which tells it apart.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the low half is what counts"
)]
const fn low(name: u128) -> u64 {
    name as u64
}

/// Where each thing stood at the last tick and stands now. One that is new stood where it is.
fn paired<T: Copy>(last: &[(Entity, T)], now: &[(Entity, T)]) -> Vec<(Entity, [T; 2])> {
    now.iter()
        .map(|&(entity, now)| {
            let index = last.binary_search_by_key(&entity, |row| row.0);
            (entity, [index.map_or(now, |index| last[index].1), now])
        })
        .collect()
}
