//! The ground walkers walk on: which of its tiles are made, what is made next, the crates that have
//! come to rest on it, and the ways over it.
//!
//! What the rules of a game must agree on is [`NavAuthorityState`], which is part of the world. The tiles,
//! the polygons joined across them and the trees follow from it and from the level. A world makes them again
//! from a restored image or on the first request after a rewind.

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use thrum_core::{profile::Number, sim::Executor};
use thrum_nav::{
    Ground, MadeTile, NavAgent, NavGate, NavLevel, NavSolid, NavTile, PolyRef, Spot, TileBuilder,
    TileId, Tree,
};
use thrum_sim3d::{BoundsIndex, QueryCounts, Vector3};

use crate::{
    Angle, Data, Entity, Layer, Level3d, Num, Vec3,
    data::{DataReader, DataWriter, InvalidData},
    num,
    space::Filter,
    space3d::{from_point, point},
};

/// The layers a walker walks on, every one when none is named.
pub(super) type On = [Option<Layer>; 4];

/// Up to four layers, in an order of their own, and whether that was all of them.
pub(super) fn four(layers: &crate::Layers) -> (On, bool) {
    let mut named: smallvec::SmallVec<[Layer; 4]> = layers.iter().collect();
    named.sort_unstable();
    named.dedup();
    let on: On = std::array::from_fn(|index| named.get(index).copied());
    (on, named.len() <= on.len())
}

/// The highest step a walker takes, as a move does unless told otherwise.
pub(super) const STEP: Num = num(0.3);
/// Work a tick spends on ground never made, and on ground that has changed, in the tile price.
const MAKES: u64 = 30_000;
const MENDS: u64 = 120_000;
/// Work spent on entering a scene.
const ENTERS: u64 = 4_000_000;
/// The most of it that one tick spends where a level file brings the place, which may be a whole
/// town: the pictures go on while its ground is laid, the nearest of it first.
const ARRIVES: u64 = 60_000;
/// The least a tile is priced at: its cells.
const LEAST: u64 = 6_084;
/// Ways a tick settles in all its trees.
const SETTLES: u32 = 10_000;
/// Door sets to keep between steps. Every set in the current batch stays live.
const WALLED: usize = 16;
/// The most sorts of walker a scene has.
pub(super) const SORTS: usize = 4;
/// How far from the middle of the world ground is made, in tiles.
const FAR: i32 = 1_024;

/// The numbers of the doors that are walls to somebody, in ascending order. Most have none.
pub(super) type Barred = Vec<u16>;

/// Walkers of nearly one size on the same layers, who share their ground.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sort {
    pub(super) radius: Num,
    pub(super) height: Num,
    pub(super) on: On,
    /// The same size as navigation takes it.
    agent: NavAgent,
    /// Tiles that are made, by z and then x.
    made: Arc<BTreeSet<[i32; 2]>>,
    /// The goals with a tree, each past the same doors, and how many ways each has settled.
    ways: Arc<BTreeMap<(Barred, PolyRef), u32>>,
}

/// A tile whose ground is no longer what it was made of. It answers as it was until it is mended.
#[derive(Clone, Debug, PartialEq)]
struct Changed {
    sort: u8,
    tile: [i32; 2],
    id: TileId,
    was: Arc<[u8]>,
}

/// Most bodies are a single box. A compound can still have more.
pub(super) type BoxParts = smallvec::SmallVec<[NavSolid; 1]>;

/// A box with a body, which is ground once it has lain still for a second.
#[derive(Clone, Debug, PartialEq)]
struct Box3d {
    entity: Entity,
    /// The tick it was last seen to move in.
    since: u64,
    rests: bool,
    solids: Arc<[NavSolid]>,
}

/// A door that a walker's way can lead through, whose ground is polygons of its own.
#[derive(Clone, Debug, PartialEq)]
struct Doorway {
    entity: Entity,
    number: u16,
    /// The lowest and highest corner of the ground's box.
    corners: [Vec3; 2],
}

/// The two consumers of resting solids share one list in authority order.
/// Only the top face of each box can catch a walker. Indexing the closed
/// faces also rejects unreachable tops of tall boxes in the broad phase.
struct Resting {
    solids: Vec<NavSolid>,
    tops: BoundsIndex,
    /// The last face at the greatest height, for a direct hit on stacked ground.
    highest: [Vector3; 2],
}

impl Resting {
    fn from_boxes(boxes: &[Box3d]) -> Option<Arc<Self>> {
        let solids: Vec<_> = boxes
            .iter()
            .filter(|crated| crated.rests)
            .flat_map(|crated| crated.solids.iter().copied())
            .collect();
        let mut highest: Option<[Vector3; 2]> = None;
        let mut tops = BoundsIndex::default();
        tops.build(solids.iter().map(|solid| {
            let [mut low, high] = solid.bounds();
            low.y = high.y;
            if highest.is_none_or(|[_, old]| high.y >= old.y) {
                highest = Some([low, high]);
            }
            [low, high]
        }));
        Some(Arc::new(Self {
            solids,
            tops,
            highest: highest?,
        }))
    }
}

/// What stands on the level without being part of it.
struct Stands {
    resting: Option<Arc<Resting>>,
    gates: Vec<NavGate>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct NavAuthorityState {
    sorts: Vec<Sort>,
    boxes: Arc<[Box3d]>,
    /// By entity.
    doors: Vec<Doorway>,
    /// Oldest first.
    changed: Vec<Changed>,
    /// Work saved up for tiles never made, and for changed ones.
    saved: [u64; 2],
    /// Work spent on entering the scene, until the first step has run.
    entered: Option<u64>,
    /// Where each player's character was, to know how fast it goes.
    players: Vec<(Entity, Vec3)>,
}

/// What follows from the memory and the level, for one sort.
#[derive(Clone)]
struct Derived {
    ground: Arc<Ground>,
    /// The same ground as those have it to whom some doors are walls.
    walled: BTreeMap<Barred, Arc<Ground>>,
    trees: BTreeMap<(Barred, PolyRef), Arc<Tree>>,
    /// The tiles ground is made for, and how many of them are not made.
    cover: Option<(Arc<Cover>, usize)>,
}

impl Derived {
    /// Share a single partition among all goals with these doors shut. A
    /// door whose tiles are not made yet cannot change the open ground.
    fn prepare(&mut self, barred: &Barred) {
        if barred.is_empty() || self.walled.contains_key(barred) {
            return;
        }
        let ground = self
            .ground
            .walled(barred)
            .map_or_else(|| Arc::clone(&self.ground), Arc::new);
        self.walled.insert(barred.clone(), ground);
    }

    fn prepare_goals(&mut self, sort: &Sort) {
        for (barred, _) in sort.ways.keys() {
            self.prepare(barred);
        }
    }

    fn prepared(&self, barred: &Barred) -> Option<&Ground> {
        if barred.is_empty() {
            Some(&self.ground)
        } else {
            self.walled.get(barred).map(Arc::as_ref)
        }
    }
}

/// The ground under a scene's walkers: the step's own world state.
/// ```
/// fn kept(ground: &thrum::walkers3d::WalkersGround3d) -> bool {
///     *ground == thrum::walkers3d::WalkersGround3d::default()
/// }
/// ```
#[doc(hidden)]
/// A snapshot refers only to the inputs and progress of deterministic work.
/// The lease identifies one return to one world, even if the inputs did
/// not change. It never travels on the wire or enters equality.
#[derive(Clone, Default)]
pub struct WalkersGround3d {
    memory: Arc<NavAuthorityState>,
    lease: Arc<()>,
}

#[derive(Default)]
pub(crate) struct GroundWork {
    memory: Arc<NavAuthorityState>,
    derived: Vec<Option<Derived>>,
    resting: Option<Arc<Resting>>,
    kept: Kept,
}

/// Only the world owns the indexes. A weak reference to the exact source
/// rejects a cache from a different branch even at the same tick.
#[derive(Default)]
struct Cached {
    previous: std::sync::Weak<()>,
    derived: Vec<Option<Derived>>,
    resting: Option<Arc<Resting>>,
    kept: Kept,
}

impl Cached {
    fn matches(&self, source: &WalkersGround3d) -> bool {
        self.previous.as_ptr() == Arc::as_ptr(&source.lease)
    }
}

/// One reusable cache in a world. A loan moves out of the cell before the
/// scheduled rule runs. No lock is held over callbacks or crew work.
#[derive(Default)]
pub(crate) struct NavCache(Mutex<Cached>);

impl NavCache {
    fn slot(&self) -> std::sync::MutexGuard<'_, Cached> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn take(&self, source: &WalkersGround3d) -> GroundWork {
        let mut slot = std::mem::take(&mut *self.slot());
        if !slot.matches(source) {
            slot.derived.clear();
            slot.resting = Resting::from_boxes(&source.memory.boxes);
        }
        GroundWork {
            memory: Arc::clone(&source.memory),
            derived: slot.derived,
            resting: slot.resting,
            kept: slot.kept,
        }
    }

