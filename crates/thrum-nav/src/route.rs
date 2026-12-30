//! Routes: a character's standing wish to reach a place, held
//! in the nav state under the entity, and the route pass that follows each
//! route, rations its searches and gives its next step.
//!
//! Nav links are not built. They will add a Link step beside a gate's: a link is
//! two corners in a row of the held path, and the step is given once the
//! character stands at the near end.

pub(crate) mod pass;

use thrum_core::{
    StableId,
    profile::{Digest, Number, StateDecode, StateDecodeError, StateEncode, StateReader},
};
use thrum_sim3d::Vector3;

use crate::{NavFilter, NavPath, PathOutcome, PolyRef, geometry::n};

/// Default per-tick allowance in polygons visited plus coarse nodes settled.
pub const DEFAULT_ROUTE_ALLOWANCE: u64 = 8_000;

/// A route's search work limit when the game gives none, in polygon visits plus coarse settlements.
pub const DEFAULT_SEARCH_LIMIT: u32 = 4_096;

/// What the game asks of a route.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteRequest {
    /// Where to go.
    pub goal: Vector3,
    /// How near the goal, across the ground, counts as arrived.
    pub arrival: Number,
    /// How far the goal may move before the route searches again.
    pub tolerance: Number,
    /// Who may go where.
    pub filter: NavFilter,
    /// The most polygon visits and coarse settlements combined for one search.
    pub search_limit: u32,
}

impl RouteRequest {
    /// A route to a goal under the default filter, searching again once the
    /// goal moves by more than the arrival distance.
    pub fn to(goal: Vector3, arrival: Number) -> Self {
        Self {
            goal,
            arrival,
            tolerance: arrival,
            filter: NavFilter::new(),
            search_limit: DEFAULT_SEARCH_LIMIT,
        }
    }

    /// The same request under a filter.
    #[must_use]
    pub fn with_filter(self, filter: NavFilter) -> Self {
        Self { filter, ..self }
    }

    /// The same request with another goal tolerance.
    #[must_use]
    pub fn with_tolerance(self, tolerance: Number) -> Self {
        Self { tolerance, ..self }
    }

    /// The same request with another search work limit.
    #[must_use]
    pub fn with_search_limit(self, search_limit: u32) -> Self {
        Self {
            search_limit,
            ..self
        }
    }
}

/// What a character does now, which is all a game reads of its route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    /// Walk to this point. `last` says no corner follows it.
    Corner {
        /// The point.
        at: Vector3,
        /// Whether it ends the path.
        last: bool,
    },
    /// The character stands at the gate stop of a shut nav gate next on its
    /// path. The game opens it.
    Gate {
        /// The gate.
        gate: u16,
        /// The gate stop it stands at.
        stop: Vector3,
    },
    /// The character stands at a nav link's near end and the link is next on
    /// its path, and on every tick from then until it stands within
    /// nearest-point reach of the far end. The game makes the move.
    Link {
        /// The link's identity.
        link: u32,
        /// The link's kind, the game's number.
        kind: u32,
        /// The near end, as attached on the mesh.
        near: Vector3,
        /// The far end, as attached on the mesh.
        far: Vector3,
    },
    /// The character is within the arrival distance of the goal.
    Arrived,
    /// Waiting for a search or for a tile. No corner this tick.
    Searching,
    /// A finished search found the goal cannot be reached under the filter,
    /// or the route is at rest short of a goal inside the built tiles. The
    /// character stands at the reachable point nearest the goal that its
    /// searches found.
    NoWay {
        /// That point.
        nearest: Vector3,
    },
}

/// A nav gate a held path enters, measured against the path's own corners,
/// which hold no gate stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Crossing {
    gate: u16,
    generation: u32,
    stop: Vector3,
    /// The first corner after the stop.
    index: u32,
    /// The first polygon of the gate's ground in the corridor.
    entry: u32,
}

