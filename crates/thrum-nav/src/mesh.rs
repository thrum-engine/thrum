//! The tiles of one nav agent, their generations and the queue of tiles waiting.

pub(crate) mod loaded;
mod ready;

use std::{collections::BTreeMap, sync::Arc};

use thrum_core::profile::{Number, StateEncode};
use thrum_sim3d::Vector3;

use crate::{
    NavAgent, NavLevel, NavLink, NavPoint, NavTile, PolyRef, TileBuilder,
    agent::Grid,
    coarse::{CoarseLink, Component, Graph},
    geometry::{closest_on_polygon, n},
    input::{Primitive, TileId, TilePrice, price},
    mesh::loaded::{Loaded, corners, overlap},
    state::{GateState, LinkState, NavState, Queued, TileSlot, TileStatus},
};

/// A nav link whose two ends attach on usable tiles of this mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AttachedLink {
    pub(crate) id: u32,
    pub(crate) start: NavPoint,
    pub(crate) end: NavPoint,
    pub(crate) kind: u32,
    pub(crate) bidirectional: bool,
    pub(crate) cost: Number,
    pub(crate) open: bool,
    pub(crate) generation: u32,
}

/// A point of interest: tiles whose square lies within its radius across the
/// ground are wanted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interest {
    /// Where it stands.
    pub at: Vector3,
    /// How far round it tiles are wanted.
    pub radius: Number,
}

/// How tiles on demand are paid for and dropped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Demand {
    /// Credit added each tick, in admitted cost.
    pub allowance: u64,
    /// A tile further than this beyond every radius is dropped.
    pub margin: Number,
}

/// What one step of the nav state did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepReport {
    /// Tiles that became usable at the start of this tick.
    pub usable: Vec<[i32; 2]>,
    /// Tiles admitted this tick, in queue order, with their costs.
    pub admitted: Vec<([i32; 2], u64)>,
    /// Tiles dropped because they left every radius by more than the margin.
    pub dropped: Vec<[i32; 2]>,
    /// Tiles newly queued.
    pub queued: Vec<[i32; 2]>,
    /// Credit after this tick's admissions.
    pub credit: u64,
}

/// Where a tile's bytes come from when the cache lacks them. A store holds
/// each tile in its stored form ([`NavTile::to_stored`]) under its identity.
pub trait TileStore {
    /// The nav build will want the bytes under this identity: it asks when
    /// the tile is queued, so a store that fetches from afar may start now.
    /// What has arrived by the tick the tile is readied is used.
    fn request(&self, identity: TileId) {
        let _ = identity;
    }

    /// The bytes held under an identity that have arrived, or nothing.
    fn fetch(&self, identity: TileId) -> Option<Vec<u8>>;
}

/// A tile store held in memory.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    tiles: BTreeMap<TileId, Vec<u8>>,
}

impl MemoryStore {
    /// Hold bytes under an identity.
    pub fn put(&mut self, identity: TileId, bytes: Vec<u8>) {
        self.tiles.insert(identity, bytes);
    }

    /// Identities held.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether nothing is held.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
}

impl TileStore for MemoryStore {
    fn fetch(&self, identity: TileId) -> Option<Vec<u8>> {
        self.tiles.get(&identity).cloned()
    }
}

/// A store that holds nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoStore;

impl TileStore for NoStore {
    fn fetch(&self, _: TileId) -> Option<Vec<u8>> {
        None
    }
}

/// A tile to build or fetch before the tick's first query.
#[derive(Debug)]
pub struct BuildJob {
    /// The tile.
    pub coord: [i32; 2],
    /// Its identity.
    pub identity: TileId,
    /// The built tile, once built.
    pub tile: Option<NavTile>,
}

/// Where the bytes of the tiles readied in one call came from. Not world state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadyCounts {
    /// Taken from the cache by identity.
    pub cached: usize,
    /// Taken from the store.
    pub stored: usize,
    /// Built.
    pub built: usize,
    /// Store bytes refused and built instead.
    pub refused: usize,
}

struct Resident {
    generation: u32,
    loaded: Arc<Loaded>,
}

