//! WP7.12: the nearest point says what ground it lies on, and a route is
//! one thing per character whoever reads it.

use thrum_core::{StableId, profile::Number};
use thrum_nav::{
    Ground, MadeTile, NavLevel, NavMesh, NavTile, Next, PolyRef, Polygon, RouteRequest, Spot,
    TileBuilder,
};
use thrum_sim3d::Vector3;

use thrum_nav_fixtures::{
    levels::{n, ratio, v, vi, walker},
    routes::{
        DOOR, LOCKED, ROAD_AREA, STRIP_AREA, across, area_agent, area_ground, area_points,
        gate_rooms, room_gates, route_goal, route_ground, route_start, strip_box,
    },
};

#[test]
fn the_nearest_point_gives_the_area_of_the_strip_the_road_and_plain_ground() {
    let level = area_ground(false);
    let strip = [strip_box()];
    let mesh = NavMesh::build_whole(
        NavLevel::new(&level).with_area_boxes(&strip),
        area_agent(),
        &mut TileBuilder::default(),
    );
    for (name, point) in area_points() {
        let found = mesh.nearest_point(point);
        let expected = match name {
            "strip" => Some((STRIP_AREA, None)),
            "road" => Some((ROAD_AREA, None)),
            "plain" => Some((0, None)),
            _ => None,
        };
        assert_eq!(found.map(|p| (p.area, p.gate)), expected, "{name}");
    }
}

#[test]
fn the_nearest_point_over_a_gates_ground_names_the_gate_open_or_shut() {
    let level = gate_rooms(false, false);
    let gates = room_gates();
    let mut mesh = NavMesh::build_whole(
        NavLevel::new(&level).with_gates(&gates),
        walker(),
        &mut TileBuilder::default(),
    );
    let plain_mesh =
        NavMesh::build_whole(NavLevel::new(&level), walker(), &mut TileBuilder::default());
    let over = |gate: u16| {
        let z = if gate == DOOR { n(6) } else { n(18) };
        Vector3::new(ratio(41, 2), Number::ZERO, z)
    };
    for gate in [DOOR, LOCKED] {
        let without = plain_mesh
            .nearest_point(over(gate))
            .expect("ground without the gate");
        for open in [true, false] {
            mesh.set_gate_open(gate, open);
            let found = mesh.nearest_point(over(gate)).expect("the gate's ground");
            assert_eq!(found.gate, Some(gate), "gate {gate} open {open}");
            assert_eq!(found.area, without.area, "gate {gate} open {open}");
        }
    }
    // Plain ground beside the wall is no gate's.
    let (west, _) = across(n(6));
    let found = mesh.nearest_point(west).expect("plain ground");
    assert_eq!((found.area, found.gate), (0, None));
    assert_eq!(
        mesh.nearest_point(Vector3::new(n(500), Number::ZERO, n(500))),
        None
    );
}

#[test]
fn two_callers_read_one_route_and_a_second_route_replaces_the_first() {
    let level = route_ground();
    let mut mesh =
        NavMesh::build_whole(NavLevel::new(&level), walker(), &mut TileBuilder::default());
    let id = StableId(4);
    mesh.set_route(id, RouteRequest::to(route_goal(), ratio(1, 4)));
    let foot = route_start();
    for _ in 0..2 {
        mesh.route_pass(&|_| Some(foot), 100_000, |jobs, run| {
            jobs.iter_mut().for_each(run);
        });
    }
    let one = mesh.next_step(id).expect("a route");
    let two = mesh.route(id).expect("a route").next;
    assert!(matches!(one, Next::Corner { .. }), "{one:?}");
    assert_eq!(one, two);
    // A second route on the same character replaces the first.
    let other = Vector3::new(n(8), Number::ZERO, n(26));
    mesh.set_route(id, RouteRequest::to(other, ratio(1, 2)));
    assert_eq!(mesh.state().routed().count(), 1);
    let view = mesh.route(id).expect("a route");
    assert_eq!(view.request.goal, other);
    assert_eq!(view.next, Next::Searching);
    for _ in 0..2 {
        mesh.route_pass(&|_| Some(foot), 100_000, |jobs, run| {
            jobs.iter_mut().for_each(run);
        });
    }
    let next = mesh.next_step(id).expect("a route");
    assert!(matches!(next, Next::Corner { .. }), "{next:?}");
    // The path held now ends at the second goal.
    let held = mesh.route(id).expect("a route").corners_left;
    let end = held.last().copied().expect("corners left");
    assert!(
        (end.x - other.x).abs() < n(1) && (end.z - other.z).abs() < n(1),
        "{held:?}"
    );
}

fn square(first: u16, row: u16) -> Polygon {
    Polygon {
        vertices: [first, first + 1, first + row + 1, first + row, 0, 0],
        neighbors: [u16::MAX; 6],
        count: 4,
        area: 0,
        gate: None,
    }
}

