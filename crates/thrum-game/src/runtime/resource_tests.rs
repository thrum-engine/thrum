//! Observe value traffic, including the candidate, history and the rule's own arguments.

use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

use thrum_core::profile::{StateBytes, StateEncode, StateReader};

use crate::{
    Data, Game, Res, ResMut, Resource, Result, Scene,
    data::{DataReader, DataWriter, InvalidData},
};

#[derive(Debug, Default, PartialEq)]
struct Counted(u64);

static ENCODED: AtomicUsize = AtomicUsize::new(0);
static COPIES: AtomicUsize = AtomicUsize::new(0);
static CREATED: AtomicUsize = AtomicUsize::new(0);

impl Clone for Counted {
    fn clone(&self) -> Self {
        CREATED.fetch_add(1, Relaxed);
        Self(self.0)
    }
    fn clone_from(&mut self, source: &Self) {
        COPIES.fetch_add(1, Relaxed);
        self.0 = source.0;
    }
}

impl Data for Counted {
    const SCHEMA: &'static str = "Counted(u64)";
    const MAX_ENCODED_BYTES: usize = 8;
    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }
    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        ENCODED.fetch_add(1, Relaxed);
        self.0.write(writer);
    }
    fn read(reader: &mut DataReader<'_, '_>) -> std::result::Result<Self, InvalidData> {
        u64::read(reader).map(Self)
    }
}
impl Resource for Counted {}

#[test]
fn shared_values_are_only_copied_for_writes_and_retired_slots_recycle() -> Result {
    fn read(score: Res<'_, Counted>, optional: Option<Res<'_, Counted>>) {
        let scores = [score, optional.unwrap()];
        let [one, two] = scores.map(|value| std::ptr::from_ref(&*value));
        assert_eq!(one, two);
    }
    fn write(mut score: ResMut<'_, Counted>) {
        score.0 += 1;
    }
    let mut game = Game::new("Kept")
        .resource(Counted(13))
        .scene(|scene: &mut Scene| scene.rules(read))
        .test()?;
    CREATED.store(0, Relaxed);
    COPIES.store(0, Relaxed);
    game.step_ticks(520)?;
    let reads = (CREATED.load(Relaxed), COPIES.load(Relaxed));
    let mut changed = Game::new("Changed")
        .resource(Counted(0))
        .scene(|scene: &mut Scene| scene.rules(write))
        .test_setup()
        .history_ticks(NonZeroUsize::new(512).unwrap())
        .start()?;
    changed.step_ticks(520)?;
    let held = changed.test_state().resources.clone();
    CREATED.store(0, Relaxed);
    COPIES.store(0, Relaxed);
    changed.step_ticks(512)?;
    let writes = (CREATED.load(Relaxed), COPIES.load(Relaxed));
    assert_eq!(held.get::<Counted>().unwrap().0, 520);
    let digest = changed.digest();
    let mut state = changed.test_state().clone();
    ENCODED.store(0, Relaxed);
    assert!(state.is_finite());
    let rechecked = ENCODED.load(Relaxed);
    let mut bytes = StateBytes::new(4096);
    bytes.record(|sink| state.resources.write_image(sink));
    assert_eq!(
        ENCODED.load(Relaxed),
        rechecked + 1,
        "image writes every field"
    );
    let bytes = bytes.into_bytes().expect("resource image fits");
    let mut reader = StateReader::new(&bytes, 4096).expect("reader");
    let restored = super::Resources::read_image(
        &state.resources,
        &mut reader,
        &crate::content::Catalog::default(),
    )
    .expect("restored resources");
    state.resources.get_mut::<Counted>().expect("active").0 += 1;
    ENCODED.store(0, Relaxed);
    assert!(state.is_finite());
    assert_eq!(ENCODED.load(Relaxed), 1, "arbitrary mutation rechecks");
    state.resources = restored;
    ENCODED.store(0, Relaxed);
    assert!(state.is_finite());
    assert_eq!(ENCODED.load(Relaxed), 1, "images must be checked");
    CREATED.store(0, Relaxed);
    COPIES.store(0, Relaxed);
    changed.rewind(512)?;
    assert_eq!(
        changed
            .test_state()
            .resources
            .get::<Counted>()
            .expect("active")
            .0,
        520
    );
    assert_eq!(CREATED.load(Relaxed) + COPIES.load(Relaxed), 0);
    for _ in 0..4 {
        assert!(changed.replay_next()?);
    }
    assert_eq!(CREATED.load(Relaxed) + COPIES.load(Relaxed), 4);
    changed.step_ticks(508)?;
    assert_eq!(changed.digest(), digest);
    assert_eq!(held.get::<Counted>().unwrap().0, 520);
    eprintln!("read-only clones/updates {reads:?}, warm writer clones/updates {writes:?}");
    assert_eq!(reads, (0, 0));
    assert_eq!(writes.0, 0, "retired history should supply every slot");
    eprintln!("already checked resource validations at commit {rechecked}");
    assert_eq!(writes.1, 512, "one scratch loan per write");
    assert_eq!(rechecked, 0, "a verified value needs no second scan");

    let mut seats = Game::new("Seats")
        .resource(crate::PerPlayer::<Counted>::default())
        .scene(|_: &mut Scene| {})
        .test()?;
    seats.step()?;
    CREATED.store(0, Relaxed);
    COPIES.store(0, Relaxed);
    seats.step_ticks(128)?;
    assert_eq!(CREATED.load(Relaxed) + COPIES.load(Relaxed), 0);

    Ok(())
}

