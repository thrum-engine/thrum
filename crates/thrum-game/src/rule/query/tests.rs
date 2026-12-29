use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use crate::prelude::*;

#[derive(Component)]
struct Health(u32);
#[derive(Component)]
struct Coins(u32);
#[derive(Component)]
struct Parent;

// Run the same row selection used to write the columns, over row
// numbers so the order and amount of work are observable.
fn journal(touched: &mut super::Touched, count: usize, calls: &Mutex<Vec<usize>>) {
    let mut rows: Vec<_> = (0..count).collect();
    calls
        .lock()
        .expect("visits")
        .extend(touched.journal(&mut rows).iter_mut().map(|row| *row));
}

fn family() -> Result<crate::TestGame> {
    Game::new("Sparse query")
        .max_entities(1025)
        .component::<Health>()
        .component::<Coins>()
        .component::<Parent>()
        .scene(|scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                entities.spawn((Parent,));
                for i in 0..1024 {
                    if i % 2 == 0 {
                        entities.spawn((Health(i), Coins(0)));
                    } else {
                        entities.spawn((Health(i),));
                    }
                }
            });
        })
        .test()
}

#[test]
fn point_pair_and_child_writes_visit_each_index_once_in_spawn_order() -> Result {
    let mut game = family()?;
    let parent = game.single::<With<Parent>>()?;
    let ids = game.find::<With<Health>>();
    let [first, earlier, later, middle, last] = [0, 63, 64, 511, 1023].map(|i| ids[i]);
    game.run(move |mut entities: Entities<'_>| {
        for child in [later, earlier] {
            entities
                .attach(child)
                .to(parent)
                .keep_local(Transform2d::ORIGIN);
        }
    })?;
    let visits = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&visits);
    game.run(
        move |mut rows: Query<'_, (Entity, &mut Health, Option<&mut Coins>)>| {
            assert!(rows.pair_mut(middle, middle).is_none());
            assert!(rows.pair_mut(first, parent).is_none());
            assert!(rows.get_mut(parent).is_none());
            assert_eq!(rows.count(), 1024);
            for _ in 0..1000 {
                rows.get_mut(last).expect("last").1.0 += 1;
            }
            let (right, left) = rows.pair_mut(last, first).expect("pair");
            right.1.0 += 1;
            left.1.0 += 1;
            left.2.expect("coins").0 += 1;
            {
                let mut children = rows.under(parent);
                let (a, first_child, coins) = children.next().expect("later child");
                let (b, second_child, _) = children.next().expect("earlier child");
                assert_eq!([a, b], [later, earlier]);
                first_child.0 += 1;
                second_child.0 += 1;
                coins.expect("coins").0 += 1;
            }
            rows.get_mut(earlier).expect("earlier child").1.0 += 1;
            journal(rows.touched, 1024, &recorded);
        },
    )?;
    let expected = [0, 63, 64, 1023];
    assert_eq!(*visits.lock().expect("visits"), expected);
    assert_eq!(game.get::<Health>(first)?.0, 1);
    assert_eq!(game.get::<Health>(earlier)?.0, 65);
    assert_eq!(game.get::<Health>(later)?.0, 65);
    assert_eq!(game.get::<Health>(middle)?.0, 511);
    assert_eq!(game.get::<Health>(last)?.0, 2024);
    assert_eq!(game.get::<Coins>(later)?.0, 1);
    Ok(())
}

#[test]
fn one_edit_visits_one_row_and_dense_passes_keep_the_first_preimage() -> Result {
    let mut game = family()?;
    let last = game.find::<With<Health>>()[1023];
    let visits = Arc::new(Mutex::new(Vec::new()));
    for work in 0..4 {
        let recorded = Arc::clone(&visits);
        game.run(move |mut rows: Query<'_, &mut Health>| {
            if work > 0 {
                rows.get_mut(last).expect("last").0 += 1;
            }
            match work {
                2 => {
                    for health in &mut rows {
                        health.0 += 1;
                    }
                }
                3 => rows.par_each(|health| health.0 += 1),
                _ => assert!(rows.get(last).is_some()),
            }
            journal(rows.touched, 1024, &recorded);
        })?;
        let mut actual = visits.lock().expect("visits");
        match work {
            0 => assert!(actual.is_empty()),
            1 => assert_eq!(*actual, [1023]),
            _ => assert!(actual.iter().copied().eq(0..1024)),
        }
        actual.clear();
    }
    assert_eq!(game.get::<Health>(last)?.0, 1028);
    Ok(())
}

#[derive(Component)]
struct Speed(Num);

#[test]
fn a_refused_sparse_rule_restores_every_row_and_discards_marks_on_retry() -> Result {
    let refuse = Arc::new(AtomicBool::new(true));
    let visits = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&visits);
    let mut game = Game::new("Refused sparse query")
        .scene(move |scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                for _ in 0..128 {
                    entities.spawn((Speed(Num::ZERO),));
                }
            });
            let refuse = Arc::clone(&refuse);
            let recorded = Arc::clone(&recorded);
            scene.rules(move |mut rows: Query<'_, (Entity, &mut Speed)>| {
                let first = rows.iter().next().expect("first").0;
                let last = rows.iter().last().expect("last").0;
                rows.get_mut(last).expect("last").1.0 += 1;
                if refuse.swap(false, Ordering::Relaxed) {
                    rows.get_mut(first).expect("first").1.0 = Num::ONE / Num::ZERO;
                }
                journal(rows.touched, 128, &recorded);
            });
        })
        .test()?;
    let before = game.digest();
    let refusal = game.step().expect_err("non-finite speed");
    assert!(refusal.to_string().contains("T0308"));
    assert_eq!(game.digest(), before);
    assert_eq!(*visits.lock().expect("visits"), [0, 127]);
    visits.lock().expect("visits").clear();
    game.step()?;
    let after = game.digest();
    assert_eq!(*visits.lock().expect("visits"), [127]);
    game.rewind(1)?;
    assert_eq!(game.digest(), before);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), after);
    assert_eq!(*visits.lock().expect("visits"), [127, 127]);
    Ok(())
}
