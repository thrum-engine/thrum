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

/// A single strip of joined tiles, with a different door across the whole width of each one.
fn passage(level: &Level3d<'_>, count: u16) -> GroundWork {
    let mut work = GroundWork::default();
    let sort = work.sort_of(num(0.5), num(1.8), &[None; 4]).unwrap();
    let doors: Vec<_> = (0..count)
        .map(|i| {
            let at = i32::from(i) * 8 + 4;
            (
                Entity(u128::from(i) + 1),
                [vec3(at - 1, -1, -1), vec3(at + 1, 3, 9)],
            )
        })
        .collect();
    work.settle_doors(level, &doors);
    work.ready(level, None);
    let stands = work.stands();
    let which = work.sort(sort);
    let land = Land::new(level, &which.on, &stands);
    let tiles: Vec<_> = (0..count)
        .map(|i| {
            let tile = [i32::from(i), 0];
            (tile, land.price(&which.agent, tile).1)
        })
        .collect();
    work.lay(level, &stands, sort, &tiles, None);
    work
}

fn through_passage(work: &mut GroundWork, count: u16) {
    let open = work.ground(0);
    let ends =
        [1, i32::from(count) * 8 - 1].map(|x| open.toward(point(vec3(x, 0, 4)), |_| true).unwrap());
    assert_eq!(open.island(ends[0].poly), open.island(ends[1].poly));
    let mut goals = Vec::new();
    let mut asks = Vec::new();
    let mut expected = Vec::new();
    for gate in 1..=count {
        let closed = open.walled(&[gate]).expect("the gate has its own polygons");
        assert_ne!(closed.island(ends[0].poly), closed.island(ends[1].poly));
        for (start, goal) in [(ends[0], ends[1]), (ends[1], ends[0])] {
            let mut reference = Tree::new(&closed, goal.poly);
            assert!(!reference.grow_to(&closed, start.poly, &mut u32::MAX.clone()));
            expected.push(reference.settled());
            asks.push(Ask {
                from: start.poly,
                goal: goals.len(),
            });
            goals.push(Leads {
                sort: 0,
                barred: vec![gate],
                poly: goal.poly,
            });
        }
    }
    let (found, known) = work.find(&goals, &asks);
    let crossed = known.iter().filter(|&&reached| reached).count();
    assert_eq!(crossed, 0, "walked through a shut door");
    for ((tree, goal), settled) in found.iter().zip(&goals).zip(expected) {
        let land = work.under(goal);
        assert_ne!(land.island(ends[0].poly), land.island(ends[1].poly));
        assert_eq!(tree.settled(), settled);
        let from = if goal.poly == ends[0].poly {
            ends[1]
        } else {
            ends[0]
        };
        let to = if goal.poly == ends[0].poly {
            ends[0]
        } else {
            ends[1]
        };
        assert!(tree.lead(land, from, to.at).is_none());
    }
}

#[test]
fn the_seventeenth_set_of_shut_doors_cannot_open_an_earlier_one() {
    let game = game();
    let level = game.level3d();
    let count = 18;
    let mut work = passage(&level, count);
    through_passage(&mut work, count);
    let distinct = usize::from(count);
    assert_eq!(work.derived(0).walled.len(), distinct);
    let held: Vec<_> = work
        .derived(0)
        .walled
        .values()
        .map(Arc::downgrade)
        .collect();
    let cache = NavCache::default();
    let saved = cache.finish(work);
    assert_eq!(
        held.iter().filter(|w| w.upgrade().is_some()).count(),
        WALLED
    );

    let mut warm = cache.take(&saved);
    assert_eq!(warm.derived(0).walled.len(), WALLED);
    through_passage(&mut warm, count);
    assert_eq!(warm.derived(0).walled.len(), distinct);
    assert_eq!(
        held.iter().filter(|w| w.upgrade().is_some()).count(),
        WALLED
    );
    assert!(Arc::ptr_eq(&warm.memory, &saved.memory));
    let same = cache.finish(warm);
    let seen = cache.snapshot(&same, &level);
    assert_eq!(seen.derived(0).walled.len(), distinct);
    drop(seen);
    let mut future = cache.take(&same);
    future.find(&[], &[]);
    let future = cache.finish(future);
    assert!(future.memory.sorts[0].ways.is_empty());

    // A replay of this tick must reconstruct the same tree progress, independent
    // of the old cache, the wire round trip or which worker regrows each tree.
    let mut state = thrum_core::profile::StateBytes::new(64 << 10);
    state.record(|digest| saved.write(&mut DataWriter::new(digest)));
    let bytes = state.into_bytes().unwrap();
    let mut input = thrum_core::profile::StateReader::new(&bytes, bytes.len()).unwrap();
    let decoded = WalkersGround3d::read(&mut DataReader::new(&mut input)).unwrap();
    assert!(input.is_finished());
    assert_eq!(decoded, saved);
    for (state, executor) in [
        (&saved, None),
        (&decoded, Some(Executor::serial())),
        (&decoded, Some(Executor::shuffled(7))),
        (&decoded, Some(Executor::of(2))),
    ] {
        let mut restored = cache.take(state);
        assert!(restored.derived.is_empty());
        restored.ready(&level, executor);
        assert_eq!(restored.derived(0).trees.len(), 2 * distinct);
        let partitions = restored.derived(0).walled.clone();
        assert_eq!(partitions.len(), distinct);
        through_passage(&mut restored, count);
        for (closed, before) in &partitions {
            assert!(Arc::ptr_eq(before, &restored.derived(0).walled[closed]));
        }
        assert_eq!(cache.finish(restored), saved);
    }
}