    pub(crate) fn finish(&self, work: GroundWork) -> WalkersGround3d {
        let GroundWork {
            memory,
            mut derived,
            resting,
            kept,
        } = work;
        // Only now are growth, steering and hearing finished with the batch.
        for sort in derived.iter_mut().flatten() {
            while sort.walled.len() > WALLED {
                sort.walled.pop_last();
            }
        }
        let lease = Arc::new(());
        *self.slot() = Cached {
            previous: Arc::downgrade(&lease),
            derived,
            resting,
            kept,
        };
        WalkersGround3d { memory, lease }
    }

    /// The tools can inspect a frozen world without advancing a repair,
    /// lending the worker a live cache or replacing another world's tiles.
    pub(crate) fn snapshot(&self, source: &WalkersGround3d, level: &Level3d<'_>) -> GroundWork {
        let cached = {
            let slot = self.slot();
            slot.matches(source)
                .then(|| (slot.derived.clone(), slot.resting.clone()))
        };
        let (derived, resting) =
            cached.unwrap_or_else(|| (Vec::new(), Resting::from_boxes(&source.memory.boxes)));
        let mut view = GroundWork {
            memory: Arc::clone(&source.memory),
            derived,
            resting,
            kept: Kept::default(),
        };
        view.ready(level, None);
        // The live cache can have kept a tree but evicted its partition.
        for (sort, derived) in view.memory.sorts.iter().zip(&mut view.derived) {
            if let Some(derived) = derived {
                derived.prepare_goals(sort);
            }
        }
        view
    }

    pub(crate) fn take_over(&self, tiles: Vec<Vec<u8>>) {
        let mut slot = self.slot();
        let mut left = KEEPS;
        for tile in tiles {
            let Some(rest) = left.checked_sub(tile.len()) else {
                break;
            };
            let Some(id) = tile.get(8..24) else { continue };
            let half = |part: &[u8]| u64::from_le_bytes(part.try_into().expect("eight bytes"));
            slot.kept
                .stored
                .insert(TileId([half(&id[..8]), half(&id[8..])]), tile);
            left = rest;
        }
    }
}

impl GroundWork {
    /// Borrowing a snapshot is free of authority copies. The first edit
    /// detaches it, still sharing the box list, tile sets and settled ways.
    fn edit(&mut self) -> &mut NavAuthorityState {
        Arc::make_mut(&mut self.memory)
    }
}

impl std::fmt::Debug for WalkersGround3d {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.memory.fmt(f)
    }
}

impl PartialEq for WalkersGround3d {
    fn eq(&self, other: &Self) -> bool {
        self.memory == other.memory
    }
}

impl crate::Resource for WalkersGround3d {}

/// The tiles that ground is made for: those a solid piece reaches, and round them on endless
/// ground.
struct Cover {
    low: [i32; 2],
    size: [i32; 2],
    bits: Vec<u64>,
    /// Whether the scene's own ground is walked on, which is made wherever somebody is.
    endless: bool,
}

impl Cover {
    fn new(level: &Level3d<'_>, agent: &NavAgent, on: &Filter) -> Self {
        let (endless, pieces) = level.stands(on);
        let rects: Vec<[[i32; 2]; 2]> = pieces
            .map(|[min, max]| {
                let margin = i32::from(endless);
                let near = |axis: i32| axis.clamp(-FAR, FAR);
                let low = agent.tile_of(min.x, min.z).map(|axis| near(axis - margin));
                let high = agent.tile_of(max.x, max.z).map(|axis| near(axis + margin));
                [low, high]
            })
            .collect();
        let mut cover = Self {
            low: [0; 2],
            size: [0; 2],
            bits: Vec::new(),
            endless,
        };
        let Some(&first) = rects.first() else {
            return cover;
        };
        let [low, high] = rects.iter().fold(first, |[low, high], [a, b]| {
            [
                [low[0].min(a[0]), low[1].min(a[1])],
                [high[0].max(b[0]), high[1].max(b[1])],
            ]
        });
        cover.low = low;
        cover.size = [0, 1].map(|axis| high[axis] - low[axis] + 1);
        let tiles = cover.size.map(i32::unsigned_abs);
        cover.bits = vec![0; (tiles[0] as usize * tiles[1] as usize).div_ceil(64)];
        for [low, high] in rects {
            for z in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    if let Some(index) = cover.index([x, z]) {
                        cover.bits[index / 64] |= 1 << (index % 64);
                    }
                }
            }
        }
        cover
    }

    fn index(&self, tile: [i32; 2]) -> Option<usize> {
        let [x, z] = [0, 1].map(|axis| tile[axis] - self.low[axis]);
        let inside = (0..self.size[0]).contains(&x) && (0..self.size[1]).contains(&z);
        inside
            .then_some(z * self.size[0] + x)
            .and_then(|index| usize::try_from(index).ok())
    }

    fn has(&self, tile: [i32; 2]) -> bool {
        self.index(tile)
            .is_some_and(|index| self.bits[index / 64] & (1 << (index % 64)) != 0)
    }

    fn count(&self) -> usize {
        self.bits
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// The tiles still to be made that are nearest any of these, with how many tiles off they are.
    fn nearest(
        &self,
        seeds: &[[i32; 2]],
        made: &BTreeSet<[i32; 2]>,
        most: usize,
    ) -> Vec<(u32, [i32; 2])> {
        let mut found = Vec::new();
        if self.bits.is_empty() {
            return found;
        }
        let mut seen = vec![0_u64; self.bits.len()];
        let mut queue: Vec<(u32, [i32; 2])> = Vec::new();
        let mut visit = |queue: &mut Vec<(u32, [i32; 2])>, ring: u32, tile: [i32; 2]| {
            if let Some(index) = self.index(tile)
                && seen[index / 64] & (1 << (index % 64)) == 0
            {
                seen[index / 64] |= 1 << (index % 64);
                queue.push((ring, tile));
            }
        };
        let middle = [0, 1].map(|axis| self.low[axis] + self.size[axis] / 2);
        let middle = [middle];
        for &seed in if seeds.is_empty() { &middle } else { seeds } {
            let inside = [0, 1].map(|axis| {
                let last = self.low[axis] + self.size[axis] - 1;
                seed[axis].clamp(self.low[axis], last)
            });
            visit(&mut queue, 0, inside);
        }
        let mut next = 0;
        while let Some(&(ring, tile)) = queue.get(next) {
            next += 1;
            if self.has(tile) && !made.contains(&turned(tile)) {
                found.push((ring, tile));
                if found.len() == most {
                    break;
                }
            }
            for z in -1..=1 {
                for x in -1..=1 {
                    visit(&mut queue, ring + 1, [tile[0] + x, tile[1] + z]);
                }
            }
        }
        found
    }
}

/// A tile by z and then x, as made tiles are kept.
fn turned([x, z]: [i32; 2]) -> [i32; 2] {
    [z, x]
}

/// Somewhere ground is wanted: a tile and those round it, and all along a line to where a way ends.
#[derive(Clone, Copy)]
pub(super) struct Wanted {
    pub(super) sort: usize,
    pub(super) at: Vec3,
    pub(super) to: Option<Vec3>,
}

impl Wanted {
    /// The tiles to make for it where the scene's own ground goes on for ever, each with how far
    /// along it is wanted.
    fn tiles(&self, agent: &NavAgent) -> impl Iterator<Item = (u32, [i32; 2])> {
        let tile = |at: Vec3| {
            let tile = agent.tile_of(at.x.0, at.z.0);
            tile.map(|axis| axis.clamp(1 - FAR, FAR - 1))
        };
        let from = tile(self.at);
        let to = self.to.map_or(from, tile);
        let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs());
        (0..=steps).flat_map(move |step| {
            let along = [0, 1].map(|axis| {
                let gone = (to[axis] - from[axis]) * step * 2 + steps;
                from[axis] + gone.div_euclid(steps.max(1) * 2)
            });
            (-1..=1).flat_map(move |z| {
                (-1..=1).map(move |x| {
                    let ring = u32::try_from(step.max(i32::abs(x)).max(i32::abs(z)));
                    (ring.unwrap_or(0), [along[0] + x, along[1] + z])
                })
            })
        })
    }
}

