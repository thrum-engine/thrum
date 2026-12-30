//! Neighbour pass, steering, local avoidance, smart object and scored choice kernels for non-player characters, in the portable rules profile.
//!
//! Every kernel reads state committed before it runs and writes only the output of the member it is
//! working on, so members may be processed in any order on any number of workers. No kernel moves a
//! body: steering ends at an [`Intent`], a wanted velocity and facing, that the game's movement
//! rule gives to SIM-3D's kinematic move or integrates itself.

mod avoidance;
mod choice;
mod crowd;
mod edges;
mod error;
mod holds;
mod math;
mod mover;
mod neighbours;
mod pass_order;
mod plane;
mod routine;
mod senses;
mod smart;
mod steering;
mod tiers;

pub use avoidance::{
    AvoidCounts, AvoidRequest, AvoidScratch, AvoidSettings, AvoidancePass, Avoided, Avoider, avoid,
};
pub use choice::{
    About, Cadence, Candidate, Choice, Commitment, Consideration, Curve, Mind, Names, OptionId,
    Reason, Scored, Scoring, Shape, ThinkCounter, Wake, Why, compensate,
    pass::{ThinkView, think, think_tiered},
};
pub use crowd::{Crowd, EASE, Held, Moved, Obstacle, Share, Stance, Walker};
pub use edges::{Edge, EdgeKind, EdgeList, EdgeSource, edge_distance};
pub use error::NpcError;
pub use holds::{
    BodyReleased, CarryCommand, HoldEntry, HoldKind, HoldPhase, HoldRefused, HoldRequest,
    HoldRequests, Holds,
};
pub use mover::{
    BaseMover, BodyMover, HoldMode, HostMoverReport, MoverState, SteeringAnswer, SteeringOutput,
    decide_mover, steer_body,
};
pub use neighbours::{GatherCounts, Group, Neighbour, NeighbourPass};
pub use pass_order::{
    Pass, PassEntry, PassNeed, PassOrderError, PassSpec, PassTieSide, RuleTie, STANDARD_ORDER,
    ScheduleItem, build_pass_schedule, check_pass_order, check_pass_schedule,
};
pub use routine::{
    ActInput, ActOutbox, ActState, ActiveCrossing, ActiveRoutine, ActiveStepRecord, ActivityId,
    AfterExit, Arg, CharacterOverlay, CharacterWants, ClaimTarget, CrossingKind, Cursor,
    CustomEndFn, CustomRunFn, CustomStepCtx, DefaultCrossingRequest, Doing, Empty, EndStepCtx,
    EndedRecord, Ending, EntityTarget, ExitActivity, ExitRecord, ExitState, FailReason, FrameExtra,
    FrameState, GestureId, GoTarget, LookTarget, MAX_RECENT, MAX_ROUTINE_DEPTH, NavGate, NavGateId,
    NavGateKind, NavLink, NavLinkKind, NoiseRequest, OpenGateRequest, Overlay, OverlayWants,
    OwnerRefuseFn, PendingStart, QueryFilter, ReachTarget, Repeat, ResolvedArgs, RouteStatus,
    RouteWant, Routine, RoutineEnded, RoutineError, RoutineFailure, RoutineId, RoutineNames,
    RoutineSet, RunningRecord, SideStack, SleepRequest, SleepUntil, StanceId, StartRefused, Step,
    StepKind, StepOutcome, StepView, SupportId, WantSet, act_character, act_character_tiered,
    act_overlay, default_entity_label, despawn_character, despawn_character_with_holds,
    finish_character_claim, finish_character_hold, interrupt_held_body, settle_act_pass,
    settle_act_pass_with_holds, start_routine, think_overlay, think_with_routine,
    think_with_routine_and_holds, think_with_routine_and_memory, think_with_routine_tiered,
    why_and_doing_lines, why_and_doing_with_overlay_lines,
};
pub use senses::pass::{
    CustomSenseTest, NeighbourResolver2d, NeighbourResolver3d, Observer2d, Observer3d, SenseCounts,
    SensePass, SenseState, SenseTarget2d, SenseTarget3d, SenseWorld2d, SenseWorld3d,
};
pub use senses::{
    CustomSense, HearingEntry, Memory, MemoryConfig, Noise, Percept, PerceptId, PerceptNote,
    Proximity, SenseKind, Senses, Sight, ToldPercept,
};
pub use smart::{
    ClaimEnd, ClaimEnded, ClaimRequests, Entity, Find, Found, MAX_SPOTS, Owner, Pose, Spot,
    SpotRef, SpotTag, Spots,
};
pub use steering::{
    Band, Intent, Limits, Mover, PACES, Pace, Region, SteeringWant, Want, Weighted, altitude_band,
    arrive, combine, evade, flee, follow_leader, keep_apart, keep_together, match_heading, pursue,
    seek, stay_inside, steer_tiered, wander,
};
pub use tiers::{
    DayClock, DormantGrid, DormantPlace, ForceDormant, Itinerary, ItineraryCursor, ItineraryStop,
    ItineraryWait, KeepAwake, Tier, TierConfig, TierCounts, TierEvent, TierInput, TierPass,
    TierState, TierTick, WakeReason, evaluate_itinerary, step_itinerary_one_tick,
};