/// A nav link a held path crosses, measured against the path's own corners,
/// which hold no gate stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HeldLink {
    link: u32,
    generation: u32,
    kind: u32,
    near: Vector3,
    far: Vector3,
    /// Index in `held.corners` of the far end (`index - 1` is the near end).
    index: u32,
    /// Index in `held.corridor` of the far polygon.
    entry: u32,
}

/// The path a route holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Held {
    /// The goal it was found for.
    goal: Vector3,
    corridor: Vec<PolyRef>,
    /// Corners from the start to the end, with no gate stop.
    corners: Vec<Vector3>,
    outcome: PathOutcome,
    generations: Vec<([i32; 2], u32)>,
    crossings: Vec<Crossing>,
    links: Vec<HeldLink>,
    /// Whether a usable tile has come, been rebuilt or gone absent since the
    /// search that found the path.
    mesh_changed: bool,
}

impl Held {
    fn new(goal: Vector3, path: NavPath) -> Self {
        let mut corners = path.corners;
        let mut crossings = Vec::with_capacity(path.crossings.len());
        let mut removed_at = Vec::new();
        let mut removed = 0;
        for crossing in &path.crossings {
            let mut index = crossing.corner - removed;
            if crossing.in_corners {
                let pos = index - 1;
                corners.remove(pos);
                removed_at.push(crossing.corner - 1);
                removed += 1;
                index -= 1;
            }
            crossings.push(Crossing {
                gate: crossing.gate,
                generation: crossing.generation,
                stop: crossing.stop,
                index: count(index),
                entry: count(crossing.entry),
            });
        }
        let links = path
            .links
            .iter()
            .map(|step| {
                let shift = removed_at.iter().filter(|&&pos| pos < step.corner).count();
                HeldLink {
                    link: step.link,
                    generation: step.generation,
                    kind: step.kind,
                    near: step.near,
                    far: step.far,
                    index: count(step.corner - shift),
                    entry: count(step.entry),
                }
            })
            .collect();
        Self {
            goal,
            corridor: path.corridor,
            corners,
            outcome: path.outcome,
            generations: path.generations,
            crossings,
            links,
            mesh_changed: false,
        }
    }
}

/// A route as the nav state holds it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Route {
    request: RouteRequest,
    suspended: bool,
    held: Option<Held>,
    /// The next of the held path's corners to walk to.
    progress: u32,
    /// The held path's crossings the character has passed.
    passed: u32,
    next: Next,
}

/// A route as a caller reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteView {
    /// What the game asked.
    pub request: RouteRequest,
    /// The step given on the last route pass.
    pub next: Next,
    /// Whether the host has suspended it.
    pub suspended: bool,
    /// How the held path's search ended, if it holds one.
    pub outcome: Option<PathOutcome>,
    /// The points left to walk to on the held path, gate stops of shut gates
    /// included, as far as where a stale path stops.
    pub corners_left: Vec<Vector3>,
}

/// What one route pass did. The counts are the same on every machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoutePassReport {
    /// Searches run, including any completed by the serial fallback.
    pub run: usize,
    /// Searches served.
    pub served: usize,
    /// The routes served, in the order served.
    pub served_routes: Vec<StableId>,
    /// Searches served for a route whose held path had gone stale.
    pub stale: usize,
    /// Routes that wanted a search and were left waiting for their turn.
    pub waiting: usize,
    /// Polygons the served searches visited.
    pub visited: usize,
    /// Coarse nodes settled by the served searches.
    pub coarse: usize,
}

/// One search the route pass may serve. Its result is a pure function of
/// the committed mesh and the route, so it may run on any worker.
#[derive(Debug)]
pub struct RouteSearch {
    /// The character.
    pub id: StableId,
    start: Vector3,
    goal: Vector3,
    limit: u32,
    filter: NavFilter,
    path: Option<NavPath>,
    ran: bool,
}

