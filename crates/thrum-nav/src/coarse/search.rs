//! A backwards search on the graph of usable tile components.

use std::collections::{BTreeMap, BTreeSet};

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

use super::{Component, Order};
use crate::{NavFilter, NavMesh, NavPoint, PolyRef};

// Allocate only pages reached by this search, even if a large disconnected
// part of the level is resident. Nearby portals usually share a page.
const PAGE: usize = 64;

#[derive(Default)]
struct Distances(BTreeMap<usize, Box<[Option<Number>; PAGE]>>);

impl Distances {
    fn get(&self, id: usize) -> Option<Number> {
        self.0.get(&(id / PAGE))?[id % PAGE]
    }

    fn set(&mut self, id: usize, cost: Number) {
        let page = self
            .0
            .entry(id / PAGE)
            .or_insert_with(|| Box::new([None; PAGE]));
        page[id % PAGE] = Some(cost);
    }
}

pub(crate) struct Coarse {
    goal: Vector3,
    goal_component: Component,
    portals_len: usize,
    to_goal: Distances,
    /// Coarse nodes settled, for the search's counts.
    pub(crate) settled: usize,
}

/// Order key of a nonnegative number.
fn key(value: Number) -> u32 {
    value.max(Number::ZERO).to_bits()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NodeOrder {
    Portal(Order),
    LinkStart(u32),
    LinkEnd(u32),
}

impl NavMesh {
    /// Search the coarse graph backwards from the goal.
    pub(crate) fn coarse(
        &self,
        goal: NavPoint,
        budget: usize,
        filter: &NavFilter,
    ) -> Option<Coarse> {
        let graph = &self.graph;
        let portals_len = graph.portals.len();
        let active_links = graph
            .links
            .iter()
            .filter(|link| !filter.refuses_link(link.kind))
            .map(|link| if link.bidirectional { 2 } else { 1 })
            .sum::<usize>();
        // A partial traversal cannot safely prune the fine search.
        if (portals_len - graph.free.len()) + active_links > budget {
            return None;
        }
        let goal_component = self.component_of(goal.poly)?;
        let mut to_goal = Distances::default();
        let mut open = BTreeSet::new();
        let relax = |to_goal: &mut Distances,
                     open: &mut BTreeSet<(u32, NodeOrder, usize)>,
                     node: usize,
                     order: NodeOrder,
                     value: Number| {
            let old = to_goal.get(node);
            if old.is_none_or(|previous| value < previous) {
                if let Some(old) = old {
                    open.remove(&(key(old), order, node));
                }
                to_goal.set(node, value);
                open.insert((key(value), order, node));
            }
        };
        let relax_component = |to_goal: &mut Distances,
                               open: &mut BTreeSet<(u32, NodeOrder, usize)>,
                               component: Component,
                               from_pos: Vector3,
                               base_cost: Number,
                               skip_portal: Option<usize>| {
            for &other in graph.incident.get(&component).into_iter().flatten() {
                if Some(other) == skip_portal {
                    continue;
                }
                let value = base_cost + (graph.portals[other].middle - from_pos).length();
                relax(
                    to_goal,
                    open,
                    other,
                    NodeOrder::Portal(graph.portals[other].order),
                    value,
                );
            }
            for &link_i in graph.links_ending_in.get(&component).into_iter().flatten() {
                let link = &graph.links[link_i];
                if filter.refuses_link(link.kind) {
                    continue;
                }
                let value = base_cost + (link.end_pos - from_pos).length() + link.cost;
                relax(
                    to_goal,
                    open,
                    portals_len + 2 * link_i,
                    NodeOrder::LinkStart(link.id),
                    value,
                );
            }
            for &link_i in graph
                .links_starting_in
                .get(&component)
                .into_iter()
                .flatten()
            {
                let link = &graph.links[link_i];
                if !link.bidirectional || filter.refuses_link(link.kind) {
                    continue;
                }
                let value = base_cost + (link.start_pos - from_pos).length() + link.cost;
                relax(
                    to_goal,
                    open,
                    portals_len + 2 * link_i + 1,
                    NodeOrder::LinkEnd(link.id),
                    value,
                );
            }
        };
        relax_component(
            &mut to_goal,
            &mut open,
            goal_component,
            goal.at,
            Number::ZERO,
            None,
        );
        let mut settled = 0;
        while let Some((_, _, node)) = open.pop_first() {
            settled += 1;
            let cost = to_goal.get(node).unwrap_or(Number::ZERO);
            if node < portals_len {
                let portal = &graph.portals[node];
                for component in portal.ends {
                    relax_component(
                        &mut to_goal,
                        &mut open,
                        component,
                        portal.middle,
                        cost,
                        Some(node),
                    );
                }
            } else {
                let offset = node - portals_len;
                let link_i = offset / 2;
                let link = &graph.links[link_i];
                if offset.is_multiple_of(2) {
                    // Standing at link.start_pos in start_comp.
                    relax_component(
                        &mut to_goal,
                        &mut open,
                        link.start_comp,
                        link.start_pos,
                        cost,
                        None,
                    );
                } else {
                    // Standing at link.end_pos in end_comp (reverse of bidirectional link).
                    relax_component(
                        &mut to_goal,
                        &mut open,
                        link.end_comp,
                        link.end_pos,
                        cost,
                        None,
                    );
                }
            }
        }
        Some(Coarse {
            goal: goal.at,
            goal_component,
            portals_len,
            to_goal,
            settled,
        })
    }
}

impl Coarse {
    /// A lower bound of the fine search's cost from a point on a polygon to
    /// the goal, or none when the coarse graph joins the polygon's component
    /// to nothing that reaches the goal.
    pub(crate) fn estimate(&self, mesh: &NavMesh, poly: PolyRef, at: Vector3) -> Option<Number> {
        let straight = (at - self.goal).length();
        let component = mesh.component_of(poly)?;
        if component == self.goal_component && !mesh.has_shortcut_link {
            return Some(straight);
        }
        let mut bound: Option<Number> = (component == self.goal_component).then_some(straight);
        for &node in mesh.graph.incident.get(&component).into_iter().flatten() {
            if let Some(rest) = self.to_goal.get(node) {
                let value = (mesh.graph.portals[node].middle - at).length() + rest;
                bound = Some(bound.map_or(value, |b: Number| b.min(value)));
            }
        }
        for &link_i in mesh
            .graph
            .links_starting_in
            .get(&component)
            .into_iter()
            .flatten()
        {
            let node = self.portals_len + 2 * link_i;
            if let Some(rest) = self.to_goal.get(node) {
                let value = (mesh.graph.links[link_i].start_pos - at).length() + rest;
                bound = Some(bound.map_or(value, |b: Number| b.min(value)));
            }
        }
        for &link_i in mesh
            .graph
            .links_ending_in
            .get(&component)
            .into_iter()
            .flatten()
        {
            let link = &mesh.graph.links[link_i];
            if !link.bidirectional {
                continue;
            }
            let node = self.portals_len + 2 * link_i + 1;
            if let Some(rest) = self.to_goal.get(node) {
                let value = (link.end_pos - at).length() + rest;
                bound = Some(bound.map_or(value, |b: Number| b.min(value)));
            }
        }
        if mesh.has_shortcut_link {
            bound
        } else {
            bound.map(|b| b.max(straight))
        }
    }
}
