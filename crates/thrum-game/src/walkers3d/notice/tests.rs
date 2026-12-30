use super::*;
use crate::Noises3d;

fn watcher(who: Entity) -> Watcher {
    Watcher {
        who,
        whole: who,
        eyes: Vec3::ZERO,
        facing: Vec3::X,
    }
}

#[test]
fn the_first_of_equal_noises_wins_in_the_absence_of_ground() {
    let who = Entity(10);
    for first in [Vec3::X, Vec3::Z] {
        let mut mind = Mind {
            watcher: watcher(who),
            senses: Senses3d::of(Layer::new("people")),
            keeps: None,
            down: false,
        };
        let mut sounds = Noises3d::default();
        sounds.make_by(who, Vec3::ZERO, 10);
        sounds.make(Vec3::Y * 4, 1);
        sounds.make(first, 3);
        sounds.make(-first, 3);
        mind.listen(&sounds.0, None, Tick::test(3), &|_| None);
        let heard = mind.senses.heard().unwrap();
        assert_eq!(heard.place, first);
        assert_eq!(heard.since, Seconds::ZERO);
    }
}

fn visible(id: u16, layer: Layer, place: Vec3) -> Body {
    let who = Entity(u128::from(id));
    Body {
        who,
        whole: who,
        layer,
        feet: place,
        eyes: place + Vec3::Y,
        middle: place + Vec3::Y / 2,
    }
}

#[test]
fn the_oldest_looks_win_ties_in_input_order_and_only_their_layers_are_needed() {
    let a = Layer::new("first");
    let b = Layer::new("second");
    let c = Layer::new("third");
    let d = Layer::new("fourth");
    let ignored = Layer::new("asleep");
    let tick = Tick::test(120);
    for count in [0_u16, 1, 63, 64, 65, 512, 4096] {
        let mut minds: Vec<_> = (0..count)
            .map(|index| {
                let mut senses = if index % 17 == 0 {
                    Senses3d::of(ignored)
                } else if index % 2 == 0 {
                    Senses3d::of((a, b, c, d))
                } else {
                    Senses3d::of((a, c))
                };
                senses.looked = match index % 9 {
                    0 => None,
                    1 => Some(121),
                    2 => Some(119),
                    _ => Some(u64::from(index % 117)),
                };
                if index % 13 == 0 {
                    senses.reach = Num::ZERO;
                }
                Mind {
                    watcher: watcher(Entity(u128::from(index) + 1)),
                    senses,
                    down: index % 17 == 0,
                    keeps: None,
                }
            })
            .collect();
        let mut expected = Vec::new();
        for (index, mind) in minds.iter().enumerate() {
            if mind.down || mind.senses.reach <= 0 {
                continue;
            }
            if mind
                .senses
                .looked
                .is_none_or(|last| last > 120 || 120 - last >= 6)
            {
                expected.push((mind.senses.looked.filter(|&when| when <= 120), index));
            }
        }
        expected.sort_unstable();
        expected.truncate(LOOKS);
        let due = waiting(&mut minds, tick, 6);
        assert_eq!(due, expected);
        let layers = watched_layers(&minds, &due);
        for layer in [a, b, c, d, ignored] {
            let needed = due
                .iter()
                .any(|&(_, i)| minds[i].senses.of.contains(&Some(layer)));
            assert_eq!(layers.binary_search(&layer).is_ok(), needed);
        }
    }
}

