//! Per-phase observations and counts. These never enter the world state.
use thrum_core::profile::Number as N;

/// What the last step did, for tests, witnesses and costs. Not world state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepStats {
    /// Dynamic bodies the step moved.
    pub awake: usize,
    /// Dynamic bodies that slept through it.
    pub asleep: usize,
    /// Sleeping bodies it woke.
    pub woke: usize,
    /// Bodies that fell asleep at its end.
    pub slept: usize,
    /// Exact placed part shapes registered in the tick-start `ColliderIndex`.
    pub indexed_parts: usize,
    /// Pairs of parts and level primitives near enough to test.
    pub pairs: usize,
    /// Narrow-phase `contact_manifold` calls performed.
    pub manifold_tests: usize,
    /// Active contact constraints solved.
    pub active_constraints: usize,
    /// Contact points the solver solved.
    pub solved: usize,
    /// Joints solved.
    pub joints: usize,
    /// Cars driven.
    pub cars: usize,
    /// Partner-level contact and sensor events emitted.
    pub events: usize,
    /// The deepest overlap of any solved contact at the end of the step, in metres.
    pub deepest: N,
}

/// Where a tick's time goes, in the order that a step comes to them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// The bodies are checked, put in order and compared with the last step, and sleepers wake.
    Order,
    /// Their parts are placed and the tree of them is built.
    Place,
    /// The pairs that come near each other are found.
    Pairs,
    /// Contact points are made between them and with the level.
    Touch,
    /// Contacts, joints and wheels are solved, and bodies move.
    Solve,
    /// What moved too far is looked at again.
    Hold,
    /// Sensors, events and what the next tick needs, and who sleeps.
    Report,
}

impl Phase {
    /// Every phase, in order.
    pub const ALL: [Self; 7] = [
        Self::Order,
        Self::Place,
        Self::Pairs,
        Self::Touch,
        Self::Solve,
        Self::Hold,
        Self::Report,
    ];
}