#[test]
fn a_new_stay_resets_the_seat_and_keeps_departures_for_one_tick() {
    use crate::{PerPlayer, Player, player::Roster};
    type Scores = PerPlayer<u32>;
    let mut roster = Roster::default();
    let mut resources = super::Resources::default();
    resources.install(&Scores::default(), false);
    resources.update_players(&roster, true);
    resources.get_mut::<Scores>().unwrap()[Player::FIRST] = 17;

    roster.leave(Player::FIRST).unwrap();
    let next = roster.enter(0, false);
    resources.update_players(&roster, false);
    resources.update_players(&roster, false);
    let scores = resources.get::<Scores>().unwrap();
    assert_eq!(scores.get(next), Some(&0));
    assert_eq!(scores.departed(Player::FIRST), Some(&17));
    resources.update_players(&roster, true);
    assert_eq!(
        resources.get::<Scores>().unwrap().departed(Player::FIRST),
        None
    );
}

#[test]
fn tracked_callbacks_can_change_values_without_a_new_occupant() {
    #[derive(Debug, Clone, PartialEq)]
    struct Calls(u32);
    impl Data for Calls {
        const SCHEMA: &'static str = "Calls(u32)";
        const MAX_ENCODED_BYTES: usize = 4;
        const TRACKS_PLAYERS: bool = true;

        fn same_encoding(&self, other: &Self) -> bool {
            self == other
        }
        fn write(&self, writer: &mut DataWriter<'_, '_>) {
            self.0.write(writer);
        }
        fn read(reader: &mut DataReader<'_, '_>) -> std::result::Result<Self, InvalidData> {
            u32::read(reader).map(Self)
        }
        fn update_players(&mut self, _: impl crate::data::PlayerSeats, new_tick: bool) {
            self.0 = 10 * self.0 + if new_tick { 1 } else { 2 };
        }
    }

    let roster = crate::player::Roster::default();
    let mut resources = super::Resources::default();
    resources.install(&Calls(0), false);
    for new_tick in [true, false, false, true] {
        resources.update_players(&roster, new_tick);
    }
    assert_eq!(resources.get::<Calls>(), Some(&Calls(1221)));
}

#[test]
fn roster_tracking_reaches_through_nested_fields() {
    #[derive(crate::Resource)]
    struct Positions {
        seats: Option<[(u32, crate::List<crate::PerPlayer<u32>, 3>); 2]>,
    }
    const {
        assert!(Positions::TRACKS_PLAYERS);
    }
    const {
        assert!(!Option::<crate::List<(u32, u32), 16>>::TRACKS_PLAYERS);
    }
}

#[test]
fn one_slow_reader_does_not_pin_the_rest_of_a_writers_slots() {
    #[derive(crate::Resource)]
    struct Counter(u32);
    let mut current = super::Resources::default();
    current.install(&Counter(0), false);
    let mut writer = current.clone();
    let mut held = Vec::new();
    for i in 1..=80 {
        writer.clone_from(&current);
        writer.get_mut::<Counter>().unwrap().0 += 1;
        current.clone_from(&writer);
        if matches!(i, 1 | 3 | 5) {
            held.push(current.clone());
        }
        assert_eq!(current.get::<Counter>().unwrap().0, i);
    }
    assert!(writer.retired_count(0).unwrap() <= 4);
    for (state, i) in held.iter().zip([1, 3, 5]) {
        assert_eq!(state.get::<Counter>().unwrap().0, i);
        assert!(state.retired_count(0).is_none());
    }
}