#[test]
fn candidates_match_a_full_stable_sort_with_known_people_first() {
    let people = Layer::new("people");
    let other = Layer::new("other");
    let watcher = watcher(Entity(1));
    let mut senses = Senses3d::of(people);
    let known = visible(5000, people, vec3(23, 0, 0));
    senses.see(&[known], Tick::test(0));
    let mut near = Vec::new();
    for count in [512_u16, 8, 0, 7, 9, 4096] {
        let mut bodies: Vec<_> = (0..count)
            .map(|id| {
                let x = i32::from(id % 31) - 12;
                let layer = if id % 9 == 0 { other } else { people };
                visible(1 + id % 97, layer, vec3(x, 0, x))
            })
            .collect();
        bodies.push(visible(1, people, Vec3::ZERO));
        bodies.push(known);
        let mut expected = Vec::new();
        for (index, body) in bodies.iter().enumerate() {
            let distance = body.feet.distance(senses.at);
            if body.who != watcher.who && body.layer == people && distance <= senses.reach + 3 {
                expected.push((body.who != known.who, distance.0.to_bits(), body.who, index));
            }
        }
        expected.sort_by_key(|&(new, distance, who, _)| (new, distance, who));
        expected.truncate(LOOKS_AT);
        candidates(&watcher, &senses, &bodies, &mut near);
        assert_eq!(near, expected);
        assert_eq!(near[0].2, known.who);
    }
}

#[test]
fn many_people_share_the_look_budget_and_take_turns_after_a_rewind() {
    use crate::{Entities, Game, Scene, With, walkers3d};
    fn spawn(mut entities: Entities<'_>) {
        let people = Layer::new("people");
        for _ in 0..96 {
            entities.spawn((Transform3d::ORIGIN, Senses3d::of(people)));
        }
        for step in 1..=12 {
            entities.spawn((
                Transform3d::at(0, 0, -step),
                Collider3d::sphere(0.35).on(people),
            ));
        }
    }
    let mut game = Game::new("Turns")
        .scene(|s: &mut Scene| {
            s.on_enter(spawn);
            s.rules(walkers3d::step);
        })
        .test()
        .unwrap();
    let mut digests = Vec::new();
    for tick in 1..=2 {
        game.step().unwrap();
        let watchers = game.find::<With<Senses3d>>();
        assert_eq!(watchers.len(), 96);
        for (index, who) in watchers.into_iter().enumerate() {
            let senses = game.get::<Senses3d>(who).unwrap();
            let looked = index < tick * LOOKS / LOOKS_AT;
            assert_eq!(senses.looked.is_some(), looked);
            assert_eq!(senses.sees().is_some(), looked);
        }
        digests.push(game.digest());
    }
    game.rewind(2).unwrap();
    for digest in digests {
        assert!(game.replay_next().unwrap());
        assert_eq!(game.digest(), digest);
    }
}

fn barrier(shape: Shape) -> Blocker {
    Blocker {
        whole: Entity(100),
        layer: Layer::new("wall"),
        shape,
    }
}

fn sphere(center: Vec3, radius: Num) -> Shape {
    Shape::Sphere {
        center: point(center),
        radius: radius.0,
    }
}

#[test]
fn the_index_is_paid_for_by_misses_and_never_by_the_first_crate() {
    let far = || (0..512).map(|i| barrier(sphere(vec3(i, 2, 7), Num::ONE)));
    for first in [false, true] {
        let front = first.then(|| barrier(sphere(Vec3::X * 5, Num::ONE)));
        let hides = Hides {
            parts: front.into_iter().chain(far()).collect(),
            ..Hides::default()
        };
        let mut tested = 0;
        for look in 0..64 {
            let from = Vec3::ZERO;
            let way = Vec3::X * 10;
            let hit = hides.any(
                from,
                way,
                |_| true,
                |shape| {
                    tested += 1;
                    stops(shape, from, way).is_some()
                },
            );
            assert_eq!(hit, first);
            if look == 0 {
                assert!(hides.index.get().is_none());
            }
        }
        assert_eq!(tested, if first { 64 } else { 0 });
        assert_eq!(hides.index.get().is_some(), !first);
    }
}