impl Resident {
    fn usable<'a>(
        state: &NavState,
        resident: &'a BTreeMap<[i32; 2], Self>,
        coord: [i32; 2],
    ) -> Option<&'a Loaded> {
        let slot = state.slots.get(&coord)?;
        if slot.status != TileStatus::Usable {
            return None;
        }
        let resident = resident.get(&coord)?;
        (resident.generation == slot.generation).then_some(&*resident.loaded)
    }

    // Each polygon can close once. Opposing sides with a and b edges
    // create at most a*b coarse nodes, bounded by (a² + b²)/2.
    fn search_bound(&self) -> u64 {
        let squares: u64 = self
            .loaded
            .sides
            .iter()
            .map(|side| (side.len() as u64).pow(2))
            .sum();
        self.loaded.tile.polygons.len() as u64 + squares.div_ceil(2)
    }
}

/// The nav tiles of one nav agent: the nav state, which is authority, and the
/// tile cache, which is derived. A tile that has changed answers as absent
/// until it is rebuilt.
pub struct NavMesh {
    pub(crate) agent: NavAgent,
    pub(crate) grid: Grid,
    pub(crate) state: NavState,
    /// Bytes the queries read, by tile, at the generation they were readied for.
    resident: BTreeMap<[i32; 2], Resident>,
    pub(crate) graph: Graph,
    pub(crate) joined_edges: u64,
    /// Sum over resident tiles, maintained at insertion and removal.
    pub(crate) search_bound: u64,
    /// Built tiles by identity, kept after their tile is dropped.
    cache: BTreeMap<TileId, Arc<Loaded>>,
    scratch: Vec<Primitive>,
    totals: ReadyCounts,
    /// Saved crossings need the restored tile geometry once, before use.
    restored_routes: bool,
    /// Open and closed links whose two ends attach on usable tiles, in id order.
    pub(crate) attached_links: Vec<AttachedLink>,
    /// Outgoing open attached links from each polygon: `(attached_index, forward)`.
    pub(crate) links_from: BTreeMap<PolyRef, Vec<(usize, bool)>>,
    /// Whether any open attached link has a cost below its straight distance.
    pub(crate) has_shortcut_link: bool,
}

impl NavMesh {
    /// An empty mesh for one nav agent.
    pub fn new(agent: NavAgent) -> Self {
        Self {
            grid: Grid::new(&agent),
            agent,
            state: NavState::default(),
            resident: BTreeMap::new(),
            search_bound: 0,
            graph: Graph::default(),
            joined_edges: 0,
            cache: BTreeMap::new(),
            scratch: Vec::new(),
            totals: ReadyCounts::default(),
            restored_routes: false,
            attached_links: Vec::new(),
            links_from: BTreeMap::new(),
            has_shortcut_link: false,
        }
    }

    /// Build every tile of the level's ground: each tile whose square reaches
    /// the bounds of a piece on the agent's layers or of a box only navigation sees.
    pub fn build_whole(level: NavLevel<'_>, agent: NavAgent, builder: &mut TileBuilder) -> Self {
        let mut mesh = Self::new(agent);
        mesh.declare_gates(level);
        mesh.declare_links(level);
        mesh.want(level_tiles(level, &agent));
        mesh.build_pending(level, builder);
        mesh
    }

    /// The nav agent.
    pub fn agent(&self) -> &NavAgent {
        &self.agent
    }

    /// The nav state, for a world's digest and history.
    pub fn state(&self) -> &NavState {
        &self.state
    }

    /// Put back a nav state from history. The cache is kept, and the tiles
    /// the state calls usable are readied again by [`Self::ready`].
    pub fn restore(&mut self, state: &NavState) {
        self.state.clone_from(state);
        self.restored_routes = !state.routes.is_empty();
        self.resident.clear();
        self.graph = Graph::default();
        self.search_bound = 0;
        self.attached_links.clear();
        self.links_from.clear();
        self.has_shortcut_link = false;
    }

    /// Empty the tile cache. Answers do not change once [`Self::ready`] has run.
    pub fn empty_cache(&mut self) {
        self.resident.clear();
        self.graph = Graph::default();
        self.search_bound = 0;
        self.cache.clear();
        self.attached_links.clear();
        self.links_from.clear();
        self.has_shortcut_link = false;
    }

    /// Where readied bytes have come from since the mesh was made.
    pub fn ready_totals(&self) -> ReadyCounts {
        self.totals
    }

