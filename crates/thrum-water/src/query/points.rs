//! Ordered body requests and the corresponding delivered columns.
use std::time::Duration;
use thrum_render::extract::SourceTick;
use thrum_water_model::Surface;

/// A world-space column and horizontal footprint in metres.
#[derive(Clone, Copy, Debug)]
pub struct QueryPoint {
    /// World x and z.
    pub position: [f32; 2],
    /// Filter radius. Zero uses the base level of every cascade. For
    /// interaction waves a footprint larger than the ordinary near cell
    /// averages the surface, slope and orbital velocity over a disk.
    pub radius: f32,
    /// Tick at which the game expects to use the answer. The oldest supported
    /// tick is three before posting and the newest is two after posting.
    pub use_tick: u64,
}

/// All requested points for one game-owned body.
#[derive(Clone, Debug)]
pub struct BodyQuery {
    /// Stable identity, used to allocate capacity in ascending order.
    pub id: u32,
    /// Incarnation of this ID. Increment on replacement.
    pub generation: u32,
    /// Points in the game's own order.
    pub points: Vec<QueryPoint>,
}

impl BodyQuery {
    // All points belong to one physical body when the caller posts
    // floating hulls. Enclose its station discs about the box centre.
    pub(super) fn hull_disc(&self) -> ([f32; 2], f32) {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for p in &self.points {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(p.position[axis]);
                hi[axis] = hi[axis].max(p.position[axis]);
            }
        }
        let centre = std::array::from_fn(|i| lo[i].midpoint(hi[i]));
        let radius = self
            .points
            .iter()
            .map(|p| (p.position[0] - centre[0]).hypot(p.position[1] - centre[1]) + p.radius)
            .fold(0., f32::max);
        (centre, radius)
    }
}

/// Result at the requested tick, before any correction by the receiving game.
#[derive(Clone, Copy, Debug)]
pub struct QueryAnswer {
    /// Index in the posted body's point list.
    pub index: usize,
    /// Requested column and use tick.
    pub point: QueryPoint,
    /// Owning water body, support and all kinematic quantities.
    pub surface: Surface,
    /// Source times in seconds for long waves, three cascades and wake.
    pub sources: [Option<f64>; 5],
    /// Whether each layer is supported at the requested use tick.
    pub supported: [bool; 5],
    /// Height contributed by the interaction waves, carried to the delivery tick.
    pub wake_height: f32,
    /// Heights contributed by the long waves and each cascade.
    pub wave_heights: [f32; 4],
    /// Ground height, if the map has a bed here.
    pub bed: Option<f32>,
}

/// Answers to one body's request, in the posted point order.
#[derive(Clone, Debug)]
pub struct BodyAnswers {
    /// Game body ID.
    pub id: u32,
    /// Game body generation.
    pub generation: u32,
    /// World endpoint on which this batch was posted.
    pub endpoint: SourceTick,
    /// Game tick at which this batch was posted.
    pub posted: u64,
    /// True when this result was previously delivered and is being held.
    pub held: bool,
    /// Coarse and fine node evaluations charged to this body.
    pub cut_nodes: [u64; 2],
    /// Answers, including dry points.
    pub points: Vec<QueryAnswer>,
}

pub(super) fn seconds_between(tick: u64, reference: u64, step: Duration) -> f64 {
    let delta = tick.abs_diff(reference) as f64 * step.as_secs_f64();
    if tick < reference { -delta } else { delta }
}
