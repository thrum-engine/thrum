//! Long paths. Each tile records which of its polygons its
//! inner edges join into components. Those components and the portals that
//! cross tile edges between them are a coarse graph of the whole built mesh.
//!
//! A coarse node is one portal across a tile edge, at its midpoint, which is
//! the point the fine search itself measures through. Within a component, two
//! nodes are joined at their straight distance, which no walk through the
//! component's portal midpoints can beat. So a search backwards from the goal
//! over the coarse graph gives each component a cost to the goal that never
//! exceeds the fine search's own, and the fine search, guided by it, goes
//! round a lake without flooding the near shore and still finds the cheapest way.

pub(crate) mod search;

use std::collections::BTreeMap;

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

use crate::{
    agent::Grid,
    geometry::n,
    mesh::loaded::{Loaded, overlap},
};

pub(super) type Component = ([i32; 2], u16);

// The same tie order as a fresh scan in tile, side and portal order.
type Edge = ([i32; 2], usize);
type Order = (Edge, usize);

struct Portal {
    order: Order,
    middle: Vector3,
    ends: [Component; 2],
}

pub(crate) struct CoarseLink {
    pub(crate) id: u32,
    pub(crate) kind: u32,
    pub(crate) start_pos: Vector3,
    pub(crate) end_pos: Vector3,
    pub(crate) start_comp: Component,
    pub(crate) end_comp: Component,
    pub(crate) cost: Number,
    pub(crate) bidirectional: bool,
}

#[derive(Default)]
pub(crate) struct Graph {
    edges: BTreeMap<Edge, Vec<usize>>,
    incident: BTreeMap<Component, Vec<usize>>,
    // Private storage indices can vary with activation order. Only Portal::order
    // breaks ties. Recycle slots so streaming does not grow the graph forever.
    portals: Vec<Portal>,
    free: Vec<usize>,
    links: Vec<CoarseLink>,
    links_starting_in: BTreeMap<Component, Vec<usize>>,
    links_ending_in: BTreeMap<Component, Vec<usize>>,
}

impl Graph {
    pub(crate) fn set_links(&mut self, links: Vec<CoarseLink>) {
        self.links = links;
        self.links_starting_in.clear();
        self.links_ending_in.clear();
        for (i, link) in self.links.iter().enumerate() {
            self.links_starting_in
                .entry(link.start_comp)
                .or_default()
                .push(i);
            self.links_ending_in
                .entry(link.end_comp)
                .or_default()
                .push(i);
        }
    }

    pub(crate) fn link_node_bound(&self) -> u64 {
        (self.links.len() as u64) * 2
    }

    /// Join the usable neighbours, counting each newly examined border once.
    pub(crate) fn join_tile<'a>(
        &mut self,
        tile: [i32; 2],
        grid: &Grid,
        loaded: impl Fn([i32; 2]) -> Option<&'a Loaded>,
    ) -> u64 {
        let mut worked = 0;
        for (edge @ (coord, side), beyond) in borders(tile) {
            if self.edges.contains_key(&edge) {
                continue;
            }
            let (Some(here), Some(there)) = (loaded(coord), loaded(beyond)) else {
                continue;
            };
            let mut portals = Vec::new();
            for mine in &here.sides[side] {
                let polygon = &here.tile.polygons[usize::from(mine.poly)];
                let count = usize::from(polygon.count);
                let e = usize::from(mine.edge);
                let va = here.world[usize::from(polygon.vertices[e])];
                let vb = here.world[usize::from(polygon.vertices[(e + 1) % count])];
                for theirs in &there.sides[(side + 2) % 4] {
                    let Some((t0, t1)) = overlap(grid, *mine, *theirs) else {
                        continue;
                    };
                    let a = va + (vb - va) * t0;
                    let b = va + (vb - va) * t1;
                    let pair = [
                        (coord, here.component[usize::from(mine.poly)]),
                        (beyond, there.component[usize::from(theirs.poly)]),
                    ];
                    portals.push(Portal {
                        order: (edge, portals.len()),
                        middle: (a + b) / n(2),
                        ends: pair,
                    });
                }
            }
            worked += 1;
            self.attach(edge, portals);
        }
        worked
    }

    fn attach(&mut self, edge: Edge, portals: Vec<Portal>) {
        let mut ids = Vec::with_capacity(portals.len());
        for portal in portals {
            let id = self.free.pop().unwrap_or(self.portals.len());
            for end in portal.ends {
                self.incident.entry(end).or_default().push(id);
            }
            if id == self.portals.len() {
                self.portals.push(portal);
            } else {
                self.portals[id] = portal;
            }
            ids.push(id);
        }
        // Remember empty joins too, including when both tiles activate together.
        self.edges.insert(edge, ids);
    }

    pub(crate) fn detach(&mut self, coord: [i32; 2]) {
        for (edge, _) in borders(coord) {
            if let Some(ids) = self.edges.remove(&edge) {
                for id in ids {
                    for end in self.portals[id].ends {
                        if let Some(nodes) = self.incident.get_mut(&end) {
                            nodes.retain(|&other| other != id);
                            if nodes.is_empty() {
                                self.incident.remove(&end);
                            }
                        }
                    }
                    self.free.push(id);
                }
            }
        }
    }
}

/// Canonical origin and positive side, then the opposite tile.
fn borders([x, z]: [i32; 2]) -> [(Edge, [i32; 2]); 4] {
    [
        (([x, z], 1), [x, z + 1]),
        (([x, z], 2), [x + 1, z]),
        (([x, z - 1], 1), [x, z]),
        (([x - 1, z], 2), [x, z]),
    ]
}
