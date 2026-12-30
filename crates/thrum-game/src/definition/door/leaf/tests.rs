use std::cell::Cell;

use super::*;

#[test]
fn the_leaf_only_checks_the_swing_while_opening_and_says_it_once() {
    let who = Entity(1);
    let at = Transform3d::ORIGIN;
    let collider = Collider3d::cuboid(0.9, 2.1, 0.05).standing();
    let mut row = Row::new(who, Door3d::swings(), at, &collider, who, None);
    let mut events = Vec::new();
    prepare(std::slice::from_mut(&mut row), &mut |event| {
        events.push(event);
    });
    assert_eq!(events, []);
    assert!(row.reach().is_none());
    let mut closed = row.placement();
    assert_eq!(closed.pose, at);
    assert_eq!(closed.solid, None);

    closed.door.open(vec3(0, 0, -1));
    let mut row = Row::new(who, closed.door, at, &collider, who, None);
    prepare(std::slice::from_mut(&mut row), &mut |event| {
        events.push(event);
    });
    assert!(row.reach().is_some());
    let visits = Cell::new(0);
    row.turn(
        &[],
        &|_, _| {
            visits.set(visits.get() + 1);
            false
        },
        Seconds::lit(1.0),
        &mut |event| events.push(event),
    );
    assert_eq!(visits.get(), LOOKS);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].door, who);
    assert_eq!(events[0].how, DoorUse::Opened);
    assert!(row.reach().is_none());
    let open = row.placement();
    assert!(open.door.is_open());
    assert_ne!(open.pose, at);
    assert_eq!(open.solid, None);
}