    /// Queue tiles to be built, in the order given, skipping known ones.
    pub fn want(&mut self, tiles: impl IntoIterator<Item = [i32; 2]>) {
        for coord in tiles {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.state.slots.entry(coord)
            {
                entry.insert(TileSlot {
                    generation: 0,
                    status: TileStatus::Queued,
                });
                self.state.queue.push(Queued {
                    coord,
                    cost: None,
                    front: false,
                });
            }
        }
    }

    /// Tiles waiting to be built, in queue order.
    pub fn pending(&self) -> Vec<[i32; 2]> {
        self.state.queue.iter().map(|q| q.coord).collect()
    }

    /// Build every waiting tile in queue order, ignoring the allowance, as a
    /// level built whole does, returning how many were built.
    pub fn build_pending(&mut self, level: NavLevel<'_>, builder: &mut TileBuilder) -> usize {
        self.declare_gates(level);
        self.declare_links(level);
        let pending = std::mem::take(&mut self.state.queue);
        self.state.credit = 0;
        for entry in &pending {
            let price = price(level, &self.agent, entry.coord, &mut self.scratch);
            let tile = builder.build(level, &self.agent, entry.coord);
            if let Some(slot) = self.state.slots.get_mut(&entry.coord) {
                slot.status = TileStatus::Usable;
            }
            self.place(entry.coord, price.identity, tile);
        }
        if !pending.is_empty() {
            self.state.usable_tiles_changed();
        }
        if !self.state.links.is_empty() {
            self.refresh_links();
        }
        pending.len()
    }

    /// Make a built tile usable now, at the generation its slot holds.
    pub fn insert(&mut self, level: NavLevel<'_>, tile: NavTile) {
        let coord = tile.coord;
        let price = price(level, &self.agent, coord, &mut self.scratch);
        let slot = self.state.slots.entry(coord).or_insert(TileSlot {
            generation: 0,
            status: TileStatus::Usable,
        });
        slot.status = TileStatus::Usable;
        self.state.queue.retain(|q| q.coord != coord);
        self.state.usable_tiles_changed();
        self.place(coord, price.identity, tile);
        if !self.state.links.is_empty() {
            self.refresh_links();
        }
    }

    fn remove_resident(&mut self, coord: [i32; 2]) {
        if let Some(old) = self.resident.remove(&coord) {
            self.search_bound -= old.search_bound();
            self.graph.detach(coord);
        }
    }

    pub(crate) fn component_of(&self, poly: PolyRef) -> Option<Component> {
        let loaded = self.loaded(poly.tile)?;
        Some((poly.tile, *loaded.component.get(usize::from(poly.poly))?))
    }

    /// Tile edges whose coarse joins this mesh has computed since creation.
    pub fn coarse_edges_worked(&self) -> u64 {
        self.joined_edges
    }

    fn join_tile(&mut self, tile: [i32; 2]) {
        let (state, resident) = (&self.state, &self.resident);
        self.joined_edges += self.graph.join_tile(tile, &self.grid, |coord| {
            Resident::usable(state, resident, coord)
        });
    }

    fn install(&mut self, coord: [i32; 2], resident: Resident) {
        self.search_bound += resident.search_bound();
        if let Some(old) = self.resident.insert(coord, resident) {
            self.search_bound -= old.search_bound();
            self.graph.detach(coord);
        }
        self.join_tile(coord);
    }

    fn place(&mut self, coord: [i32; 2], identity: TileId, tile: NavTile) {
        let loaded = Arc::new(Loaded::new(tile, &self.grid));
        self.cache.insert(identity, Arc::clone(&loaded));
        let generation = self.state.slots.get(&coord).map_or(0, |s| s.generation);
        self.install(coord, Resident { generation, loaded });
    }

    /// Hold the state of every nav gate the level declares: a gate new to the
    /// nav state starts with its declared lock and whether it is open, and a
    /// gate the level no longer declares leaves it.
    pub fn declare_gates(&mut self, level: NavLevel<'_>) {
        let state = &mut self.state;
        state.gates.retain(|id, _| level.gate(*id).is_some());
        for gate in level.gates {
            state.gates.entry(gate.id).or_insert_with(|| {
                state.gate_high = state.gate_high.wrapping_add(1);
                GateState {
                    kind: gate.kind,
                    lock: gate.lock,
                    open: gate.open,
                    generation: state.gate_high,
                }
            });
        }
    }