impl Route {
    pub(super) fn usable_tiles_changed(&mut self) {
        if let Some(held) = &mut self.held
            && held.outcome == PathOutcome::Incomplete
        {
            held.mesh_changed = true;
        }
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn encode_vector(value: Vector3, digest: &mut Digest<'_>) {
    [value.x, value.y, value.z].encode(digest);
}

fn decode_vector(reader: &mut StateReader<'_>) -> Result<Vector3, StateDecodeError> {
    let [x, y, z] = <[Number; 3]>::decode(reader)?;
    Ok(Vector3::new(x, y, z))
}

fn finite(value: Vector3) -> bool {
    [value.x, value.y, value.z].is_finite()
}

fn decode_count(reader: &mut StateReader<'_>, each: usize) -> Result<usize, StateDecodeError> {
    let count = usize::try_from(u64::decode(reader)?).map_err(|_| StateDecodeError::Limit)?;
    reader.charge_allocation(count.saturating_mul(each))?;
    Ok(count)
}

fn outcome_code(outcome: PathOutcome) -> u8 {
    match outcome {
        PathOutcome::Complete => 0,
        PathOutcome::Incomplete => 1,
        PathOutcome::NoWay => 2,
    }
}

impl StateEncode for Next {
    fn encode(&self, digest: &mut Digest<'_>) {
        match *self {
            Self::Corner { at, last } => {
                0u8.encode(digest);
                encode_vector(at, digest);
                last.encode(digest);
            }
            Self::Gate { gate, stop } => {
                1u8.encode(digest);
                gate.encode(digest);
                encode_vector(stop, digest);
            }
            Self::Arrived => 2u8.encode(digest),
            Self::Searching => 3u8.encode(digest),
            Self::NoWay { nearest } => {
                4u8.encode(digest);
                encode_vector(nearest, digest);
            }
            Self::Link {
                link,
                kind,
                near,
                far,
            } => {
                5u8.encode(digest);
                link.encode(digest);
                kind.encode(digest);
                encode_vector(near, digest);
                encode_vector(far, digest);
            }
        }
    }

    fn is_finite(&self) -> bool {
        match *self {
            Self::Corner { at, .. } => finite(at),
            Self::Gate { stop, .. } => finite(stop),
            Self::NoWay { nearest } => finite(nearest),
            Self::Link { near, far, .. } => finite(near) && finite(far),
            Self::Arrived | Self::Searching => true,
        }
    }
}

impl StateDecode for Next {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        Ok(match u8::decode(reader)? {
            0 => Self::Corner {
                at: decode_vector(reader)?,
                last: bool::decode(reader)?,
            },
            1 => Self::Gate {
                gate: u16::decode(reader)?,
                stop: decode_vector(reader)?,
            },
            2 => Self::Arrived,
            3 => Self::Searching,
            4 => Self::NoWay {
                nearest: decode_vector(reader)?,
            },
            5 => Self::Link {
                link: u32::decode(reader)?,
                kind: u32::decode(reader)?,
                near: decode_vector(reader)?,
                far: decode_vector(reader)?,
            },
            _ => return Err(StateDecodeError::Invalid),
        })
    }
}

impl StateEncode for Held {
    fn encode(&self, digest: &mut Digest<'_>) {
        encode_vector(self.goal, digest);
        (self.corridor.len() as u64).encode(digest);
        for poly in &self.corridor {
            poly.tile.encode(digest);
            poly.poly.encode(digest);
        }
        (self.corners.len() as u64).encode(digest);
        for corner in &self.corners {
            encode_vector(*corner, digest);
        }
        outcome_code(self.outcome).encode(digest);
        (self.generations.len() as u64).encode(digest);
        for (tile, generation) in &self.generations {
            tile.encode(digest);
            generation.encode(digest);
        }
        (self.crossings.len() as u64).encode(digest);
        for crossing in &self.crossings {
            crossing.gate.encode(digest);
            crossing.generation.encode(digest);
            encode_vector(crossing.stop, digest);
            crossing.index.encode(digest);
            crossing.entry.encode(digest);
        }
        let flags = u8::from(self.mesh_changed) | if self.links.is_empty() { 0 } else { 2 };
        flags.encode(digest);
        if !self.links.is_empty() {
            (self.links.len() as u64).encode(digest);
            for link in &self.links {
                link.link.encode(digest);
                link.generation.encode(digest);
                link.kind.encode(digest);
                encode_vector(link.near, digest);
                encode_vector(link.far, digest);
                link.index.encode(digest);
                link.entry.encode(digest);
            }
        }
    }