pub(super) fn filter(on: &On) -> Filter {
    let mut named = on.iter().flatten();
    let layers = named
        .next()
        .map(|&first| named.fold(crate::Layers::of(first), |layers, &next| layers.with(next)));
    Filter {
        layers,
        except: None,
    }
}

impl Sort {
    fn has(&self, tile: [i32; 2]) -> bool {
        self.made.contains(&turned(tile))
    }
}

pub(super) fn agent(radius: Num, height: Num) -> Option<NavAgent> {
    let slope = crate::space3d::walkable(Angle::degrees(45));
    NavAgent::new(radius.0, height.0, STEP.0, slope.0, u64::MAX).ok()
}

/// What a tile is made of: the level's pieces on a sort's layers, the crates at rest and the doors.
struct Land<'a> {
    level: NavLevel<'a>,
}

impl<'a> Land<'a> {
    fn new(level: &Level3d<'a>, on: &On, stands: &'a Stands) -> Self {
        let (fixed, mask) = level.fixed(&filter(on));
        let level = NavLevel::new(fixed).on(mask);
        let solids = stands
            .resting
            .as_ref()
            .map_or(&[][..], |at| at.solids.as_slice());
        Self {
            level: level.with_solids(solids).with_gates(&stands.gates),
        }
    }

    fn price(&self, agent: &NavAgent, tile: [i32; 2]) -> (u64, TileId) {
        let price = thrum_nav::tile_price(self.level, agent, tile);
        (price.cost, price.identity)
    }
}

/// Tiles made before, by what they are made of, for a scene entered again, a world read back and
/// code reloaded.
#[derive(Default)]
struct Kept {
    builders: Vec<TileBuilder>,
    tiles: BTreeMap<TileId, (u64, MadeTile)>,
    /// Tiles handed over by other code of the same game, not yet read.
    stored: BTreeMap<TileId, Vec<u8>>,
    clock: u64,
    bytes: usize,
}

const KEEPS: usize = 16 << 20;

fn size(tile: &NavTile) -> usize {
    // The tile, its corners in the world, its polygons' bounds and its sides.
    256 + tile.vertices.len() * 24 + tile.polygons.len() * 96
}

impl Kept {
    fn get(&mut self, agent: &NavAgent, tile: [i32; 2], id: TileId) -> Option<MadeTile> {
        self.clock += 1;
        if let Some((used, made)) = self.tiles.get_mut(&id) {
            *used = self.clock;
            return Some(made.clone());
        }
        let stored = self.stored.remove(&id)?;
        let made = MadeTile::new(agent, NavTile::from_stored(agent, tile, id, &stored).ok()?);
        self.put(id, &made);
        Some(made)
    }

    fn put(&mut self, id: TileId, made: &MadeTile) {
        self.clock += 1;
        if self.tiles.insert(id, (self.clock, made.clone())).is_none() {
            self.bytes += size(made.tile());
        }
        if self.bytes > KEEPS {
            let mut used: Vec<u64> = self.tiles.values().map(|(used, _)| *used).collect();
            let half = used.len() / 2;
            let (_, &mut middle, _) = used.select_nth_unstable(half);
            self.tiles.retain(|_, (used, _)| *used >= middle);
            self.bytes = self.tiles.values().map(|(_, made)| size(made.tile())).sum();
        }
    }
}

struct Job {
    tile: [i32; 2],
    id: TileId,
    made: Option<MadeTile>,
}

/// Take tiles from those made before, and make the others on every core there is.
fn make(
    kept: &mut Kept,
    land: &Land<'_>,
    agent: &NavAgent,
    tiles: impl IntoIterator<Item = ([i32; 2], TileId)>,
    executor: Option<Executor>,
) -> Vec<MadeTile> {
    let mut jobs: Vec<Job> = tiles
        .into_iter()
        .map(|(tile, id)| Job {
            tile,
            id,
            made: kept.get(agent, tile, id),
        })
        .collect();
    if jobs.iter().any(|job| job.made.is_none()) {
        // The builder owns reusable voxel scratch. Work is divided into
        // disjoint ranges, and installation always follows input order.
        let chunk = jobs.len().div_ceil(16);
        let count = jobs.len().div_ceil(chunk);
        if kept.builders.len() < count {
            kept.builders.resize_with(count, TileBuilder::default);
        }
        let mut batches: Vec<_> = jobs.chunks_mut(chunk).zip(&mut kept.builders).collect();
        executor
            .unwrap_or_else(Executor::serial)
            .for_each_mut(&mut batches, |(slice, builder)| {
                for job in slice.iter_mut().filter(|job| job.made.is_none()) {
                    let tile = builder.build(land.level, agent, job.tile);
                    job.made = Some(MadeTile::new(agent, tile));
                }
            });
    }
    jobs.into_iter()
        .filter_map(|job| {
            let made = job.made?;
            kept.put(job.id, &made);
            Some(made)
        })
        .collect()
}

/// The tiles a box across the ground can change, for an agent.
fn reached(agent: &NavAgent, [min, max]: [Vector3; 2]) -> [[i32; 2]; 2] {
    let margin = agent.radius + agent.cell_size() * Number::from_i32(thrum_nav::BORDER_CELLS + 1);
    [
        agent.tile_of(min.x - margin, min.z - margin),
        agent.tile_of(max.x + margin, max.z + margin),
    ]
}

impl GroundWork {
    fn stands(&self) -> Stands {
        let half = Number::literal(0.5);
        let gate = |door: &Doorway| {
            let [low, high] = door.corners.map(point);
            NavGate {
                id: door.number,
                center: (low + high) * half,
                size: high - low,
                kind: 0,
                lock: 0,
                open: true,
            }
        };
        Stands {
            resting: self.resting.clone(),
            gates: self.memory.doors.iter().map(gate).collect(),
        }
    }