    /// Open or shut a nav gate. A change raises its generation and changes no
    /// tile. Returns whether the gate is known.
    pub fn set_gate_open(&mut self, id: u16, open: bool) -> bool {
        self.change_gate(id, |gate| {
            let changed = gate.open != open;
            gate.open = open;
            changed
        })
    }

    /// Change a nav gate's lock number, zero for none. A change raises its
    /// generation and changes no tile. Returns whether the gate is known.
    pub fn set_gate_lock(&mut self, id: u16, lock: u32) -> bool {
        self.change_gate(id, |gate| {
            let changed = gate.lock != lock;
            gate.lock = lock;
            changed
        })
    }

    fn change_gate(&mut self, id: u16, change: impl FnOnce(&mut GateState) -> bool) -> bool {
        let Some(gate) = self.state.gates.get_mut(&id) else {
            return false;
        };
        if change(gate) {
            self.state.gate_high = self.state.gate_high.wrapping_add(1);
            gate.generation = self.state.gate_high;
        }
        true
    }

    /// Hold the state of every nav link the level declares: a link new to the
    /// nav state starts with its declared fields and whether it is open, and a
    /// declared link the level no longer declares leaves it. Links added by a
    /// rule are kept.
    pub fn declare_links(&mut self, level: NavLevel<'_>) {
        if level.links.is_empty() && self.state.links.values().all(|link| link.added) {
            return;
        }
        let state = &mut self.state;
        let before = state.links.len();
        state
            .links
            .retain(|id, link| link.added || level.link(*id).is_some());
        let mut changed = state.links.len() != before;
        for link in level.links {
            if let std::collections::btree_map::Entry::Vacant(entry) = state.links.entry(link.id) {
                state.link_high = state.link_high.wrapping_add(1);
                entry.insert(LinkState {
                    start: link.start,
                    end: link.end,
                    kind: link.kind,
                    bidirectional: link.bidirectional,
                    cost: link.cost,
                    open: link.open,
                    generation: state.link_high,
                    added: false,
                });
                changed = true;
            }
        }
        if changed {
            self.refresh_links();
        }
    }

    /// Add a nav link while the level runs. Changes no tile's bytes or
    /// generation. Returns whether the link was accepted (all numbers finite
    /// and any cost nonnegative).
    pub fn add_link(&mut self, link: NavLink) -> bool {
        let finite = [
            link.start.x,
            link.start.y,
            link.start.z,
            link.end.x,
            link.end.y,
            link.end.z,
        ]
        .iter()
        .all(StateEncode::is_finite);
        let cost_ok = link.cost.is_none_or(|c| c.is_finite() && c >= Number::ZERO);
        if !finite || !cost_ok {
            return false;
        }
        self.state.link_high = self.state.link_high.wrapping_add(1);
        let generation = self.state.link_high;
        self.state.links.insert(
            link.id,
            LinkState {
                start: link.start,
                end: link.end,
                kind: link.kind,
                bidirectional: link.bidirectional,
                cost: link.cost,
                open: link.open,
                generation,
                added: true,
            },
        );
        self.refresh_links();
        true
    }

    /// Remove a nav link while the level runs. Changes no tile's bytes or
    /// generation. Returns whether the link existed.
    pub fn remove_link(&mut self, id: u32) -> bool {
        if self.state.links.remove(&id).is_none() {
            return false;
        }
        self.state.link_high = self.state.link_high.wrapping_add(1);
        self.refresh_links();
        true
    }

    /// Open or close a nav link. A change raises its generation and changes no
    /// tile. Returns whether the link is known.
    pub fn set_link_open(&mut self, id: u32, open: bool) -> bool {
        let Some(link) = self.state.links.get_mut(&id) else {
            return false;
        };
        if link.open != open {
            link.open = open;
            self.state.link_high = self.state.link_high.wrapping_add(1);
            link.generation = self.state.link_high;
            self.refresh_links();
        }
        true
    }