    fn is_finite(&self) -> bool {
        finite(self.goal)
            && self.corners.iter().all(|c| finite(*c))
            && self.crossings.iter().all(|c| finite(c.stop))
            && self.links.iter().all(|l| finite(l.near) && finite(l.far))
    }
}

// Removing inserted stops leaves the original stretch. Each coordinate
// must allow the same interpolation fraction on that stretch. Allow for
// binary32 rounding in subtraction, scaling and addition, including stops
// interpolated from an earlier stop on the same stretch.
fn on_stretch(a: Vector3, b: Vector3, stop: Vector3) -> bool {
    let (mut low, mut high) = (Number::ZERO, Number::ONE);
    for (start, end, value) in [(a.x, b.x, stop.x), (a.y, b.y, stop.y), (a.z, b.z, stop.z)] {
        let scale = start.abs().max(end.abs()).max(Number::ONE);
        let slack = scale / n(1 << 20);
        let delta = end - start;
        let offset = value - start;
        if !delta.is_finite() || !offset.is_finite() {
            return false;
        }
        if delta == Number::ZERO {
            if offset.abs() > slack {
                return false;
            }
        } else {
            let left = (offset - slack) / delta;
            let right = (offset + slack) / delta;
            low = low.max(left.min(right));
            high = high.min(left.max(right));
        }
    }
    low <= high
}

impl StateDecode for Held {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        let goal = decode_vector(reader)?;
        let count = decode_count(reader, size_of::<PolyRef>())?;
        let mut corridor = Vec::with_capacity(count);
        for _ in 0..count {
            corridor.push(PolyRef {
                tile: <[i32; 2]>::decode(reader)?,
                poly: u16::decode(reader)?,
            });
        }
        // The search always holds the start's polygon and the funnel always
        // gives the start and the end, so a path with an empty corridor or
        // fewer than two corners is not one the engine could have made.
        if corridor.is_empty() {
            return Err(StateDecodeError::Invalid);
        }
        let count = decode_count(reader, size_of::<Vector3>())?;
        let mut corners = Vec::with_capacity(count);
        for _ in 0..count {
            corners.push(decode_vector(reader)?);
        }
        if corners.len() < 2 {
            return Err(StateDecodeError::Invalid);
        }
        let outcome = match u8::decode(reader)? {
            0 => PathOutcome::Complete,
            1 => PathOutcome::Incomplete,
            2 => PathOutcome::NoWay,
            _ => return Err(StateDecodeError::Invalid),
        };
        let count = decode_count(reader, size_of::<([i32; 2], u32)>())?;
        // cut relies on every corridor tile being watched. The generation
        // values may be stale, but the keys must still match the path.
        reader.charge_allocation(corridor.len().saturating_mul(size_of::<[i32; 2]>()))?;
        let tiles = crate::path::corridor_tiles(&corridor);
        if count != tiles.len() {
            return Err(StateDecodeError::Invalid);
        }
        let mut generations = Vec::with_capacity(count);
        for tile in tiles {
            if <[i32; 2]>::decode(reader)? != tile {
                return Err(StateDecodeError::Invalid);
            }
            generations.push((tile, u32::decode(reader)?));
        }
        let count = decode_count(reader, size_of::<Crossing>())?;
        let mut crossings: Vec<Crossing> = Vec::with_capacity(count);
        for _ in 0..count {
            let crossing = Crossing {
                gate: u16::decode(reader)?,
                generation: u32::decode(reader)?,
                stop: decode_vector(reader)?,
                index: u32::decode(reader)?,
                entry: u32::decode(reader)?,
            };
            // Each crossing enters a new corridor polygon. Several can lie
            // on one stretch, whose end is always after the start corner.
            let end = crossing.index as usize;
            if !(1..corners.len()).contains(&end)
                || !on_stretch(corners[end - 1], corners[end], crossing.stop)
                || !(1..corridor.len()).contains(&(crossing.entry as usize))
                || crossings
                    .last()
                    .is_some_and(|prev| crossing.entry <= prev.entry || crossing.index < prev.index)
            {
                return Err(StateDecodeError::Invalid);
            }
            crossings.push(crossing);
        }
        let flags = u8::decode(reader)?;
        if flags > 3 {
            return Err(StateDecodeError::Invalid);
        }
        let mesh_changed = flags & 1 != 0;
        let has_links = flags & 2 != 0;
        let mut links: Vec<HeldLink> = Vec::new();
        if has_links {
            let count = decode_count(reader, size_of::<HeldLink>())?;
            if count == 0 {
                return Err(StateDecodeError::Invalid);
            }
            links.reserve(count);
            for _ in 0..count {
                let link = HeldLink {
                    link: u32::decode(reader)?,
                    generation: u32::decode(reader)?,
                    kind: u32::decode(reader)?,
                    near: decode_vector(reader)?,
                    far: decode_vector(reader)?,
                    index: u32::decode(reader)?,
                    entry: u32::decode(reader)?,
                };
                if !(1..corners.len()).contains(&(link.index as usize))
                    || !(1..corridor.len()).contains(&(link.entry as usize))
                    || links
                        .last()
                        .is_some_and(|prev| link.entry <= prev.entry || link.index <= prev.index)
                {
                    return Err(StateDecodeError::Invalid);
                }
                links.push(link);
            }
        }
        Ok(Self {
            goal,
            corridor,
            corners,
            outcome,
            generations,
            crossings,
            links,
            mesh_changed,
        })
    }
}