    /// The doors keep the same entity order as the boxes given to settle_doors.
    pub(super) fn door_numbers(&self) -> impl Iterator<Item = u16> + '_ {
        self.memory.doors.iter().map(|door| door.number)
    }

    /// The ground with all its doors open and with those walled up that are shut, by which it is known
    /// who is shut off from whom. Nothing when no door is.
    pub(super) fn rooms(&mut self, shut: Barred, noises: usize) -> Option<Rooms<'_>> {
        if shut.is_empty() || self.memory.sorts.is_empty() {
            return None;
        }
        let derived = self.derived_mut(0);
        derived.prepare(&shut);
        Some(Rooms {
            joined: &derived.ground,
            parted: derived.walled.get(&shut)?,
            shut,
            noises: (0..noises).map(|_| OnceCell::new()).collect(),
        })
    }

    /// The numbers of these doors, in ascending order.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(super) fn numbers(&self, doors: &[Entity]) -> Barred {
        let known = &self.memory.doors;
        let number = |entity: &Entity| {
            let index = known
                .binary_search_by_key(entity, |door| door.entity)
                .ok()?;
            Some(known[index].number)
        };
        let mut numbers: Barred = doors.iter().filter_map(number).collect();
        numbers.sort_unstable();
        numbers
    }

    /// Give the ground of each doorway polygons of its own. `doors` are the boxes across them, by entity.
    pub(super) fn settle_doors(&mut self, level: &Level3d<'_>, doors: &[(Entity, [Vec3; 2])]) {
        let known = &self.memory.doors;
        let same = known.len() == doors.len()
            && known
                .iter()
                .zip(doors)
                .all(|(door, new)| (door.entity, door.corners) == *new);
        if same {
            return;
        }
        let before = self.stands();
        // New doors take the lowest free numbers. Even a door disappearing
        // now keeps its number until the next transition. Only sort these
        // numbers when somebody needs one, then walk both lists once.
        let mut reserved = None;
        let mut available = (1..u16::MAX).filter(|number| {
            let taken = reserved.get_or_insert_with(|| {
                let mut held: Vec<_> = known.iter().map(|door| door.number).collect();
                held.sort_unstable();
                held.into_iter().peekable()
            });
            while taken.next_if(|held| held < number).is_some() {}
            taken.peek() != Some(number)
        });
        let mut old = known.iter().peekable();
        let mut next = Vec::with_capacity(doors.len());
        let mut places = Vec::new();
        for &(entity, corners) in doors {
            while let Some(gone) = old.next_if(|door| door.entity < entity) {
                places.push(gone.corners.map(point));
            }
            let was = old.next_if(|door| door.entity == entity);
            if was.is_none_or(|was| was.corners != corners) {
                places.push(corners.map(point));
                places.extend(was.map(|was| was.corners.map(point)));
            }
            let number = was.map_or_else(|| available.next().unwrap_or(1), |door| door.number);
            next.push(Doorway {
                entity,
                number,
                corners,
            });
        }
        places.extend(old.map(|door| door.corners.map(point)));
        self.edit().doors = next;
        let after = self.stands();
        self.note((level, &before), (level, &after), &places);
    }

    /// Whether a box has lain still long enough to be ground.
    pub(super) fn rests(&self, entity: Entity) -> bool {
        self.memory
            .boxes
            .binary_search_by_key(&entity, |crated| crated.entity)
            .is_ok_and(|index| self.memory.boxes[index].rests)
    }

    /// The highest reachable face under the walker. Earlier code reduced
    /// in input order and kept the last equal height, including signed zero.
    pub(super) fn highest_top(
        &self,
        at: Vec3,
        bottom: Num,
        top: Num,
    ) -> (Option<Num>, QueryCounts) {
        let Some(resting) = &self.resting else {
            return (None, QueryCounts::default());
        };
        let [lo, hi] = resting.highest;
        if bottom.0 <= hi.y
            && hi.y <= top.0
            && lo.x <= at.x.0
            && at.x.0 <= hi.x
            && lo.z <= at.z.0
            && at.z.0 <= hi.z
        {
            return (
                Some(Num(hi.y)),
                QueryCounts {
                    boxes_examined: 0,
                    pair_tests: 1,
                },
            );
        }
        let low = Vector3::new(at.x.0, bottom.0, at.z.0);
        let high = Vector3::new(at.x.0, top.0, at.z.0);
        let mut best: Option<(usize, Number)> = None;
        let mut counts = resting.tops.visit(low, high, |index, [_, face]| {
            if best.is_none_or(|(last, y)| face.y > y || face.y == y && index > last) {
                best = Some((index, face.y));
            }
        });
        counts.pair_tests += 1;
        (best.map(|(_, y)| Num(y)), counts)
    }

    pub(super) fn sort(&self, index: usize) -> &Sort {
        &self.memory.sorts[index]
    }

    pub(super) fn sorts(&self) -> usize {
        self.memory.sorts.len()
    }

    /// The sort of walkers of nearly this size on these layers.
    pub(super) fn known(&self, radius: Num, height: Num, on: &On) -> Option<usize> {
        let near = |a: Num, b: Num| (a - b).abs() <= a.max(b) / 10;
        self.memory.sorts.iter().position(|sort| {
            near(sort.radius, radius) && near(sort.height, height) && sort.on == *on
        })
    }

    /// The sort of walkers of a size and layers: one within a tenth, or a new one. None when the
    /// scene has as many as it can.
    pub(super) fn sort_of(&mut self, radius: Num, height: Num, on: &On) -> Option<usize> {
        if let Some(index) = self.known(radius, height, on) {
            return Some(index);
        }
        if self.memory.sorts.len() == SORTS {
            return None;
        }
        self.edit().sorts.push(Sort {
            radius,
            height,
            on: *on,
            agent: agent(radius, height)?,
            made: Arc::default(),
            ways: Arc::default(),
        });
        self.derived.push(None);
        Some(self.memory.sorts.len() - 1)
    }

    /// Have every made tile, as a world read back has not until somebody asks.
    pub(super) fn ready(&mut self, level: &Level3d<'_>, executor: Option<Executor>) {
        self.derived.resize_with(self.memory.sorts.len(), || None);
        if self.derived.iter().all(Option::is_some) {
            return;
        }
        self.rebuild(level, &self.stands(), executor);
    }

    fn rebuild(&mut self, level: &Level3d<'_>, stands: &Stands, executor: Option<Executor>) {
        self.derived.resize_with(self.memory.sorts.len(), || None);
        for index in 0..self.memory.sorts.len() {
            if self.derived[index].is_some() {
                continue;
            }
            let sort = &self.memory.sorts[index];
            let agent = sort.agent;
            let land = Land::new(level, &sort.on, stands);
            let was = |tile: [i32; 2]| {
                let mut changed = self.memory.changed.iter();
                changed.find(|it| usize::from(it.sort) == index && it.tile == tile)
            };
            let tiles = sort.made.iter().copied().map(turned);
            let mut made = make(
                &mut self.kept,
                &land,
                &agent,
                tiles
                    .filter(|&tile| was(tile).is_none())
                    .map(|tile| (tile, land.price(&agent, tile).1)),
                executor,
            );
            made.extend(
                (self.memory.changed.iter())
                    .filter(|it| usize::from(it.sort) == index)
                    .map(|it| {
                        MadeTile::new(
                            &agent,
                            NavTile::from_bytes(it.tile, &it.was).expect("a validated prior tile"),
                        )
                    }),
            );
            let mut ground = Ground::new(agent);
            ground.put(&made);
            let mut derived = Derived {
                ground: Arc::new(ground),
                walled: BTreeMap::new(),
                trees: BTreeMap::new(),
                cover: None,
            };
            derived.prepare_goals(sort);
            let mut trees: Vec<_> = sort.ways.keys().map(|way| (way.clone(), None)).collect();
            let regrow = |(way, tree): &mut ((Barred, PolyRef), Option<Arc<Tree>>)| {
                let ground = derived.prepared(&way.0).expect("prepared for each goal");
                *tree = Some(Arc::new(regrown(ground, way.1, sort.ways.get(way))));
            };
            executor
                .unwrap_or_else(Executor::serial)
                .for_each_mut(&mut trees, regrow);
            derived.trees = trees
                .into_iter()
                .map(|(key, tree)| (key, tree.expect("regrown")))
                .collect();
            self.derived[index] = Some(derived);
        }
    }

    /// The ground of a sort, once [`Self::ready`] has run.
    pub(super) fn ground(&self, sort: usize) -> &Ground {
        &self.derived(sort).ground
    }

    /// The ground of a sort for those to whom some doors are walls.
    pub(super) fn walled(&mut self, sort: usize, barred: &Barred) -> &Ground {
        let derived = self.derived_mut(sort);
        derived.prepare(barred);
        derived.prepared(barred).expect("just prepared")
    }

    /// The made ground of every sort, for a picture. A sort's ground lies over that of the one before.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(crate) fn shown(&self) -> thrum_nav::OverlayGeometry {
        let mut all = thrum_nav::OverlayGeometry::default();
        for (sort, derived) in self.memory.sorts.iter().zip(&self.derived) {
            let Some(derived) = derived else { continue };
            let one = derived
                .ground
                .overlay(sort.made.iter().copied().map(turned));
            all.polygons.extend(one.polygons);
            all.portals.extend(one.portals);
        }
        all
    }

    /// The way somebody has in mind, from where he stands on, for a picture.
    #[cfg(all(feature = "dev", thrum_play))]
    pub(crate) fn way_from(
        &self,
        (radius, height): (Num, Num),
        on: &On,
        at: Vec3,
        goal: Vec3,
        barred: &Barred,
    ) -> Option<Vec<Vector3>> {
        let sort = self.known(radius, height, on)?;
        let derived = self.derived[sort].as_ref()?;
        let near = [radius.0, (STEP + num(0.1)).0];
        let ground = derived.prepared(barred)?;
        let from = ground.nearest(point(at), near, |_| true)?;
        let island = ground.island(from.poly);
        let goal = ground.toward(point(goal), |run| Some(run) == island)?;
        let tree = derived.trees.get(&(barred.clone(), goal.poly))?;
        tree.corners(ground, from, goal.at)
    }

    /// The way from a spot to a goal as it would be if every door stood open, where there is one then.
    pub(super) fn way_if_open(&self, sort: usize, from: Spot, goal: Vec3) -> Option<Vec<Vector3>> {
        let ground = self.ground(sort);
        let to = ground.toward(point(goal), |_| true)?;
        let near = from_point(to.at).distance(goal) <= 2;
        if !near || ground.island(to.poly) != ground.island(from.poly) {
            return None;
        }
        let mut tree = Tree::new(ground, to.poly);
        while !tree.has(from.poly) && tree.grow(ground) {}
        tree.corners(ground, from, to.at)
    }

    fn derived(&self, sort: usize) -> &Derived {
        self.derived[sort].as_ref().expect("the ground is ready")
    }

    fn derived_mut(&mut self, sort: usize) -> &mut Derived {
        self.derived[sort].as_mut().expect("the ground is ready")
    }

    fn cover(&mut self, sort: usize, level: &Level3d<'_>) -> Arc<Cover> {
        if let Some((cover, _)) = &self.derived(sort).cover {
            return Arc::clone(cover);
        }
        let which = &self.memory.sorts[sort];
        let cover = Arc::new(Cover::new(level, &which.agent, &filter(&which.on)));
        let made = which.made.iter().filter(|&&tile| cover.has(turned(tile)));
        let left = cover.count() - made.count();
        self.derived_mut(sort).cover = Some((Arc::clone(&cover), left));
        cover
    }

    /// How many of the tiles that level pieces reach are still to be made.
    fn left(&mut self, sort: usize, level: &Level3d<'_>) -> usize {
        self.cover(sort, level);
        self.derived(sort)
            .cover
            .as_ref()
            .map_or(0, |(_, left)| *left)
    }

    /// Whether ground is still to be made at a place, or anywhere that a level piece reaches when
    /// there is none.
    pub(super) fn awaited(&mut self, sort: usize, level: &Level3d<'_>, at: Option<Vec3>) -> bool {
        let Some(at) = at else {
            return self.left(sort, level) > 0;
        };
        let cover = self.cover(sort, level);
        let which = &self.memory.sorts[sort];
        let tile = which.agent.tile_of(at.x.0, at.z.0);
        let near = tile.iter().all(|axis| axis.abs() < FAR);
        !which.has(tile) && (cover.endless && near || cover.has(tile))
    }

    /// Whether a place is near enough to the middle of the world for ground to be made on the way there.
    pub(super) fn in_reach(&self, sort: usize, at: Vec3) -> bool {
        let tile = self.memory.sorts[sort].agent.tile_of(at.x.0, at.z.0);
        tile.iter().all(|axis| axis.abs() < FAR)
    }

    /// Whether the ground under a place is made.
    pub(super) fn made_at(&self, sort: usize, at: Vec3) -> bool {
        let agent = &self.memory.sorts[sort].agent;
        let tile = agent.tile_of(at.x.0, at.z.0);
        self.derived(sort).ground.tile(tile).is_some()
    }

    /// Whether some of the ground somebody wants on his way is still to be made.
    pub(super) fn lacks(&self, want: &Wanted) -> bool {
        let agent = &self.memory.sorts[want.sort].agent;
        let Derived { ground, cover, .. } = self.derived(want.sort);
        cover.as_ref().is_some_and(|(cover, _)| cover.endless)
            && (want.tiles(agent)).any(|(_, tile)| ground.tile(tile).is_none())
    }

    /// Note what an edit of the level, or a crate that moved, does to the made tiles.
    fn note(
        &mut self,
        before: (&Level3d<'_>, &Stands),
        after: (&Level3d<'_>, &Stands),
        places: &[[Vector3; 2]],
    ) {
        if places.is_empty() {
            return;
        }
        // The resource may just have been decoded. Rebuild the old
        // polygons from the old obstacles, even if the caller has already
        // recorded the new gates or boxes in memory.
        self.rebuild(before.0, before.1, None);
        let Self {
            memory,
            derived,
            kept: _,
            resting: _,
        } = self;
        let memory = Arc::make_mut(memory);
        for (index, sort) in memory.sorts.iter().enumerate() {
            let derived = derived[index].as_ref().expect("the ground is ready");
            let agent = sort.agent;
            let [was, is] =
                [before, after].map(|(level, stands)| Land::new(level, &sort.on, stands));
            let mut tiles = BTreeSet::new();
            for &place in places {
                let [low, high] = reached(&agent, place);
                for &[z, x] in sort.made.range([low[1], i32::MIN]..=[high[1], i32::MAX]) {
                    if (low[0]..=high[0]).contains(&x) {
                        tiles.insert([x, z]);
                    }
                }
            }
            for tile in tiles {
                let id = is.price(&agent, tile).1;
                let known = memory
                    .changed
                    .iter()
                    .position(|it| usize::from(it.sort) == index && it.tile == tile);
                if let Some(known) = known {
                    if memory.changed[known].id == id {
                        memory.changed.remove(known);
                    }
                    continue;
                }
                let before = was.price(&agent, tile).1;
                if before != id
                    && let Some(was) = derived.ground.tile(tile)
                {
                    memory.changed.push(Changed {
                        sort: u8::try_from(index).unwrap_or(0),
                        tile,
                        id: before,
                        was: was.to_bytes().into(),
                    });
                }
            }
        }
    }

    /// Take in an edit of the level the moment it stands, so that the tiles that wait are known
    /// in a world image taken before the next step.
    pub(crate) fn level_changed(&mut self, before: &Level3d<'_>, after: &Level3d<'_>) {
        let places = before.changed_places(after);
        if places.is_empty() {
            return;
        }
        let stands = self.stands();
        self.note((before, &stands), (after, &stands), &places);
        for derived in self.derived.iter_mut().flatten() {
            derived.cover = None;
        }
    }

    /// See which boxes lie still. The input and the record are both in
    /// entity order. Leave all the shared geometry alone on a quiet tick.
    pub(super) fn settle_boxes(
        &mut self,
        level: &Level3d<'_>,
        tick: crate::Tick,
        boxes: &[(Entity, BoxParts)],
    ) {
        let rests_after = crate::seconds(1).ticks(tick.rate);
        let now = tick.number().0;
        let settles =
            |crated: &Box3d| !crated.rests && now.saturating_sub(crated.since) >= rests_after;
        let known = &self.memory.boxes;
        if known.len() == boxes.len()
            && known.iter().zip(boxes).all(|(was, (entity, solids))| {
                was.entity == *entity && !settles(was) && still(&was.solids, solids)
            })
        {
            return;
        }

        let mut places = Vec::new();
        let mut old = known.iter().peekable();
        let mut leave = |crated: &Box3d| {
            if crated.rests {
                places.extend(crated.solids.iter().map(NavSolid::bounds));
            }
        };
        let mut next = Vec::with_capacity(boxes.len());
        let mut arrived = Vec::new();
        for (entity, solids) in boxes {
            while let Some(gone) = old.next_if(|crated| crated.entity < *entity) {
                leave(gone);
            }
            let known = old.next_if(|crated| crated.entity == *entity);
            let mut crated = match known {
                Some(crated) if still(&crated.solids, solids) => crated.clone(),
                known => {
                    if let Some(moved) = known {
                        leave(moved);
                    }
                    Box3d {
                        entity: *entity,
                        since: now,
                        rests: false,
                        solids: Arc::from(solids.as_slice()),
                    }
                }
            };
            if settles(&crated) {
                crated.rests = true;
                arrived.extend(crated.solids.iter().map(NavSolid::bounds));
            }
            next.push(crated);
        }
        old.for_each(&mut leave);
        places.extend(arrived);
        self.edit().boxes = next.into();
        if !places.is_empty() {
            let before = self.stands();
            self.resting = Resting::from_boxes(&self.memory.boxes);
            let after = self.stands();
            self.note((level, &before), (level, &after), &places);
        }
    }

    /// Mend what has changed and make more ground, nearest those who want it, for the work a tick
    /// may spend. Returns whether some was wanted that was not made yet.
    pub(super) fn advance(
        &mut self,
        level: &Level3d<'_>,
        wanted: &[Wanted],
        executor: Executor,
    ) -> bool {
        self.ready(level, Some(executor));
        let stands = self.stands();
        self.mend(level, &stands, executor);
        let entering = self.memory.entered.is_none_or(|spent| spent != u64::MAX);
        let mut entered = false;
        if entering {
            let spent = self.memory.entered.unwrap_or(0);
            let left = ENTERS.saturating_sub(spent);
            let now = if level.has_file() { ARRIVES } else { ENTERS };
            entered = now >= left;
            self.edit().entered = Some(if entered { u64::MAX } else { spent + now });
            self.edit().saved[0] += left.min(now);
        }
        let marks: Vec<Vec3> = if entering {
            level.all_marks()
        } else {
            Vec::new()
        };
        let mut open = Vec::new();
        for sort in 0..self.memory.sorts.len() {
            open.extend(self.open(level, sort, wanted, &marks, self.memory.saved[0] + MAKES));
        }
        if open.is_empty() {
            if self.memory.saved[0] != 0 {
                self.edit().saved[0] = 0;
            }
            return false;
        }
        if !entering {
            self.edit().saved[0] += MAKES;
        }
        open.sort_by_key(|&(ring, sort, _)| (ring, sort));
        self.pay(level, &stands, open, Some(executor));
        if entered {
            self.edit().saved[0] = 0;
        }
        true
    }

    /// Tiles of a sort still to be made, the nearest first.
    fn open(
        &mut self,
        level: &Level3d<'_>,
        sort: usize,
        wanted: &[Wanted],
        marks: &[Vec3],
        budget: u64,
    ) -> Vec<(u32, usize, [i32; 2])> {
        let left = self.left(sort, level);
        let cover = self.cover(sort, level);
        let which = &self.memory.sorts[sort];
        let agent = which.agent;
        let ground = &self.derived(sort).ground;
        let tile = |at: Vec3| agent.tile_of(at.x.0, at.z.0);
        let mut found: Vec<(u32, [i32; 2])> = Vec::new();
        if cover.endless {
            for want in wanted.iter().filter(|want| want.sort == sort) {
                found.extend((want.tiles(&agent)).filter(|&(_, tile)| ground.tile(tile).is_none()));
            }
            found.sort_unstable();
            let mut seen = BTreeSet::new();
            found.retain(|&(_, tile)| seen.insert(tile));
        }
        if left > 0 {
            let mut seeds: Vec<[i32; 2]> = wanted
                .iter()
                .filter(|want| want.sort == sort)
                .flat_map(|want| [Some(want.at), want.to])
                .flatten()
                .chain(marks.iter().copied())
                .map(tile)
                .collect();
            seeds.sort_unstable();
            seeds.dedup();
            let most = usize::try_from(budget / LEAST + 1).unwrap_or(1);
            let near = cover.nearest(&seeds, &which.made, most);
            let known: BTreeSet<[i32; 2]> = found.iter().map(|&(_, tile)| tile).collect();
            found.extend(near.into_iter().filter(|(_, tile)| !known.contains(tile)));
        }
        found
            .into_iter()
            .map(|(ring, tile)| (ring, sort, tile))
            .collect()
    }

    /// Make tiles in the order given for as long as the work saved up lasts.
    fn pay(
        &mut self,
        level: &Level3d<'_>,
        stands: &Stands,
        open: Vec<(u32, usize, [i32; 2])>,
        executor: Option<Executor>,
    ) {
        let agents: Vec<NavAgent> = self.memory.sorts.iter().map(|sort| sort.agent).collect();
        let mut paid = vec![Vec::new(); agents.len()];
        for (_, sort, tile) in open {
            let land = Land::new(level, &self.memory.sorts[sort].on, stands);
            let (cost, id) = land.price(&agents[sort], tile);
            if cost > self.memory.saved[0] {
                break;
            }
            self.edit().saved[0] -= cost;
            paid[sort].push((tile, id));
        }
        for (sort, tiles) in paid.into_iter().enumerate() {
            self.lay(level, stands, sort, &tiles, executor);
        }
    }

    fn mend(&mut self, level: &Level3d<'_>, stands: &Stands, executor: Executor) {
        if self.memory.changed.is_empty() {
            if self.memory.saved[1] != 0 {
                self.edit().saved[1] = 0;
            }
            return;
        }
        let memory = self.edit();
        memory.saved[1] += MENDS;
        let mut paid = vec![Vec::new(); memory.sorts.len()];
        let mut count = 0;
        for changed in &memory.changed {
            let sort = usize::from(changed.sort);
            let which = &memory.sorts[sort];
            let land = Land::new(level, &which.on, stands);
            let (cost, id) = land.price(&which.agent, changed.tile);
            if cost > memory.saved[1] {
                break;
            }
            memory.saved[1] -= cost;
            paid[sort].push((changed.tile, id));
            count += 1;
        }
        memory.changed.drain(..count);
        for (sort, tiles) in paid.into_iter().enumerate() {
            self.lay(level, stands, sort, &tiles, Some(executor));
        }
    }

    /// Make tiles and put them in, and forget the ways they could change.
    fn lay(
        &mut self,
        level: &Level3d<'_>,
        stands: &Stands,
        sort: usize,
        tiles: &[([i32; 2], TileId)],
        executor: Option<Executor>,
    ) {
        if tiles.is_empty() {
            return;
        }
        let which = &self.memory.sorts[sort];
        let land = Land::new(level, &which.on, stands);
        let made = make(
            &mut self.kept,
            &land,
            &which.agent,
            tiles.iter().copied(),
            executor,
        );
        let mut touched: Vec<[i32; 2]> = tiles
            .iter()
            .flat_map(|&([x, z], _)| [[x, z], [x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]])
            .collect();
        touched.sort_unstable();
        touched.dedup();
        for way in which.ways.keys().cloned().collect::<Vec<_>>() {
            if self.tree(sort, &way.0, way.1).touches(&touched) {
                Arc::make_mut(&mut self.edit().sorts[sort].ways).remove(&way);
                self.derived_mut(sort).trees.remove(&way);
            }
        }
        let derived = self.derived[sort].as_mut().expect("the ground is ready");
        derived.walled.clear();
        Arc::make_mut(&mut derived.ground).put(&made);
        let held = Arc::make_mut(&mut Arc::make_mut(&mut self.memory).sorts[sort].made);
        for &(tile, _) in tiles {
            if held.insert(turned(tile))
                && let Some((cover, left)) = &mut derived.cover
                && cover.has(tile)
            {
                *left -= 1;
            }
        }
    }

    /// Make the ground round a place before the first step, out of what entering may spend.
    pub(super) fn ask(
        &mut self,
        level: &Level3d<'_>,
        executor: Executor,
        sort: usize,
        at: Vec3,
        within: Num,
    ) {
        self.ready(level, Some(executor));
        if self.memory.entered == Some(u64::MAX) {
            return;
        }
        let spent = self.memory.entered.unwrap_or(0);
        let stands = self.stands();
        let cover = self.cover(sort, level);
        let which = &self.memory.sorts[sort];
        let agent = which.agent;
        let middle = agent.tile_of(at.x.0, at.z.0);
        let low = agent.tile_of((at.x - within).0, (at.z - within).0);
        let high = agent.tile_of((at.x + within).0, (at.z + within).0);
        let mut open = Vec::new();
        for z in low[1].max(-FAR)..=high[1].min(FAR) {
            for x in low[0].max(-FAR)..=high[0].min(FAR) {
                let tile = [x, z];
                if !which.has(tile) && (cover.endless || cover.has(tile)) {
                    let ring = x.abs_diff(middle[0]).max(z.abs_diff(middle[1]));
                    open.push((ring, sort, tile));
                }
            }
        }
        open.sort_unstable();
        self.edit().saved[0] = ENTERS.saturating_sub(spent);
        self.pay(level, &stands, open, Some(executor));
        self.edit().entered = Some(ENTERS - self.memory.saved[0]);
        self.edit().saved[0] = 0;
    }

    /// The tree of a goal with as many ways settled as the world remembers.
    fn tree(&mut self, sort: usize, barred: &Barred, goal: PolyRef) -> &Arc<Tree> {
        let way = (barred.clone(), goal);
        let settled = self.memory.sorts[sort].ways.get(&way).copied();
        let derived = self.derived_mut(sort);
        derived.prepare(barred);
        let ground = if barred.is_empty() {
            &derived.ground
        } else {
            &derived.walled[barred]
        };
        derived
            .trees
            .entry(way)
            .or_insert_with(|| Arc::new(regrown(ground, goal, settled.as_ref())))
    }

    /// The ground that a goal's ways lead over.
    pub(super) fn under(&mut self, goal: &Leads) -> &Ground {
        self.walled(goal.sort, &goal.barred)
    }

    /// Find ways for whoever wants one, those first who have waited longest. Gives the tree of each goal
    /// and whether each one's way is known. Goals nobody asks for are forgotten.
    pub(super) fn find(&mut self, goals: &[Leads], asks: &[Ask]) -> (Vec<Arc<Tree>>, Vec<bool>) {
        let mut trees: Vec<Arc<Tree>> = goals
            .iter()
            .map(|goal| Arc::clone(self.tree(goal.sort, &goal.barred, goal.poly)))
            .collect();
        for derived in self.derived.iter_mut().flatten() {
            derived.trees.clear();
        }
        let mut left = SETTLES;
        let mut grown = BTreeMap::new();
        let known = asks
            .iter()
            .map(|ask| {
                let tree = &mut trees[ask.goal];
                if tree.has(ask.from) || left == 0 {
                    return tree.has(ask.from);
                }
                let tree = Arc::make_mut(tree);
                grown.entry(ask.goal).or_insert_with(|| tree.settled());
                tree.grow_to(self.under(&goals[ask.goal]), ask.from, &mut left)
            })
            .collect();
        // A tree that somebody finds too small is made twice as large, as growing it copies it when a
        // rewind holds it too.
        for (goal, before) in grown {
            let tree = Arc::make_mut(&mut trees[goal]);
            let ground = self.under(&goals[goal]);
            while left > 0 && tree.settled() < before * 2 && tree.grow(ground) {
                left -= 1;
            }
        }
        for (goal, tree) in goals.iter().zip(&trees) {
            let way = (goal.barred.clone(), goal.poly);
            self.derived_mut(goal.sort)
                .trees
                .insert(way, Arc::clone(tree));
        }
        // Both maps are ordered by (barred doors, goal). Keep the shared
        // progress when nobody asked for a new route or grew an old one.
        for (index, derived) in self.derived.iter().enumerate() {
            let Some(derived) = derived else { continue };
            let prior = &self.memory.sorts[index].ways;
            let progress = derived
                .trees
                .iter()
                .map(|(key, tree)| (key, tree.settled()));
            if prior.len() != progress.len()
                || !prior
                    .iter()
                    .map(|(key, settled)| (key, *settled))
                    .eq(progress.clone())
            {
                let ways = progress.map(|(key, count)| (key.clone(), count)).collect();
                Arc::make_mut(&mut self.memory).sorts[index].ways = Arc::new(ways);
            }
        }
        (trees, known)
    }

    /// How fast each player's character has gone since the last step, as its place is noted.
    pub(super) fn follow_players(
        &mut self,
        now: impl Iterator<Item = (Entity, Vec3)>,
        dt: Num,
    ) -> Vec<(Entity, Vec3, Vec3)> {
        let mut now = now.peekable();
        if self.memory.players.is_empty() && now.peek().is_none() {
            return Vec::new();
        }
        let players = &mut self.edit().players;
        let before = std::mem::take(players);
        now.map(|(entity, at)| {
            players.push((entity, at));
            let was = before.iter().find(|(who, _)| *who == entity);
            let step = was.map_or(Vec3::ZERO, |(_, was)| at - *was);
            // One who was put somewhere else has not run there.
            let step = if step.length() > 1 { Vec3::ZERO } else { step };
            (entity, at, step / dt)
        })
        .collect()
    }
}

/// Somebody who wants to know his way.
pub(super) struct Ask {
    pub(super) from: PolyRef,
    /// Which of the goals he has.
    pub(super) goal: usize,
}

/// The rooms for one step. The noises keep their order while everybody listens.
pub(super) struct Rooms<'a> {
    joined: &'a Ground,
    parted: &'a Ground,
    shut: Barred,
    noises: Vec<OnceCell<Option<HearingPlace>>>,
}