    /// Recompute attached nav links and their coarse graph edges from the
    /// current nav state and usable tiles.
    pub(crate) fn refresh_links(&mut self) {
        self.attached_links.clear();
        self.links_from.clear();
        self.has_shortcut_link = false;
        let mut coarse = Vec::new();
        for (&id, &link) in &self.state.links {
            let (Some(start), Some(end)) =
                (self.nearest_point(link.start), self.nearest_point(link.end))
            else {
                continue;
            };
            let straight = (end.at - start.at).length();
            let cost = link.cost.unwrap_or(straight).max(Number::ZERO);
            let idx = self.attached_links.len();
            self.attached_links.push(AttachedLink {
                id,
                start,
                end,
                kind: link.kind,
                bidirectional: link.bidirectional,
                cost,
                open: link.open,
                generation: link.generation,
            });
            if link.open {
                if cost < straight {
                    self.has_shortcut_link = true;
                }
                self.links_from
                    .entry(start.poly)
                    .or_default()
                    .push((idx, true));
                if link.bidirectional {
                    self.links_from
                        .entry(end.poly)
                        .or_default()
                        .push((idx, false));
                }
                if let (Some(start_comp), Some(end_comp)) =
                    (self.component_of(start.poly), self.component_of(end.poly))
                {
                    coarse.push(CoarseLink {
                        id,
                        kind: link.kind,
                        start_pos: start.at,
                        end_pos: end.at,
                        start_comp,
                        end_comp,
                        cost,
                        bidirectional: link.bidirectional,
                    });
                }
            }
        }
        self.graph.set_links(coarse);
    }

    /// Worst-case work bound for route pass reservation, including coarse link
    /// nodes.
    pub(crate) fn total_search_bound(&self) -> u64 {
        self.search_bound + self.graph.link_node_bound()
    }

    /// A piece of the level with these bounds was added, removed or moved:
    /// as [`Self::level_changed`], except that collision wholly inside a nav
    /// gate's box is the gate's leaf and changes no tile.
    pub fn piece_changed(
        &mut self,
        level: NavLevel<'_>,
        min: Vector3,
        max: Vector3,
    ) -> Vec<[i32; 2]> {
        if level.is_leaf(min, max) {
            return Vec::new();
        }
        self.level_changed(min, max)
    }

    /// The level changed inside a box: each tile whose padded bounds the box
    /// reaches gets a new generation and waits, at the front of the queue, to be
    /// rebuilt. Returns the tiles changed, in grid order.
    pub fn level_changed(&mut self, min: Vector3, max: Vector3) -> Vec<[i32; 2]> {
        let mut changed = Vec::new();
        for (&coord, slot) in &mut self.state.slots {
            let ([lx, lz], [hx, hz]) = self.agent.padded_bounds(coord);
            if min.x <= hx && max.x >= lx && min.z <= hz && max.z >= lz {
                slot.generation = slot.generation.wrapping_add(1);
                self.state.high = self.state.high.max(slot.generation);
                slot.status = TileStatus::Queued;
                changed.push(coord);
            }
        }
        for coord in &changed {
            self.remove_resident(*coord);
        }
        if !changed.is_empty() && !self.state.links.is_empty() {
            self.refresh_links();
        }
        self.state.queue.retain(|q| !changed.contains(&q.coord));
        let rest = std::mem::take(&mut self.state.queue);
        self.state.queue.extend(changed.iter().map(|&coord| Queued {
            coord,
            cost: None,
            front: true,
        }));
        self.state.queue.extend(rest);
        changed
    }

    /// Advance the nav state one tick round the points of interest: tiles
    /// admitted last tick become usable, tiles that left every radius by more
    /// than the margin are dropped, wanted tiles are queued by distance from
    /// the nearest point of interest and then by grid position, behind any
    /// changed tile, and the credit grows by the allowance and pays for tiles
    /// from the front of the queue.
    pub fn step(
        &mut self,
        level: NavLevel<'_>,
        interests: &[Interest],
        demand: Demand,
    ) -> StepReport {
        self.step_with_store(level, interests, demand, &NoStore)
    }