#[test]
fn bounded_looks_match_every_exact_hit_including_contact_beyond_the_end() {
    let beyond = sphere(vec3(num(10.25) + Num::ratio(1, 128), 0, 0), num(0.25));
    assert_eq!(stops(beyond, Vec3::ZERO, Vec3::X * 10), Some(Num::ONE));
    let mut parts = vec![barrier(beyond)];
    for n in 0..96 {
        let at = vec3((n * 17) % 31 - 15, (n * 13) % 11 - 5, (n * 23) % 37 - 18);
        let shape = match n % 3 {
            0 => sphere(at, num(0.375)),
            1 => Shape::Capsule {
                ends: [point(at), point(at + Vec3::Y * 2)],
                radius: num(0.25).0,
            },
            _ => Shape::Cuboid {
                center: point(at),
                half_edges: [vec3(3, 0, 4), Vec3::Y, vec3(-4, 0, 3)].map(point),
            },
        };
        parts.push(barrier(shape));
    }
    let hides = Hides {
        parts,
        ..Hides::default()
    };
    let check = |from: Vec3, way: Vec3| {
        let mut expected: Vec<_> = hides
            .parts
            .iter()
            .filter_map(|part| stops(part.shape, from, way))
            .map(|t| t.0.to_bits())
            .collect();
        let mut actual = Vec::new();
        hides.any(
            from,
            way,
            |_| true,
            |shape| {
                if let Some(t) = stops(shape, from, way) {
                    actual.push(t.0.to_bits());
                }
                false
            },
        );
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected, "from {from:?} along {way:?}");
    };
    check(Vec3::ZERO, Vec3::X * 10);
    for i in 0..128 {
        let from = vec3(i % 23 - 11, i % 7 - 3, 10 - (i * 3) % 21);
        let way = vec3(9 - i % 19, (i * 3) % 5 - 2, (i * 7) % 23 - 11);
        check(from, way);
    }
    assert!(hides.index.get().is_some());
    check(Vec3::ZERO, Vec3::X * 10);
    check(Vec3::ZERO, Vec3::ZERO);
}

#[test]
fn both_looks_respect_family_named_walls_sensors_and_initial_depth() {
    use crate::{Game, Scene};
    let game = Game::new("Hide").scene(|_: &mut Scene| {}).test().unwrap();
    let level = game.level3d();
    let people = Layer::new("people");
    let wall = Layer::new("wall");
    let fence = Layer::new("fence");
    let mut observer = watcher(Entity(1));
    observer.eyes = vec3(0, 2, 0);
    let mut person = visible(2, people, vec3(10, 0, 0));
    person.eyes = vec3(10, 2, 0);
    person.middle = vec3(10, 1, 0);
    let senses = Senses3d::of(people);
    let named = senses.walls(wall);
    let mut tree = Tree::default();
    tree.attach(Entity(3), observer.who, None).unwrap();
    tree.attach(Entity(4), person.who, None).unwrap();
    let solid = Collider3d::sphere(1).on(wall);
    let watched = Collider3d::sphere(1).on(people);
    let ignored = Collider3d::sphere(1).on(fence);
    let sensor = Collider3d::sphere(1).sensor().on(wall);
    let small = Collider3d::sphere(0.125).on(wall);
    let at = Transform3d::at(5, 2, 0);
    for both in [false, true] {
        let mut others: Vec<_> = (0_u16..48)
            .map(|id| {
                (
                    Entity(u128::from(id) + 100),
                    Transform3d::at(i32::from(id), 0, 8),
                    &solid,
                )
            })
            .collect();
        others.extend([
            (Entity(3), at, &solid),
            (Entity(4), at, &solid),
            (Entity(5), at, &watched),
            (Entity(6), at, &ignored),
            (Entity(7), at, &sensor),
            (Entity(8), Transform3d::at(0, 2, 0), &solid),
            (Entity(9), at, &small),
        ]);
        if both {
            others.push((Entity(10), Transform3d::at(5, 1.5, 0), &small));
        }
        let count = others.len();
        let hides = Hides::of(&tree, others.into_iter());
        assert_eq!(hides.parts.len(), count - 1);
        for _ in 0..20 {
            // The fence hides from the broad look. Naming only the wall
            // leaves the middle visible unless the second little solid is there.
            assert_eq!(
                observer.views(&senses, &person, &hides, &level),
                View::Hidden
            );
            let expected = if both { View::Hidden } else { View::Seen };
            assert_eq!(observer.views(&named, &person, &hides, &level), expected);
        }
        assert!(hides.index.get().is_some());
    }
}
