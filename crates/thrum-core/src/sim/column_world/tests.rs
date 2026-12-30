use crate::{StableId, WorldEpoch};

use super::{ColumnWorld, ComponentRegistry, IdIndex, RegisteredWorldError, TentativeDirty};
use crate::sim::ComponentSchemaId;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Height(f64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drift(f64);
struct Unregistered;

struct TestDirty([bool; 4]);

impl TentativeDirty for TestDirty {
    fn is_marked(&self, component: usize, slot: u32) -> bool {
        self.0[component * 2 + slot as usize]
    }

    fn mark_first(&mut self, component: usize, slot: u32) -> bool {
        let mark = &mut self.0[component * 2 + slot as usize];
        let first = !*mark;
        *mark = true;
        first
    }
}

fn world() -> ColumnWorld {
    let mut registry = ComponentRegistry::default();
    registry
        .register::<Height>(ComponentSchemaId(1))
        .expect("position registers");
    registry
        .register::<Drift>(ComponentSchemaId(2))
        .expect("velocity registers");
    ColumnWorld::new(WorldEpoch(7), 2, registry).expect("capacity fits")
}

#[test]
fn tentative_upsert_restores_absence_and_first_value_after_repeated_writes() {
    let mut world = world();
    let handle = world
        .spawn(StableId(1), |entity| {
            entity.add(Height(2.0))?;
            Ok(())
        })
        .expect("height-only entity");
    let drift = world
        .component_index(super::ComponentKey::of::<Drift>())
        .expect("registered drift");
    let mut undo = world.empty_undo();
    let mut marks = TestDirty([false; 4]);
    assert_eq!(
        world.put_tentative(drift, handle, Drift(3.0), &mut undo, &mut marks),
        Ok(true)
    );
    assert_eq!(
        world.put_tentative(drift, handle, Drift(4.0), &mut undo, &mut marks),
        Ok(true)
    );
    assert_eq!(
        world.with::<Drift, _>(handle, |value| *value),
        Ok(Drift(4.0))
    );
    undo.abort_tentative(&mut world);
    assert_eq!(
        world.with::<Drift, _>(handle, |value| *value),
        Err(RegisteredWorldError::MissingComponent)
    );
    marks.0.fill(false);
    assert_eq!(
        world.put_tentative(drift, handle, Drift(5.0), &mut undo, &mut marks),
        Ok(true)
    );
    undo.abort_tentative(&mut world);
    world.despawn(handle).expect("retire checked handle");
    assert_eq!(
        world.put_tentative(drift, handle, Drift(6.0), &mut undo, &mut marks),
        Err(RegisteredWorldError::InvalidHandle)
    );
}

#[test]
fn component_ticks_survive_tentative_abort_committed_undo_and_slot_reuse() {
    let mut world = world();
    let first = world
        .spawn(StableId(1), |entity| {
            entity.add(Height(1.0))?;
            entity.add(Drift(2.0))?;
            Ok(())
        })
        .expect("first entity");
    let second = world
        .spawn(StableId(2), |entity| {
            entity.add(Height(3.0))?;
            entity.add(Drift(4.0))?;
            Ok(())
        })
        .expect("second entity");
    let height = world
        .component_index(super::ComponentKey::of::<Height>())
        .expect("height component");
    let drift = world
        .component_index(super::ComponentKey::of::<Drift>())
        .expect("drift component");
    world.mark_changed(height, first, 3);
    world.mark_changed(drift, second, 5);
    let expected = [(3, 0), (0, 5)];
    let ticks = |world: &ColumnWorld| {
        [first, second].map(|handle| {
            (
                world.change_tick_at(height, handle.slot),
                world.change_tick_at(drift, handle.slot),
            )
        })
    };
    assert_eq!(ticks(&world), expected);

    let mut tentative = world.empty_undo();
    let mut marks = TestDirty([false; 4]);
    world
        .put_tentative(height, first, Height(9.0), &mut tentative, &mut marks)
        .expect("tentative write");
    tentative.abort_tentative(&mut world);
    assert_eq!(ticks(&world), expected);
    assert_eq!(world.with::<Height, _>(first, |value| value.0), Ok(1.0));

    let mut committed = world.empty_undo();
    world.begin_tick();
    let prior = world.replace_prevalidated(height, first.slot, Height(10.0));
    committed.record_component(height, first.slot, 3, Some(prior));
    world.mark_changed(height, first, 8);
    committed.restore(&mut world, &[]);
    assert_eq!(ticks(&world), expected);

    let mut structural = world.empty_undo();
    world.begin_tick();
    world
        .despawn_into_undo(second, &mut structural)
        .expect("retire second entity");
    structural.record_structural(&world, world.next_free_slot());
    let replacement = world
        .spawn(StableId(3), |entity| {
            entity.add(Height(5.0))?;
            entity.add(Drift(6.0))?;
            Ok(())
        })
        .expect("reuse second slot");
    assert_eq!(replacement.slot, second.slot);
    structural.restore(
        &mut world,
        &[
            crate::sim::StructuralChange::Despawn(second),
            crate::sim::StructuralChange::Spawn(replacement),
        ],
    );
    assert_eq!(world.handle(StableId(2)), Some(second));
    assert_eq!(ticks(&world), expected);
    assert_eq!(world.with::<Drift, _>(second, |value| value.0), Ok(4.0));
}

#[test]
fn checked_identity_and_registered_components_survive_churn() {
    let mut world = world();
    assert_eq!(
        world.spawn(StableId(1), |entity| {
            entity.add(Unregistered)?;
            Ok(())
        }),
        Err(RegisteredWorldError::UnregisteredComponent)
    );
    assert_eq!(world.len(), 0);
    let first = world
        .spawn(StableId(1), |entity| {
            entity.add(Height(2.0))?;
            entity.add(Drift(3.0))?;
            Ok(())
        })
        .expect("registered bundle spawns");
    assert_eq!(world.handle(StableId(1)), Some(first));
    assert_eq!(
        world.with::<Height, _>(first, |value| *value),
        Ok(Height(2.0))
    );
    assert_eq!(
        world.spawn(StableId(1), |_| Ok(())),
        Err(RegisteredWorldError::DuplicateId)
    );
    let mut query = world.read2::<Height, Drift>().expect("query registered");
    let mut visited = Vec::new();
    query.visit(&world, |handle, id, position, velocity| {
        visited.push((handle, id, position.0, velocity.0));
    });
    assert_eq!(visited, [(first, StableId(1), 2.0, 3.0)]);
    let height = world
        .component_index(super::ComponentKey::of::<Height>())
        .expect("registered height");
    world.replace_prevalidated(height, first.slot, Height(6.0));
    assert_eq!(world.with::<Height, _>(first, |value| value.0), Ok(6.0));
    world.despawn(first).expect("first entity live");
    assert_eq!(
        world.with::<Height, _>(first, |value| *value),
        Err(RegisteredWorldError::InvalidHandle)
    );
    let replacement = world
        .spawn(StableId(2), |entity| {
            entity.add(Height(5.0))?;
            entity.add(Drift(7.0))?;
            Ok(())
        })
        .expect("retired slot reused");
    assert_eq!(replacement.slot, first.slot);
    assert_ne!(replacement.generation, first.generation);
    visited.clear();
    query.visit(&world, |handle, id, position, velocity| {
        visited.push((handle, id, position.0, velocity.0));
    });
    assert_eq!(visited, [(replacement, StableId(2), 5.0, 7.0)]);
}

#[test]
fn duplicate_component_refuses_without_consume_or_partial_spawn() {
    let mut world = world();
    assert_eq!(
        world.spawn(StableId(1), |entity| {
            entity.add(Height(1.0))?;
            entity.add(Height(2.0))?;
            Ok(())
        }),
        Err(RegisteredWorldError::DuplicateComponent)
    );
    assert_eq!(world.len(), 0);
    let handle = world
        .spawn(StableId(1), |entity| {
            entity.add(Height(3.0))?;
            Ok(())
        })
        .expect("failed builder was cleared");
    assert_eq!(handle.slot, 0);
    assert_eq!(
        world.with::<Height, _>(handle, |value| *value),
        Ok(Height(3.0))
    );
}

#[test]
fn backward_shift_keeps_colliding_ids_reachable_after_removal() {
    let mut index = IdIndex::new(8);
    let bucket = index.mask;
    let ids: Vec<_> = (0..10_000u128)
        .map(StableId)
        .filter(|&id| index.home(id) == bucket)
        .take(5)
        .collect();
    assert_eq!(ids.len(), 5);
    for (slot, &id) in ids[..4].iter().enumerate() {
        index.insert(id, u32::try_from(slot).expect("small slot"));
    }
    index.remove(ids[0]);
    assert_eq!(index.get(ids[0]), None);
    for (slot, &id) in ids[1..4].iter().enumerate() {
        assert_eq!(
            index.get(id),
            Some(u32::try_from(slot + 1).expect("small slot"))
        );
    }
    index.insert(ids[4], 4);
    index.remove(ids[2]);
    assert_eq!(index.get(ids[2]), None);
    assert_eq!(index.get(ids[1]), Some(1));
    assert_eq!(index.get(ids[3]), Some(3));
    assert_eq!(index.get(ids[4]), Some(4));
}

#[test]
fn dense_activity_keeps_handles_and_replays_layout_through_capture_and_undo() {
    use std::{collections::hash_map::DefaultHasher, hash::Hasher};

    let mut registry = ComponentRegistry::default();
    registry
        .register::<Height>(ComponentSchemaId(1))
        .expect("height");
    registry
        .register_indexed::<Drift>(ComponentSchemaId(2), |value| value.0 != 0.0)
        .expect("indexed drift");
    registry
        .select_activity_partition::<Drift>()
        .expect("partition");
    let mut world = ColumnWorld::new(WorldEpoch(8), 6, registry).expect("world");
    let mut handles = Vec::new();
    for slot in 0..4_u128 {
        let speed = if slot % 2 == 0 { 0.0 } else { 1.0 };
        handles.push(
            world
                .spawn(StableId(slot), |entity| {
                    entity.add(Height(f64::from(u32::try_from(slot).expect("small slot"))))?;
                    entity.add(Drift(speed))?;
                    Ok(())
                })
                .expect("interleaved seed"),
        );
    }
    assert_eq!(world.directory().expect("dense").active_len(), 2);
    assert!(world.row_of_slot(handles[1].slot) < 2);
    assert!(world.row_of_slot(handles[3].slot) < 2);
    assert_eq!(
        world.with::<Height, _>(handles[2], |height| height.0),
        Ok(2.0)
    );
    let saved = world.capture();
    let mut undo = world.empty_undo();
    let drift = world
        .component_index(super::ComponentKey::of::<Drift>())
        .expect("registered drift");
    world.begin_tick();
    let prior = world.replace_prevalidated(drift, handles[0].slot, Drift(3.0));
    undo.record_component(drift, handles[0].slot, 0, Some(prior));
    world.mark_changed(drift, handles[0], 1);
    world.finalize_activity(&[], &mut undo);
    let future = world.capture();
    assert!(world.row_of_slot(handles[0].slot) < 3);
    world
        .restore(&saved)
        .expect("capture restores earlier layout");
    assert_eq!(world.directory().expect("dense").active_len(), 2);
    assert_eq!(world.with::<Drift, _>(handles[0], |value| value.0), Ok(0.0));
    world
        .restore(&future)
        .expect("capture restores active layout");
    let mut expected_hash = DefaultHasher::new();
    future.hash_metadata(&mut expected_hash);
    let mut actual_hash = DefaultHasher::new();
    world.capture().hash_metadata(&mut actual_hash);
    assert_eq!(actual_hash.finish(), expected_hash.finish());
    assert!(world.row_of_slot(handles[0].slot) < 3);
    assert_eq!(world.with::<Drift, _>(handles[0], |value| value.0), Ok(3.0));
    undo.restore(&mut world, &[]);
    assert_eq!(world.directory().expect("dense").active_len(), 2);
    assert_eq!(world.with::<Drift, _>(handles[0], |value| value.0), Ok(0.0));
    assert_eq!(
        world.with::<Height, _>(handles[2], |value| value.0),
        Ok(2.0)
    );

    let mut structural_undo = world.empty_undo();
    world.begin_tick();
    world
        .despawn_into_undo(handles[1], &mut structural_undo)
        .expect("active boundary deletion");
    world.mark_structural(handles[1].slot);
    let events = [crate::sim::StructuralChange::Despawn(handles[1])];
    world.finalize_activity(&events, &mut structural_undo);
    assert_eq!(world.directory().expect("dense").active_len(), 1);
    assert_eq!(world.handle(StableId(1)), None);
    assert_eq!(
        world.with::<Height, _>(handles[3], |value| value.0),
        Ok(3.0)
    );
    structural_undo.restore(&mut world, &events);
    assert_eq!(world.directory().expect("dense").active_len(), 2);
    assert_eq!(world.handle(StableId(1)), Some(handles[1]));
    assert_eq!(
        world.with::<Height, _>(handles[1], |value| value.0),
        Ok(1.0)
    );
}

#[test]
fn refusing_visit_refreshes_the_written_rows_active_bit() {
    // Ultra review #2: a refusing callback may already have changed its
    // row, so the written component's active index must still match it.
    // The chunked visit needs an indexed read column; the written column
    // is indexed too, so its active bit is what this test watches.
    let mut registry = ComponentRegistry::default();
    registry
        .register_indexed::<Height>(ComponentSchemaId(1), |height| height.0 != 0.0)
        .expect("indexed height registers");
    registry
        .register_indexed::<Drift>(ComponentSchemaId(2), |drift| drift.0 != 0.0)
        .expect("indexed drift registers");
    let mut world = ColumnWorld::new(WorldEpoch(8), 2, registry).expect("capacity fits");
    world
        .spawn(StableId(1), |entity| {
            entity.add(Height(1.0))?;
            entity.add(Drift(1.0))?;
            Ok(())
        })
        .expect("entity");
    let height = world
        .component_index(super::ComponentKey::of::<Height>())
        .expect("height");
    let drift = world
        .component_index(super::ComponentKey::of::<Drift>())
        .expect("drift");
    let mut undo = world.empty_undo();
    let mut marks = TestDirty([false; 4]);
    let refused = world.visit_mut2_chunked::<Height, Drift, (), ()>(
        height,
        drift,
        &[0],
        crate::sim::Executor::serial(),
        &mut undo,
        &mut marks,
        &(),
        |(), _, _, _, _| true,
        |(), _, _, value, _| {
            value.0 = 0.0;
            Err(())
        },
    );
    assert!(matches!(refused, Err(())));
    assert_eq!(
        world.column::<Height>().active_presence().expect("index")[0],
        0,
        "the refused row's zero height is inactive"
    );
    undo.abort_tentative(&mut world);
    assert_eq!(
        world.column::<Height>().active_presence().expect("index")[0],
        1,
        "abort restores the value and its active bit"
    );
}