    /// [`Self::step`], asking the tile store for each newly priced tile's
    /// bytes, so they may arrive before the tile is readied. What the store
    /// holds changes nothing of the nav state.
    pub fn step_with_store(
        &mut self,
        level: NavLevel<'_>,
        interests: &[Interest],
        demand: Demand,
        store: &dyn TileStore,
    ) -> StepReport {
        self.declare_gates(level);
        self.declare_links(level);
        let mut report = StepReport::default();
        for (&coord, slot) in &mut self.state.slots {
            if slot.status == TileStatus::Admitted {
                slot.status = TileStatus::Usable;
                report.usable.push(coord);
            }
        }
        let size = self.agent.tile_size();
        let distance = |coord: [i32; 2]| -> Option<Number> {
            interests
                .iter()
                .map(|interest| square_distance(coord, size, interest) - interest.radius)
                .reduce(Number::min)
        };
        let far: Vec<[i32; 2]> = self
            .state
            .slots
            .keys()
            .copied()
            .filter(|&coord| distance(coord).is_none_or(|d| d > demand.margin))
            .collect();
        let mut usable_dropped = false;
        for coord in &far {
            let slot = self.state.slots.remove(coord);
            usable_dropped |= slot.is_some_and(|slot| slot.status == TileStatus::Usable);
            self.remove_resident(*coord);
        }
        for &coord in &report.usable {
            self.join_tile(coord);
        }
        if usable_dropped || !report.usable.is_empty() {
            self.state.usable_tiles_changed();
            if !self.state.links.is_empty() {
                self.refresh_links();
            }
        }
        self.state.queue.retain(|q| !far.contains(&q.coord));
        report.dropped = far;
        for interest in interests {
            let [x0, z0] = self.agent.tile_of(
                interest.at.x - interest.radius,
                interest.at.z - interest.radius,
            );
            let [x1, z1] = self.agent.tile_of(
                interest.at.x + interest.radius,
                interest.at.z + interest.radius,
            );
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let coord = [x, z];
                    if self.state.slots.contains_key(&coord)
                        || square_distance(coord, size, interest) > interest.radius
                    {
                        continue;
                    }
                    self.state.high = self.state.high.wrapping_add(1);
                    self.state.slots.insert(
                        coord,
                        TileSlot {
                            generation: self.state.high,
                            status: TileStatus::Queued,
                        },
                    );
                    self.state.queue.push(Queued {
                        coord,
                        cost: None,
                        front: false,
                    });
                    report.queued.push(coord);
                }
            }
        }
        for entry in &mut self.state.queue {
            if entry.cost.is_none() {
                let price = price(level, &self.agent, entry.coord, &mut self.scratch);
                entry.cost = Some(price.cost);
                store.request(price.identity);
            }
        }
        let order = |entry: &Queued| {
            (
                !entry.front,
                if entry.front {
                    0
                } else {
                    distance(entry.coord).map_or(u32::MAX, order_key)
                },
                entry.coord[1],
                entry.coord[0],
            )
        };
        self.state.queue.sort_by_key(order);
        self.state.credit = self.state.credit.saturating_add(demand.allowance);
        let mut admitted = 0;
        for entry in &self.state.queue {
            let cost = entry.cost.unwrap_or(0);
            if cost > self.state.credit {
                break;
            }
            self.state.credit -= cost;
            if let Some(slot) = self.state.slots.get_mut(&entry.coord) {
                slot.status = TileStatus::Admitted;
            }
            report.admitted.push((entry.coord, cost));
            admitted += 1;
        }
        self.state.queue.drain(..admitted);
        if self.state.queue.is_empty() {
            self.state.credit = 0;
        }
        report.credit = self.state.credit;
        report
    }

    /// The admitted cost and identity of a tile, from the level alone.
    pub fn price(&mut self, level: NavLevel<'_>, coord: [i32; 2]) -> TilePrice {
        price(level, &self.agent, coord, &mut self.scratch)
    }

    /// A tile's generation, if the mesh knows the tile.
    pub fn generation(&self, coord: [i32; 2]) -> Option<u32> {
        self.state.slots.get(&coord).map(|slot| slot.generation)
    }

    /// A usable tile.
    pub fn tile(&self, coord: [i32; 2]) -> Option<&NavTile> {
        self.loaded(coord).map(|loaded| &loaded.tile)
    }

    /// Usable tiles in grid order.
    pub fn tiles(&self) -> impl Iterator<Item = &NavTile> {
        self.state
            .slots
            .keys()
            .filter_map(|&coord| self.loaded(coord).map(|l| &l.tile))
    }

    /// The closest point on the mesh no further than the nav agent's height
    /// above or below the position, nor further than that across the ground.
    pub fn nearest_point(&self, position: Vector3) -> Option<NavPoint> {
        let reach = self.agent.height;
        let mut best: Option<(Number, NavPoint)> = None;
        let [x0, z0] = self.agent.tile_of(position.x - reach, position.z - reach);
        let [x1, z1] = self.agent.tile_of(position.x + reach, position.z + reach);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let Some(loaded) = self.loaded([x, z]) else {
                    continue;
                };
                for (index, polygon) in loaded.tile.polygons.iter().enumerate() {
                    let [lo, hi] = loaded.bounds[index];
                    if position.x < lo.x - reach
                        || position.x > hi.x + reach
                        || position.z < lo.z - reach
                        || position.z > hi.z + reach
                        || position.y < lo.y - reach
                        || position.y > hi.y + reach
                    {
                        continue;
                    }
                    let points: Vec<Vector3> = corners(loaded, polygon).collect();
                    let at = closest_on_polygon(&points, position);
                    let (dx, dz) = (at.x - position.x, at.z - position.z);
                    if (at.y - position.y).abs() > reach || dx * dx + dz * dz > reach * reach {
                        continue;
                    }
                    let offset = at - position;
                    let distance = offset.dot(offset);
                    if best.is_none_or(|(d, _)| distance < d) {
                        best = Some((
                            distance,
                            NavPoint {
                                at,
                                poly: PolyRef {
                                    tile: [x, z],
                                    poly: u16::try_from(index).unwrap_or(u16::MAX),
                                },
                                area: polygon.area,
                                gate: polygon.gate,
                            },
                        ));
                    }
                }
            }
        }
        best.map(|(_, point)| point)
    }

    /// A polygon's corners in world space.
    pub fn polygon(&self, poly: PolyRef) -> Option<Vec<Vector3>> {
        let loaded = self.loaded(poly.tile)?;
        let polygon = loaded.tile.polygons.get(usize::from(poly.poly))?;
        Some(corners(loaded, polygon).collect())
    }

    pub(crate) fn loaded(&self, coord: [i32; 2]) -> Option<&Loaded> {
        Resident::usable(&self.state, &self.resident, coord)
    }

    /// Polygons beyond one edge, with the portal between them as (left, right)
    /// seen walking out of `from`. Tiles that are absent give none.
    pub(crate) fn neighbors(
        &self,
        from: PolyRef,
        mut visit: impl FnMut(PolyRef, Vector3, Vector3),
    ) {
        let Some(loaded) = self.loaded(from.tile) else {
            return;
        };
        let polygon = &loaded.tile.polygons[usize::from(from.poly)];
        let count = usize::from(polygon.count);
        let ccw = loaded.anticlockwise[usize::from(from.poly)];
        for e in 0..count {
            let va = loaded.world[usize::from(polygon.vertices[e])];
            let vb = loaded.world[usize::from(polygon.vertices[(e + 1) % count])];
            if let Some(inner) = polygon.inner_neighbor(e) {
                let (l, r) = if ccw { (vb, va) } else { (va, vb) };
                visit(
                    PolyRef {
                        tile: from.tile,
                        poly: inner,
                    },
                    l,
                    r,
                );
                continue;
            }
            let Some(side) = polygon.portal_side(e) else {
                continue;
            };
            let offset = [[-1, 0], [0, 1], [1, 0], [0, -1]][side];
            let other = [from.tile[0] + offset[0], from.tile[1] + offset[1]];
            let Some(beyond) = self.loaded(other) else {
                continue;
            };
            let mine = loaded.sides[side]
                .iter()
                .find(|s| usize::from(s.poly) == usize::from(from.poly) && usize::from(s.edge) == e)
                .copied();
            let Some(mine) = mine else { continue };
            for theirs in &beyond.sides[(side + 2) % 4] {
                if let Some((a, b)) = overlap(&self.grid, mine, *theirs) {
                    let point = |t: Number| va + (vb - va) * t;
                    let (pa, pb) = (point(a), point(b));
                    let (l, r) = if ccw { (pb, pa) } else { (pa, pb) };
                    visit(
                        PolyRef {
                            tile: other,
                            poly: theirs.poly,
                        },
                        l,
                        r,
                    );
                }
            }
        }
    }

    /// Fractions along a portal edge that a loaded neighbour tile covers,
    /// sorted by start.
    pub(crate) fn portal_cover(
        &self,
        loaded: &Loaded,
        poly: u16,
        edge: usize,
        out: &mut Vec<(Number, Number)>,
    ) {
        out.clear();
        let polygon = &loaded.tile.polygons[usize::from(poly)];
        let Some(side) = polygon.portal_side(edge) else {
            return;
        };
        let offset = [[-1, 0], [0, 1], [1, 0], [0, -1]][side];
        let other = [
            loaded.tile.coord[0] + offset[0],
            loaded.tile.coord[1] + offset[1],
        ];
        let Some(beyond) = self.loaded(other) else {
            return;
        };
        let Some(mine) = loaded.sides[side]
            .iter()
            .find(|s| s.poly == poly && usize::from(s.edge) == edge)
            .copied()
        else {
            return;
        };
        for theirs in &beyond.sides[(side + 2) % 4] {
            if let Some(span) = overlap(&self.grid, mine, *theirs) {
                out.push(span);
            }
        }
        out.sort_by(|a, b| {
            let order =
                |x: Number, y: Number| x.partial_cmp(&y).unwrap_or(core::cmp::Ordering::Equal);
            order(a.0, b.0).then(order(a.1, b.1))
        });
    }
}

