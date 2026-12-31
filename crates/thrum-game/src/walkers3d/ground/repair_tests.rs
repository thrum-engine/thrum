use super::*;
use crate::{Game, Ground as Floor, Scene, vec3};
fn made(level: &Level3d<'_>) -> GroundWork {
    let mut ground = GroundWork::default();
    let sort = ground.sort_of(num(0.3), num(1.8), &[None; 4]).unwrap();
    ground.settle_doors(level, &[(Entity(42), [vec3(2, -1, 2), vec3(4, 3, 4)])]);
    ground.ready(level, None);
    let stands = ground.stands();
    let tile = [0, 0];
    let which = &ground.memory.sorts[sort];
    let id = Land::new(level, &which.on, &stands)
        .price(&which.agent, tile)
        .1;
    ground.lay(level, &stands, sort, &[(tile, id)], None);
    assert!(!ground.memory.sorts[0].made.is_empty());
    ground
}
fn courier() -> crate::TestGame {
    Game::new("Courier")
        .scene(|s: &mut Scene| s.ground(Floor::flat().on(Layer::new("ground"))))
        .test()
        .unwrap()
}
#[test]
fn a_reloaded_gate_uses_its_last_tile_until_repairs_are_paid_for() {
    let game = courier();
    let level = game.level3d();
    let mut old = made(&level);
    let mut restored = GroundWork {
        memory: Arc::clone(&old.memory),
        ..GroundWork::default()
    };
    for ground in [&mut old, &mut restored] {
        ground.settle_doors(&level, &[]);
    }
    assert_eq!(old.memory.changed.len(), 1);
    assert_eq!(old.memory.changed.len(), restored.memory.changed.len());
    for (a, b) in old.memory.changed.iter().zip(&restored.memory.changed) {
        assert_eq!(a.tile, b.tile);
        assert!(
            a.id == b.id && a.was == b.was,
            "the old gate disappeared before the repair"
        );
    }
}
#[test]
fn ground_waiting_for_repairs_cannot_be_handed_over_as_mended() {
    let game = courier();
    let level = game.level3d();
    let mut ground = made(&level);
    ground.settle_doors(&level, &[]);
    let changed = &ground.memory.changed[0];
    let sort = &ground.memory.sorts[0];
    let agent = sort.agent;
    let tile = changed.tile;
    let stands = ground.stands();
    let land = Land::new(&level, &sort.on, &stands);
    let current = land.price(&agent, tile).1;
    let expected = TileBuilder::default().build(land.level, &agent, tile);
    assert_ne!(current, changed.id);
    assert!(expected.to_bytes().as_slice() != changed.was.as_ref());
    assert!(!ground.hand_over(&level).iter().any(|bytes| {
        NavTile::from_stored(&agent, tile, current, bytes)
            .is_ok_and(|tile| tile.to_bytes() != expected.to_bytes())
    }));
}

#[test]
fn history_retains_the_repair_inputs_but_never_the_ground_or_tree() {
    let game = courier();
    let level = game.level3d();
    let cache = NavCache::default();
    let work = made(&level);
    let mesh = Arc::downgrade(&work.derived(0).ground);
    let state = cache.finish(work);
    let saved = state.clone();
    let work = cache.take(&state);
    assert!(Arc::ptr_eq(
        &mesh.upgrade().unwrap(),
        &work.derived(0).ground
    ));
    let next = cache.finish(work);
    assert!(
        cache.take(&saved).derived.is_empty(),
        "rewind kept the future mesh"
    );
    assert!(
        mesh.upgrade().is_none(),
        "history retained the old acceleration structure"
    );
    let independent = NavCache::default();
    let mut work = independent.take(&next);
    assert!(work.derived.is_empty());
    work.ready(&level, None);
    assert_eq!(independent.finish(work), saved);
}

#[test]
fn taking_a_loan_and_using_the_same_goal_do_not_copy_its_progress_or_boxes() {
    let game = courier();
    let level = game.level3d();
    let cache = NavCache::default();
    let mut work = made(&level);
    let poly = work
        .ground(0)
        .toward(point(vec3(1, 0, 1)), |_| true)
        .unwrap()
        .poly;
    let goal = [Leads {
        sort: 0,
        poly,
        barred: Vec::new(),
    }];
    work.find(&goal, &[]);
    let boxes = [(
        Entity(7),
        smallvec::smallvec![NavSolid {
            center: point(vec3(50, 0, 50)),
            half_edges: Vector3::AXES,
        }],
    )];
    work.settle_boxes(&level, crate::Tick::test(0), &boxes);
    assert_eq!(work.sort(0).ways.len(), 1);
    let saved = cache.finish(work);
    let mut work = cache.take(&saved);
    assert!(Arc::ptr_eq(&work.memory, &saved.memory));
    work.find(&goal, &[]);
    assert!(Arc::ptr_eq(&work.memory, &saved.memory));
    work.edit().saved[0] += 1;
    assert!(!Arc::ptr_eq(&work.memory, &saved.memory));
    assert!(Arc::ptr_eq(&work.sort(0).ways, &saved.memory.sorts[0].ways));
    assert!(Arc::ptr_eq(&work.memory.boxes, &saved.memory.boxes));
    work.find(&[], &[]);
    assert!(work.sort(0).ways.is_empty());
    assert_eq!(saved.memory.sorts[0].ways.len(), 1);
}