/// The polygon with the doors open, then its sides with the doors shut.
/// A doorway belongs to every room it opens into.
struct HearingPlace {
    poly: PolyRef,
    joined: Option<u32>,
    sides: OnceCell<Vec<u32>>,
}

impl Rooms<'_> {
    fn locate(&self, at: Vec3) -> Option<HearingPlace> {
        let near = [num(1.0).0, num(2.5).0];
        let poly = self.joined.nearest(point(at), near, |_| true)?.poly;
        Some(HearingPlace {
            poly,
            joined: self.joined.island(poly),
            sides: OnceCell::new(),
        })
    }

    fn sides<'a>(&self, at: &'a HearingPlace) -> &'a [u32] {
        at.sides
            .get_or_init(|| self.parted.islands_at(self.joined, at.poly, &self.shut))
    }

    /// Whether a shut door parts this listener from each noise in range.
    /// Locate the listener and each noise only on their first audible pair.
    pub(super) fn listening(&self, at: Vec3) -> impl Fn(usize, Vec3) -> bool + '_ {
        let ears = OnceCell::new();
        move |index, there| {
            let Some(listener) = ears.get_or_init(|| self.locate(at)) else {
                return false;
            };
            let Some(sound) = self.noises[index].get_or_init(|| self.locate(there)) else {
                return false;
            };
            if listener.joined != sound.joined {
                return false;
            }
            let rooms = self.sides(listener);
            !self.sides(sound).iter().any(|room| rooms.contains(room))
        }
    }
}