#[test]
fn an_optional_edit_validates_before_replacement_and_mutation_revokes_it() -> Result {
    use crate::Num;

    #[derive(crate::Resource)]
    struct Speed(Num);
    #[derive(crate::Resource)]
    struct Absent;

    let mut game = Game::new("Validated edits")
        .resource(Speed(Num::ZERO))
        .scene(|_: &mut Scene| {})
        .test()?;
    game.run(|empty: Option<ResMut<'_, Absent>>| assert!(empty.is_none()))?;
    game.run(|speed: Option<ResMut<'_, Speed>>| speed.expect("speed").0 = Num::ONE)?;
    let held = game.test_state().resources.clone();
    let digest = game.digest();
    let refusal = game.run(|speed: Option<ResMut<'_, Speed>>| {
        speed.expect("speed").0 = Num::ONE / Num::ZERO;
    });
    assert!(
        refusal
            .expect_err("non-finite speed")
            .to_string()
            .contains("T0308")
    );
    assert_eq!(game.digest(), digest);
    assert_eq!(held.get::<Speed>().expect("held").0, Num::ONE);
    let mut edited = game.test_state().clone();
    edited.resources.get_mut::<Speed>().expect("speed").0 = Num::ONE / Num::ZERO;
    assert!(!edited.is_finite());
    edited.clone_from(game.test_state());
    edited.resources.replace(Speed(Num::ONE / Num::ZERO));
    assert!(!edited.is_finite());
    edited.clone_from(game.test_state());
    edited.resources.update(&Speed(Num::ONE / Num::ZERO))?;
    assert!(!edited.is_finite());
    assert!(game.test_state().is_finite());
    game.run(|mut speed: ResMut<'_, Speed>| speed.0 = Num::ZERO)?;
    assert_eq!(game.resource::<Speed>()?.0, Num::ZERO);
    assert_eq!(held.get::<Speed>().expect("held").0, Num::ONE);
    Ok(())
}

#[test]
fn weak_reader_cannot_turn_a_private_edit_into_a_panic() {
    use std::sync::Arc;
    #[derive(crate::Resource)]
    struct Counter(u32);
    let mut resources = super::Resources::default();
    resources.install(&Counter(1), false);
    let observer = Arc::downgrade(&resources.shared::<Counter>().unwrap());
    resources.get_mut::<Counter>().unwrap().0 = 2;
    assert_eq!(resources.get::<Counter>().unwrap().0, 2);
    assert!(observer.upgrade().is_none_or(|old| old.0 == 1));
}

#[test]
fn a_retired_resource_with_a_weak_observer_is_still_the_old_generation() -> Result {
    use std::sync::Arc;
    #[derive(crate::Resource)]
    struct Counter(u32);
    let mut seed = super::Resources::default();
    seed.install(&Counter(0), false);
    let mut resources = seed.clone();
    resources.commit_rule(Counter(1))?;
    let first = resources.shared::<Counter>().unwrap();
    let observer = Arc::downgrade(&first);
    resources.commit_rule(Counter(2))?;
    drop(first);
    let previous = resources.clone();
    resources.commit_rule(Counter(3))?;
    assert_eq!(previous.get::<Counter>().unwrap().0, 2);
    assert_eq!(resources.get::<Counter>().unwrap().0, 3);
    assert!(observer.upgrade().is_none_or(|old| old.0 == 1));
    Ok(())
}

#[test]
fn a_weak_observer_of_a_published_context_never_sees_the_next_one() {
    use std::sync::Arc;
    let mut pool = super::ContextPool::default();
    let state = super::AuthorityState::default();
    let first = pool.seal(&state, |_| {});
    let observer = Arc::downgrade(&first);
    drop(first);
    let next = pool.seal(&state, |_| {});
    assert!(!observer.ptr_eq(&Arc::downgrade(&next)));
}

#[test]
fn a_spatial_refusal_uses_the_candidates_existing_request_allocation() {
    use std::sync::Arc;
    let candidate = super::Candidate::default();
    let refusals = candidate.refusals();
    assert!(std::ptr::addr_eq(
        Arc::as_ptr(&candidate.requests),
        Arc::as_ptr(&refusals)
    ));
    assert_eq!(Arc::strong_count(&candidate.requests), 2);
    drop(refusals);
    assert_eq!(Arc::strong_count(&candidate.requests), 1);
}

#[test]
#[cfg(feature = "multiplayer")]
fn controller_reads_share_the_first_active_value_and_isolate_writes() {
    use std::any::TypeId;
    #[derive(crate::Resource)]
    struct Score(u32);
    #[derive(crate::Resource)]
    struct Round(u32);
    #[derive(crate::Resource)]
    struct Other;
    let mut confirmed = super::Resources::default();
    confirmed.install(&Score(8), false);
    confirmed.install(&Score(9), true);
    confirmed.install(&Round(3), false);
    let mut kinds = crate::definition::resources::Selection::default();
    kinds.include(TypeId::of::<Score>());
    kinds.include(TypeId::of::<Other>());
    kinds.include(TypeId::of::<Score>());
    let mut predicted = confirmed.project(&kinds);
    let known = confirmed.get::<Score>().unwrap();
    let carried = predicted.get::<Score>().unwrap();
    assert_eq!(carried.0, known.0);
    assert!(
        std::ptr::eq(carried, known),
        "projection copied a confirmed resource"
    );
    assert!(predicted.get::<Round>().is_none());
    assert!(predicted.get::<Other>().is_none());
    predicted.get_mut::<Score>().unwrap().0 = 27;
    assert_eq!(confirmed.get::<Score>().unwrap().0, known.0);
    predicted.remove_scene();
    assert_eq!(predicted.get::<Score>().unwrap().0, 27);
    confirmed.get_mut::<Score>().unwrap().0 = 42;
    assert_eq!(predicted.get::<Score>().unwrap().0, 27);
}