/// Every tile whose square reaches a piece on the agent's layers or a box only
/// navigation sees.
pub fn level_tiles(level: NavLevel<'_>, agent: &NavAgent) -> Vec<[i32; 2]> {
    let mut boxes: Vec<(Vector3, Vector3)> = level
        .fixed
        .pieces()
        .iter()
        .filter(|piece| level.read_layers(agent) & (1 << piece.layer()) != 0)
        .map(thrum_sim3d::Piece::world_bounds)
        .collect();
    boxes.extend(level.nav_boxes.iter().map(|b| (b.min, b.max)));
    let Some(first) = boxes.first().copied() else {
        return Vec::new();
    };
    let (min, max) = boxes.iter().fold(first, |(lo, hi), (a, b)| {
        (
            Vector3::new(lo.x.min(a.x), lo.y.min(a.y), lo.z.min(a.z)),
            Vector3::new(hi.x.max(b.x), hi.y.max(b.y), hi.z.max(b.z)),
        )
    });
    let [x0, z0] = agent.tile_of(min.x, min.z);
    let [x1, z1] = agent.tile_of(max.x, max.z);
    (z0..=z1)
        .flat_map(|z| (x0..=x1).map(move |x| [x, z]))
        .collect()
}

/// The tiles a level's navigation can want out to `reach` in world units:
/// [`level_tiles`], every tile within `reach` of them, and the tiles one ring
/// further whose padded bounds reach a primitive, in grid order. A level
/// built on demand wants tiles round its points of interest, which may lie
/// past its ground, so a cook covers its navigation radius.
pub fn level_tiles_within(level: NavLevel<'_>, agent: &NavAgent, reach: Number) -> Vec<[i32; 2]> {
    let ground = level_tiles(level, agent);
    let (Some(first), Some(last)) = (ground.first().copied(), ground.last().copied()) else {
        return ground;
    };
    let rings = (reach / agent.tile_size()).ceil().to_i32().max(0);
    let (low, high) = (first.map(|t| t - rings), last.map(|t| t + rings));
    let mut scratch = Vec::new();
    let mut out = Vec::new();
    for z in low[1] - 1..=high[1] + 1 {
        for x in low[0] - 1..=high[0] + 1 {
            let inside = (low[0]..=high[0]).contains(&x) && (low[1]..=high[1]).contains(&z);
            if inside || price(level, agent, [x, z], &mut scratch).primitives > 0 {
                out.push([x, z]);
            }
        }
    }
    out
}

/// Distance across the ground from a point of interest to a tile's square.
fn square_distance(coord: [i32; 2], size: Number, interest: &Interest) -> Number {
    let gap = |at: Number, low: Number| {
        let high = low + size;
        if at < low {
            low - at
        } else if at > high {
            at - high
        } else {
            Number::ZERO
        }
    };
    let dx = gap(interest.at.x, n(coord[0]) * size);
    let dz = gap(interest.at.z, n(coord[1]) * size);
    (dx * dx + dz * dz).sqrt()
}

/// Order key of a number: its bits order like the number, both zeros alike.
fn order_key(value: Number) -> u32 {
    let bits = if value == Number::ZERO {
        0
    } else {
        value.to_bits()
    };
    if bits & 0x8000_0000 == 0 {
        bits | 0x8000_0000
    } else {
        !bits
    }
}