/// A goal's polygon, for walkers of one sort to whom the same doors are walls.
#[derive(Clone, PartialEq)]
pub(super) struct Leads {
    pub(super) sort: usize,
    pub(super) barred: Barred,
    pub(super) poly: PolyRef,
}

/// The tree of a goal with as many ways settled as it had, if it had any.
fn regrown(ground: &Ground, goal: PolyRef, settled: Option<&u32>) -> Tree {
    let mut tree = Tree::new(ground, goal);
    while settled.is_some_and(|&settled| tree.settled() < settled) && tree.grow(ground) {}
    tree
}

/// Whether a box lies where it lay, to a centimetre.
fn still(was: &[NavSolid], is: &[NavSolid]) -> bool {
    let close = |a: Vector3, b: Vector3| {
        let apart = from_point(a - b);
        apart.dot(apart) < 0.000_1
    };
    was.len() == is.len()
        && was.iter().zip(is).all(|(was, is)| {
            close(was.center, is.center)
                && (0..3).all(|edge| close(was.half_edges[edge], is.half_edges[edge]))
        })
}

impl NavAuthorityState {
    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        let Self {
            sorts,
            boxes,
            doors,
            changed,
            saved,
            entered,
            players,
        } = self;
        let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        count(sorts.len()).write(writer);
        for sort in sorts {
            sort.radius.write(writer);
            sort.height.write(writer);
            sort.on.write(writer);
            let runs = runs(&sort.made);
            count(runs.len()).write(writer);
            for run in runs {
                run.write(writer);
            }
            count(sort.ways.len()).write(writer);
            for ((barred, goal), settled) in sort.ways.iter() {
                count(barred.len()).write(writer);
                for door in barred {
                    door.write(writer);
                }
                goal.tile.write(writer);
                goal.poly.write(writer);
                settled.write(writer);
            }
        }
        count(boxes.len()).write(writer);
        for crated in boxes.iter() {
            crated.entity.write(writer);
            crated.since.write(writer);
            crated.rests.write(writer);
            count(crated.solids.len()).write(writer);
            for solid in crated.solids.iter() {
                from_point(solid.center).write(writer);
                solid.half_edges.map(from_point).write(writer);
            }
        }
        count(doors.len()).write(writer);
        for door in doors {
            door.entity.write(writer);
            door.number.write(writer);
            door.corners.write(writer);
        }
        count(changed.len()).write(writer);
        for changed in changed {
            changed.sort.write(writer);
            changed.tile.write(writer);
            changed.id.0.write(writer);
            let bytes = changed.was.as_ref();
            count(bytes.len()).write(writer);
            writer.digest.bytes(bytes);
        }
        saved.write(writer);
        entered.write(writer);
        count(players.len()).write(writer);
        for player in players {
            player.write(writer);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        fn many<T>(
            reader: &mut DataReader<'_, '_>,
            mut read: impl FnMut(&mut DataReader<'_, '_>) -> Result<T, InvalidData>,
        ) -> Result<Vec<T>, InvalidData> {
            let count = u32::read(reader)?;
            (0..count).map(|_| read(reader)).collect()
        }
        let sorts = many(reader, |reader| {
            let (radius, height) = (Num::read(reader)?, Num::read(reader)?);
            let agent = agent(radius, height).ok_or(InvalidData)?;
            let on = On::read(reader)?;
            let mut made = BTreeSet::new();
            for [z, x, length] in many(reader, <[i32; 3]>::read)? {
                let fits = |axis: i32| (-(1 << 20)..=1 << 20).contains(&axis);
                if ![z, x, length].into_iter().all(fits) {
                    return Err(InvalidData);
                }
                made.extend((x..x + length).map(|x| [z, x]));
            }
            let ways = many(reader, |reader| {
                let barred = many(reader, u16::read)?;
                let tile = <[i32; 2]>::read(reader)?;
                let poly = u16::read(reader)?;
                Ok(((barred, PolyRef { tile, poly }), u32::read(reader)?))
            })?;
            Ok(Sort {
                radius,
                height,
                on,
                agent,
                made: Arc::new(made),
                ways: Arc::new(ways.into_iter().collect()),
            })
        })?;
        if sorts.len() > SORTS {
            return Err(InvalidData);
        }
        let boxes = many(reader, |reader| {
            Ok(Box3d {
                entity: Entity::read(reader)?,
                since: u64::read(reader)?,
                rests: bool::read(reader)?,
                solids: many(reader, |reader| {
                    Ok(NavSolid {
                        center: point(Vec3::read(reader)?),
                        half_edges: <[Vec3; 3]>::read(reader)?.map(point),
                    })
                })?
                .into(),
            })
        })?;
        let doors = many(reader, |reader| {
            Ok(Doorway {
                entity: Entity::read(reader)?,
                number: u16::read(reader)?,
                corners: <[Vec3; 2]>::read(reader)?,
            })
        })?;
        let changed = many(reader, |reader| {
            let sort = u8::read(reader)?;
            let tile = <[i32; 2]>::read(reader)?;
            let id = TileId(<[u64; 2]>::read(reader)?);
            let bytes = many(reader, u8::read)?;
            NavTile::from_bytes(tile, &bytes).map_err(|_| InvalidData)?;
            if usize::from(sort) >= sorts.len() {
                return Err(InvalidData);
            }
            Ok(Changed {
                sort,
                tile,
                id,
                was: bytes.into(),
            })
        })?;
        Ok(Self {
            sorts,
            boxes: boxes.into(),
            doors,
            changed,
            saved: <[u64; 2]>::read(reader)?,
            entered: Option::read(reader)?,
            players: many(reader, <(Entity, Vec3)>::read)?,
        })
    }
}

