use super::*;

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
