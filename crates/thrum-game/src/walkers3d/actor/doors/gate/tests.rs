use super::*;
use thrum_nav::{NavPortalState, TravelState};

#[test]
fn a_moving_leaf_allows_approach_around_a_clear_corner_but_no_crossing() {
    // At the approach signal the gap is 55 cm. This walker needs 70 cm.
    let mut gates = Gates(vec![Gate {
        entity: Entity(1),
        door: Door3d::swings().opened(),
        way: Doorway {
            sill: Vec3::ZERO,
            along: vec3(1, 0, 0),
            half: num(0.475),
            height: num(2.1),
            leaf: Vec3::ZERO,
        },
        portal: NavPortalState {
            clear_width: Number::literal(0.55),
            clear_height: Number::literal(2.1),
            travel_state: TravelState::Opening,
            obstacle_revision: 0,
        },
        number: 0,
    }]);
    let size = [num(0.35), num(1.75)];
    let at = |depth: Num| point(vec3(0.703, 0, depth));
    for sign in [Num::ONE, -Num::ONE] {
        let from = at(sign * num(0.43));
        let near = at(sign * num(0.379));
        assert!(gates.0[0].ready_to_approach(size));
        assert!(!gates.0[0].admits(size));
        assert!(gates.stops(size, from, near).is_none());
        assert!(gates.stops(size, from, at(sign * num(0.25))).is_some());
        assert!(gates.stops(size, from, at(-sign * num(0.43))).is_some());
    }
    gates.0[0].portal.travel_state = TravelState::Blocked;
    assert!(!gates.0[0].ready_to_approach(size));
    assert!(gates.stops(size, at(num(0.43)), at(num(0.379))).is_some());
    assert!(gates.0[0].ready_to_approach([num(0.2), size[1]]));
}