/// Made tiles as runs along x: the row, where a run begins and how long it is.
fn runs(made: &BTreeSet<[i32; 2]>) -> Vec<[i32; 3]> {
    let mut runs: Vec<[i32; 3]> = Vec::new();
    for &[z, x] in made {
        match runs.last_mut() {
            Some([row, first, length]) if *row == z && *first + *length == x => *length += 1,
            _ => runs.push([z, x, 1]),
        }
    }
    runs
}

impl Data for WalkersGround3d {
    fn provided() -> Option<Self> {
        Some(Self::default())
    }

    const SPATIAL: bool = true;
    const SCHEMA: &'static str = "thrum::WalkersGround3d";
    const FORMER_SCHEMA: &'static str =
        "thrum::walkers3d::WalkersGround3d(sorts, boxes, doors, changed, saved, entered, players)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;

    fn same_encoding(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.memory, &other.memory) || self == other
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.memory.write(writer);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Ok(Self {
            memory: Arc::new(NavAuthorityState::read(reader)?),
            lease: Arc::new(()),
        })
    }

    /// How much ground is made and what waits, for each sort of walker.
    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        let sorts: Vec<_> = self
            .memory
            .sorts
            .iter()
            .enumerate()
            .map(|(index, sort)| {
                let changed = self.memory.changed.iter();
                serde_json::json!({
                    "radius": sort.radius.dev_read(), "height": sort.height.dev_read(),
                    "tiles": sort.made.len(), "goals": sort.ways.len(),
                    "polygons_settled": sort.ways.values().sum::<u32>(),
                    "tiles_changed": changed.filter(|it| usize::from(it.sort) == index).count(),
                })
            })
            .collect();
        serde_json::json!({
            "sorts": sorts,
            "crates_at_rest": self.memory.boxes.iter().filter(|crated| crated.rests).count(),
        })
    }
}