#[test]
fn hearing_uses_the_rooms_at_each_end_only_while_these_doors_are_shut() {
    let game = game();
    let level = game.level3d();
    let mut work = passage(&level, 2);
    // A disconnected island and a position off the ground.
    let stands = work.stands();
    let sort = work.sort(0);
    let far = [5, 0];
    let price = Land::new(&level, &sort.on, &stands)
        .price(&sort.agent, far)
        .1;
    work.lay(&level, &stands, 0, &[(far, price)], None);
    let sounds = [1, 4, 7, 41, 300].map(|x| vec3(x, 0, 4));
    let [left, door, right, island, absent] = sounds;
    assert!(GroundWork::default().rooms(vec![1], sounds.len()).is_none());
    assert!(work.rooms(Vec::new(), sounds.len()).is_none());
    let rooms = work.rooms(vec![1], sounds.len()).unwrap();
    // A listener off the ground needs no polygons for the noises.
    assert!(!rooms.listening(absent)(0, left));
    assert!(rooms.noises.iter().all(|cell| cell.get().is_none()));
    assert!(!rooms.listening(island)(0, left));
    let cached = rooms.noises[0].get().unwrap().as_ref().unwrap();
    assert!(cached.sides.get().is_none());
    assert!(rooms.listening(left)(2, right));
    assert!(rooms.listening(right)(0, left));
    assert!(!rooms.listening(left)(1, door));
    assert!(!rooms.listening(right)(1, door));
    assert!(!rooms.listening(door)(2, right));
    assert!(!rooms.listening(right)(4, absent));
    assert!(rooms.noises[4].get().unwrap().is_none());
    assert!(rooms.noises[3].get().is_none());
    // Compare every pair to an independent lookup, even with repeated listeners.
    for at in sounds.into_iter().cycle().take(100) {
        let listen = rooms.listening(at);
        for (index, there) in sounds.into_iter().enumerate() {
            let locate = |p| {
                rooms
                    .joined
                    .nearest(point(p), [num(1.0).0, num(2.5).0], |_| true)
            };
            let separated = locate(at).zip(locate(there)).is_some_and(|(one, other)| {
                let sides = |spot: Spot| rooms.parted.islands_at(rooms.joined, spot.poly, &[1]);
                let first = sides(one);
                rooms.joined.island(one.poly) == rooms.joined.island(other.poly)
                    && !sides(other).iter().any(|side| first.contains(side))
            });
            assert_eq!(listen(index, there), separated);
        }
    }
    let next = work.rooms(vec![2], sounds.len()).unwrap();
    assert!(next.noises.iter().all(|cell| cell.get().is_none()));
    assert!(!next.listening(left)(2, right));
}

#[test]
fn door_numbers_follow_entities_and_are_not_reused_in_the_same_transition() {
    let game = game();
    let level = game.level3d();
    let mut work = GroundWork::default();
    let boxes = |ids: &[u16], shift: i32| {
        ids.iter()
            .map(|&id| {
                let x = i32::from(id) + shift;
                (Entity(u128::from(id)), [vec3(x, 0, 0), vec3(x + 1, 2, 1)])
            })
            .collect::<Vec<_>>()
    };
    let numbers = |work: &GroundWork| work.door_numbers().collect::<Vec<_>>();
    work.settle_doors(&level, &boxes(&[10, 20, 30], 0));
    assert_eq!(numbers(&work), [1, 2, 3]);
    work.settle_doors(&level, &boxes(&[5, 20, 40], 1));
    assert_eq!(numbers(&work), [4, 2, 5]);
    let cache = NavCache::default();
    let saved = cache.finish(work);
    let mut work = cache.take(&saved);
    work.settle_doors(&level, &boxes(&[5, 20, 40], 1));
    assert!(Arc::ptr_eq(&work.memory, &saved.memory));
    // Numbers 1 and 3 first become available now. Moving doors keep theirs.
    let next = boxes(&[1, 5, 20, 40, 50], 2);
    work.settle_doors(&level, &next);
    assert_eq!(numbers(&work), [1, 4, 2, 5, 3]);
    let future = cache.finish(work);
    let mut rewind = cache.take(&saved);
    rewind.settle_doors(&level, &next);
    assert_eq!(cache.finish(rewind), future);
    let mut work = cache.take(&future);
    work.settle_doors(&level, &[]);
    assert_eq!(work.door_numbers().count(), 0);
    work.settle_doors(&level, &next);
    assert_eq!(numbers(&work), [1, 2, 3, 4, 5]);

    // Compare the ordered merge to an independent first-free search as
    // different doors arrive, move and disappear throughout a long row.
    for turn in 0..32 {
        let ids: Vec<_> = (1_u16..=128)
            .filter(|&id| (i32::from(id) * 67 + turn * 31) % 97 < 53)
            .collect();
        let now = boxes(&ids, turn);
        let old = &work.memory.doors;
        let mut expected = Vec::new();
        for &(entity, _) in &now {
            let was = old.iter().find(|it| it.entity == entity);
            let number = was.map_or_else(
                || {
                    (1..u16::MAX)
                        .find(|n| {
                            !expected.contains(n) && !old.iter().any(|door| door.number == *n)
                        })
                        .unwrap()
                },
                |door| door.number,
            );
            expected.push(number);
        }
        work.settle_doors(&level, &now);
        assert_eq!(numbers(&work), expected);
        assert!(
            work.memory
                .doors
                .iter()
                .map(|it| (it.entity, it.corners))
                .eq(now)
        );
    }
}
