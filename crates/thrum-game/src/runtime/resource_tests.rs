//! Observe value traffic, including the candidate, history and the rule's own arguments.

use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

use crate::{
    Data, Game, Res, ResMut, Resource, Result, Scene,
    data::{DataReader, DataWriter, InvalidData},
};

#[derive(Debug, PartialEq)]
struct Counted(u64);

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
    let held = changed.authority.state.resources.clone();
    CREATED.store(0, Relaxed);
    COPIES.store(0, Relaxed);
    changed.step_ticks(512)?;
    let writes = (CREATED.load(Relaxed), COPIES.load(Relaxed));
    assert_eq!(held.get::<Counted>().unwrap().0, 520);
    let digest = changed.digest();
    changed.rewind(512)?;
    assert_eq!(changed.resource::<Counted>()?.0, 520);
    changed.step_ticks(512)?;
    assert_eq!(changed.digest(), digest);
    assert_eq!(held.get::<Counted>().unwrap().0, 520);
    eprintln!("read-only clones/updates {reads:?}, warm writer clones/updates {writes:?}");
    assert_eq!(reads, (0, 0));
    assert_eq!(writes.0, 0, "retired history should supply every slot");
    assert!(
        writes.1 <= 2 * 512,
        "one scratch loan and one committed value"
    );
    Ok(())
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
    assert!(writer.0[0].pool.as_ref().unwrap().values.len() <= 4);
    for (state, i) in held.iter().zip([1, 3, 5]) {
        assert_eq!(state.get::<Counter>().unwrap().0, i);
        assert!(state.0[0].pool.is_none());
    }
}