impl GroundWork {
    /// The made tiles as other code of the same game reads them with `take_over`.
    pub(crate) fn hand_over(&self, level: &Level3d<'_>) -> Vec<Vec<u8>> {
        let stands = self.stands();
        let mut tiles = Vec::new();
        for (index, (sort, derived)) in self.memory.sorts.iter().zip(&self.derived).enumerate() {
            let Some(derived) = derived else { continue };
            let agent = sort.agent;
            let land = Land::new(level, &sort.on, &stands);
            tiles.extend(sort.made.iter().filter_map(|&made| {
                let tile = turned(made);
                // Pending repair already travels in the authority image.
                // Its former shape must never be sold under the new key.
                if self
                    .memory
                    .changed
                    .iter()
                    .any(|change| usize::from(change.sort) == index && change.tile == tile)
                {
                    return None;
                }
                let id = land.price(&agent, tile).1;
                Some(derived.ground.tile(tile)?.to_stored(id))
            }));
        }
        tiles
    }
}

#[cfg(test)]
mod repair_tests {
    use super::*;
    use crate::{Game, Ground as Floor, Scene, vec3};
    fn made(level: &Level3d<'_>) -> GroundWork {
        let mut ground = GroundWork::default();
        let sort = ground.sort_of(num(0.3), num(1.8), &[None; 4]).unwrap();
        ground.settle_doors(level, &[(Entity(42), [vec3(2, -1, 2), vec3(4, 3, 4)])]);
        ground.ready(level, None);
        let stands = ground.stands();
        let tile = [0, 0];
        let which = &ground.memory.sorts[sort];
        let id = Land::new(level, &which.on, &stands)
            .price(&which.agent, tile)
            .1;
        ground.lay(level, &stands, sort, &[(tile, id)], None);
        assert!(!ground.memory.sorts[0].made.is_empty());
        ground
    }
    fn courier() -> crate::TestGame {
        Game::new("Courier")
            .scene(|s: &mut Scene| s.ground(Floor::flat().on(Layer::new("ground"))))
            .test()
            .unwrap()
    }
    #[test]
    fn a_reloaded_gate_uses_its_last_tile_until_repairs_are_paid_for() {
        let game = courier();
        let level = game.level3d();
        let mut old = made(&level);
        let mut restored = GroundWork {
            memory: Arc::clone(&old.memory),
            ..GroundWork::default()
        };
        for ground in [&mut old, &mut restored] {
            ground.settle_doors(&level, &[]);
        }
        assert_eq!(old.memory.changed.len(), 1);
        assert_eq!(old.memory.changed.len(), restored.memory.changed.len());
        for (a, b) in old.memory.changed.iter().zip(&restored.memory.changed) {
            assert_eq!(a.tile, b.tile);
            assert!(
                a.id == b.id && a.was == b.was,
                "the old gate disappeared before the repair"
            );
        }
    }
    #[test]
    fn ground_waiting_for_repairs_cannot_be_handed_over_as_mended() {
        let game = courier();
        let level = game.level3d();
        let mut ground = made(&level);
        ground.settle_doors(&level, &[]);
        let changed = &ground.memory.changed[0];
        let sort = &ground.memory.sorts[0];
        let agent = sort.agent;
        let tile = changed.tile;
        let stands = ground.stands();
        let land = Land::new(&level, &sort.on, &stands);
        let current = land.price(&agent, tile).1;
        let expected = TileBuilder::default().build(land.level, &agent, tile);
        assert_ne!(current, changed.id);
        assert!(expected.to_bytes().as_slice() != changed.was.as_ref());
        assert!(!ground.hand_over(&level).iter().any(|bytes| {
            NavTile::from_stored(&agent, tile, current, bytes)
                .is_ok_and(|tile| tile.to_bytes() != expected.to_bytes())
        }));
    }

    #[test]
    fn history_retains_the_repair_inputs_but_never_the_ground_or_tree() {
        let game = courier();
        let level = game.level3d();
        let cache = NavCache::default();
        let work = made(&level);
        let mesh = Arc::downgrade(&work.derived(0).ground);
        let state = cache.finish(work);
        let saved = state.clone();
        let work = cache.take(&state);
        assert!(Arc::ptr_eq(
            &mesh.upgrade().unwrap(),
            &work.derived(0).ground
        ));
        let next = cache.finish(work);
        assert!(
            cache.take(&saved).derived.is_empty(),
            "rewind kept the future mesh"
        );
        assert!(
            mesh.upgrade().is_none(),
            "history retained the old acceleration structure"
        );
        let independent = NavCache::default();
        let mut work = independent.take(&next);
        assert!(work.derived.is_empty());
        work.ready(&level, None);
        assert_eq!(independent.finish(work), saved);
    }

    #[test]
    fn taking_a_loan_and_using_the_same_goal_do_not_copy_its_progress_or_boxes() {
        let game = courier();
        let level = game.level3d();
        let cache = NavCache::default();
        let mut work = made(&level);
        let poly = work
            .ground(0)
            .toward(point(vec3(1, 0, 1)), |_| true)
            .unwrap()
            .poly;
        let goal = [Leads {
            sort: 0,
            poly,
            barred: Vec::new(),
        }];
        work.find(&goal, &[]);
        let boxes = [(
            Entity(7),
            smallvec::smallvec![NavSolid {
                center: point(vec3(50, 0, 50)),
                half_edges: Vector3::AXES,
            }],
        )];
        work.settle_boxes(&level, crate::Tick::test(0), &boxes);
        assert_eq!(work.sort(0).ways.len(), 1);
        let saved = cache.finish(work);
        let mut work = cache.take(&saved);
        assert!(Arc::ptr_eq(&work.memory, &saved.memory));
        work.find(&goal, &[]);
        assert!(Arc::ptr_eq(&work.memory, &saved.memory));
        work.edit().saved[0] += 1;
        assert!(!Arc::ptr_eq(&work.memory, &saved.memory));
        assert!(Arc::ptr_eq(&work.sort(0).ways, &saved.memory.sorts[0].ways));
        assert!(Arc::ptr_eq(&work.memory.boxes, &saved.memory.boxes));
        work.find(&[], &[]);
        assert!(work.sort(0).ways.is_empty());
        assert_eq!(saved.memory.sorts[0].ways.len(), 1);
    }
}

#[cfg(test)]
mod tests;