impl StateEncode for Route {
    fn encode(&self, digest: &mut Digest<'_>) {
        let request = &self.request;
        encode_vector(request.goal, digest);
        request.arrival.encode(digest);
        request.tolerance.encode(digest);
        request.filter.encode(digest);
        request.search_limit.encode(digest);
        self.suspended.encode(digest);
        self.held.is_some().encode(digest);
        if let Some(held) = &self.held {
            held.encode(digest);
        }
        self.progress.encode(digest);
        self.passed.encode(digest);
        self.next.encode(digest);
    }

    fn is_finite(&self) -> bool {
        let request = &self.request;
        finite(request.goal)
            && [request.arrival, request.tolerance].is_finite()
            && request.filter.is_finite()
            && self.held.as_ref().is_none_or(StateEncode::is_finite)
            && self.next.is_finite()
    }
}

impl StateDecode for Route {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        let request = RouteRequest {
            goal: decode_vector(reader)?,
            arrival: Number::decode(reader)?,
            tolerance: Number::decode(reader)?,
            filter: NavFilter::decode(reader)?,
            search_limit: u32::decode(reader)?,
        };
        let suspended = bool::decode(reader)?;
        let held = if bool::decode(reader)? {
            Some(Held::decode(reader)?)
        } else {
            None
        };
        let progress = u32::decode(reader)?;
        let passed = u32::decode(reader)?;
        let next = Next::decode(reader)?;
        if let Some(held) = &held {
            if !(1..held.corners.len()).contains(&(progress as usize))
                || passed as usize > held.crossings.len()
            {
                return Err(StateDecodeError::Invalid);
            }
            let (behind, ahead) = held.crossings.split_at(passed as usize);
            if behind.last().is_some_and(|c| c.index > progress) {
                return Err(StateDecodeError::Invalid);
            }
            // A newly served path retains the previous step for one tick,
            // but always resets progress and passed. Otherwise a Gate step
            // must still have its stop ahead on the current stretch.
            if (progress > 1 || passed > 0)
                && let Next::Gate { gate, stop } = next
                && !ahead
                    .iter()
                    .any(|c| c.index == progress && c.gate == gate && c.stop == stop)
            {
                return Err(StateDecodeError::Invalid);
            }
        } else if passed != 0 || progress > 1 {
            return Err(StateDecodeError::Invalid);
        }
        Ok(Self {
            request,
            suspended,
            held,
            progress,
            passed,
            next,
        })
    }
}
