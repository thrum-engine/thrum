use super::*;
use crate::{Game, Ground as Floor, Scene, Tick, vec3};

fn game() -> crate::TestGame {
    Game::new("Crates")
        .scene(|s: &mut Scene| s.ground(Floor::flat().on(Layer::new("ground"))))
        .test()
        .unwrap()
}

fn solid(center: Vec3, half: Vec3) -> NavSolid {
    NavSolid {
        center: point(center),
        half_edges: [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z].map(point),
    }
}

fn one(center: Vec3) -> (Entity, BoxParts) {
    (Entity(1), smallvec::smallvec![solid(center, vec3(1, 1, 1))])
}

fn settled(level: &Level3d<'_>, boxes: &[(Entity, BoxParts)]) -> GroundWork {
    let mut ground = GroundWork::default();
    ground.settle_boxes(level, Tick::test(0), boxes);
    ground.settle_boxes(level, Tick::test(59), boxes);
    assert!(ground.resting.is_none());
    ground.settle_boxes(level, Tick::test(60), boxes);
    ground
}

#[test]
fn the_index_counts_faces_once_and_a_sparse_query_visits_only_the_local_branches() {
    let game = game();
    let level = game.level3d();
    for dense in [false, true] {
        let boxes: Vec<_> = (0_u16..1024)
            .map(|id| {
                let d = if dense { 0 } else { 4 };
                let x = i32::from(id % 32) * d;
                let z = i32::from(id / 32) * d;
                (Entity(u128::from(id) + 1), one(vec3(x, -1, z)).1)
            })
            .collect();
        let ground = settled(&level, &boxes);
        let faces = ground.resting.as_ref().unwrap();
        assert_eq!(faces.solids.len(), boxes.len());
        let positions = [0, 4, 56, 124];
        for x in positions {
            for z in positions {
                let (top, work) = ground.highest_top(vec3(x, 0, z), num(-0.3), num(0.3));
                if !dense || x == 0 && z == 0 {
                    assert_eq!(top, Some(Num::ZERO));
                    if dense || x == 124 && z == 124 {
                        assert_eq!(work.pair_tests, 1);
                        assert_eq!(work.boxes_examined, 0);
                    } else {
                        assert_eq!(work.pair_tests, 2);
                        assert!(work.boxes_examined <= 23, "{work:?}");
                    }
                } else {
                    assert_eq!(top, None);
                    assert_eq!(work.pair_tests, 1);
                    assert_eq!(work.boxes_examined, 1);
                }
            }
        }
    }
}

#[test]
fn box_faces_are_closed_and_clipped_to_the_step_including_large_and_rotated_solids() {
    let game = game();
    let level = game.level3d();
    let mut parts = BoxParts::new();
    parts.push(solid(vec3(0, -1, 0), vec3(30_000, 1, 12_000)));
    parts.push(solid(vec3(-2, -3, 3), vec3(2, 4, 4)));
    parts.push(solid(vec3(-2, 0, 3), vec3(2, 10_000, 4)));
    parts.push(NavSolid {
        center: point(vec3(10, -1, 2)),
        half_edges: [vec3(3, 0, 4), vec3(0, 3, 0), vec3(-4, 0, 3)].map(point),
    });
    let ground = settled(&level, &[(Entity(1), parts.clone())]);
    for x in [-30_001, -30_000, -4, 0, 3, 10, 17, 18, 30_000, 30_001] {
        for z in [-12_000, -5, -1, 0, 3, 7, 9, 12_000] {
            for (bottom, top) in [
                (-1, 0),
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 1),
                (2, 3),
                (3, 4),
                (0, 10_000),
            ] {
                let at = vec3(x, 0, z);
                let reference = parts
                    .iter()
                    .filter_map(|solid| {
                        let [low, high] = solid.bounds().map(from_point);
                        let over =
                            at.x >= low.x && at.x <= high.x && at.z >= low.z && at.z <= high.z;
                        (over && high.y >= bottom && high.y <= top).then_some(high.y)
                    })
                    .reduce(Num::max);
                let found = ground.highest_top(at, bottom.into(), top.into()).0;
                assert_eq!(found, reference, "at {at:?} within {bottom}..={top}");
            }
        }
    }
}

#[test]
fn a_matching_loan_shares_the_index_and_rewind_rebuilds_it_from_its_own_boxes() {
    let game = game();
    let level = game.level3d();
    let cache = NavCache::default();
    let here = [one(Vec3::ZERO)];
    let there = [one(Vec3::X * 5)];
    let top = |work: &GroundWork, at| work.highest_top(at, Num::ZERO, Num::ONE).0;
    let work = settled(&level, &here);
    let held = Arc::downgrade(work.resting.as_ref().unwrap());
    let saved = cache.finish(work);
    let mut work = cache.take(&saved);
    assert!(Arc::ptr_eq(&work.memory, &saved.memory));
    work.settle_boxes(&level, Tick::test(61), &[one(Vec3::X * num(0.005))]);
    assert!(Arc::ptr_eq(&work.memory, &saved.memory));
    assert!(Arc::ptr_eq(
        work.resting.as_ref().unwrap(),
        &held.upgrade().unwrap()
    ));
    assert_eq!(top(&work, Vec3::ZERO), Some(Num::ONE));
    let same = cache.finish(work);
    assert!(Arc::ptr_eq(&same.memory, &saved.memory));
    assert!(!Arc::ptr_eq(&same.lease, &saved.lease));

    let mut moved = cache.take(&same);
    moved.settle_boxes(&level, Tick::test(62), &there);
    assert!(held.upgrade().is_none(), "history kept an index");
    assert_eq!(top(&moved, Vec3::ZERO), None);
    assert_eq!(top(&moved, Vec3::X * 5), None);
    moved.settle_boxes(&level, Tick::test(122), &there);
    assert_eq!(top(&moved, Vec3::X * 5), Some(Num::ONE));
    let future = cache.finish(moved);

    let restored = cache.snapshot(&saved, &level);
    assert_eq!(top(&restored, Vec3::ZERO), Some(Num::ONE));
    assert_eq!(top(&restored, Vec3::X * 5), None);
    let mut removed = cache.take(&future);
    assert_eq!(top(&removed, Vec3::ZERO), None);
    removed.settle_boxes(&level, Tick::test(123), &[]);
    assert_eq!(top(&removed, Vec3::X * 5), None);
    let empty = cache.finish(removed);
    let rolled_back = cache.take(&saved);
    assert_eq!(top(&rolled_back, Vec3::ZERO), Some(Num::ONE));
    assert_eq!(top(&rolled_back, Vec3::X * 5), None);
    assert_eq!(cache.finish(rolled_back), saved);
    assert!(cache.take(&empty).resting.is_none());
}