fn whole_tile(coord: [i32; 2]) -> NavTile {
    NavTile {
        coord,
        vertices: vec![[0, 0, 0], [64, 0, 0], [0, 0, 64], [64, 0, 64]],
        polygons: vec![square(0, 2)],
    }
}

#[test]
fn distant_tiles_keep_expansion_rounds_then_x_z_and_polygon_ties() {
    let mut ground = Ground::new(walker());
    let made = |at| MadeTile::new(&walker(), whole_tile(at));
    // Insert the greater coordinate first so its island number is lower.
    ground.put(&[made([512, 512]), made([0, 0])]);
    let between = vi(2052, 0, 2052);
    let tried = std::cell::RefCell::new(Vec::new());
    let found = ground
        .toward(between, |island| {
            tried.borrow_mut().push(island);
            true
        })
        .expect("either square");
    // At 2048 both squares touch the search box outside the circle.
    // At 8192 the first is close enough and the second cannot beat it.
    assert_eq!(tried.into_inner(), [1, 0, 1]);
    assert_eq!(found.poly.tile, [0, 0]);
    assert_eq!(found.at, vi(8, 0, 8));
    let far = ground
        .nearest(between, [n(8192), n(1)], |island| island == 0)
        .unwrap();
    assert_eq!(far.poly.tile, [512, 512]);

    let old = ground.clone();
    ground.put(&[made([0, -512])]);
    let between = vi(4, 0, -2044);
    let tie = |ground: &Ground| ground.nearest(between, [n(2045), n(1)], |_| true).unwrap();
    assert_eq!(tie(&old).poly.tile, [0, 0]);
    assert_eq!(tie(&ground).poly.tile, [0, -512]);
    let mut split = whole_tile([0, 0]);
    split.polygons = [[0, 1, 3, 0, 0, 0], [3, 2, 0, 0, 0, 0]]
        .map(|vertices| Polygon {
            vertices,
            count: 3,
            ..square(0, 2)
        })
        .into();
    ground.put(&[MadeTile::new(&walker(), split)]);
    let at = vi(4, 0, 4);
    let point = |island: fn(u32) -> bool| ground.nearest(at, [n(1), n(1)], island);
    assert_eq!(point(|_| true).unwrap().poly.poly, 0);
    assert_eq!(point(|i| i == 2).unwrap().poly.poly, 1);
    assert!(ground.nearest(at, [n(-8), n(1)], |_| true).is_none());
}

// One winding passage across 32 rows of 64 squares. Only its ends are outside the gate.
fn winding_passage() -> NavTile {
    let mut tile = NavTile {
        coord: [0; 2],
        vertices: (0..=32)
            .flat_map(|z| (0..=64).map(move |x| [x, 0, z]))
            .collect(),
        polygons: Vec::new(),
    };
    for i in 0..2048_u16 {
        let (z, along) = (i / 64, i % 64);
        let (x, back, ahead) = if z % 2 == 0 {
            (along, 3, 1)
        } else {
            (63 - along, 1, 3)
        };
        let mut cell = square(65 * z + x, 65);
        if i > 0 {
            cell.neighbors[if along == 0 { 0 } else { back }] = i - 1;
        }
        if i < 2047 {
            cell.neighbors[if along == 63 { 2 } else { ahead }] = i + 1;
        }
        cell.gate = (i > 0 && i < 2047).then_some(DOOR);
        tile.polygons.push(cell);
    }
    tile
}

#[test]
fn a_long_flood_keeps_the_order_of_picks_and_islands() {
    let mut open = Ground::new(walker());
    open.put(&[MadeTile::new(&walker(), winding_passage())]);
    let cell = |poly| PolyRef { tile: [0; 2], poly };
    let walled = open.walled(&[DOOR]).unwrap();
    assert_eq!(walled.islands_at(&open, cell(1024), &[DOOR]), [2047, 0]);
    let end = Spot {
        poly: cell(2047),
        at: v(n(0), n(0), ratio(31, 8)),
    };
    let around = open.around(end, end.at, n(16));
    // All squares have equal area. Starting at the far end visits them in reverse.
    for index in [0, 1, 63, 64, 511, 1024, 2047] {
        let mut draws = [ratio(2 * index + 1, 4096), n(0), n(0), n(0)].into_iter();
        let point = open.pick(&around, &mut || draws.next().unwrap()).unwrap();
        assert_eq!(draws.len(), 0);
        let i = 2047 - index;
        let z = i / 64;
        let x = if z % 2 == 0 { i % 64 } else { 63 - i % 64 };
        assert_eq!(point, v(ratio(x, 8), n(0), ratio(z, 8)));
    }
}
