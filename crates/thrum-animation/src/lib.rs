//! A body's pose from the motion the world committed for it (ANIMATION mechanisms 1 to 3).
//!
//! Each published tick gives an animated entity's committed transform. [`Body`] reads the
//! displacement and heading it achieved and plays one gait of its
//! [`LocomotionSet`](thrum_asset::animation::LocomotionSet) at a time:
//! a travelling gait's phase advances by achieved distance over the gait's stride, a turn on the
//! spot by achieved heading over its turn angle, and the idle by committed game time. A change
//! of what plays is inertialised: the difference between the shown pose and the new one is
//! recorded once and decays on top of the one pose evaluated. Turn rate bends the joints the set
//! names and leans the body. Planted feet hold where they landed, and each leg is solved
//! analytically to its foot's target. On a [`Ground`] each foot's target meets the ground under
//! it and turns to its normal, the hips lower to keep every target in reach, a four-footed body
//! pitches and rolls to the ground's plane, and a look target turns the neck and head.
//!
//! Each tick also publishes what the game chose for the body (mechanisms 1 and 8): its activity,
//! which plays the clip the rig maps it to in place of the gait while the body stands, its
//! stance, which chooses the locomotion set whose gaits play, and its support. A held body, and
//! one in the air, plays its activity or its idle and advances no gait.
//!
//! Everything a body remembers advances once for each published tick. A pose is a pure function
//! of the last two ticks and the presentation fraction, so a pause holds it and a second run at
//! another draw cadence shows the same pose at the same tick and fraction. Nothing here writes or
//! offsets the entity's committed transform.

pub mod acts;
mod body;
mod catalog;
pub use catalog::{AssetCache, Rig, RigCatalog, RigKey};
pub mod cloth;
mod face;
pub mod fallen;
mod ground;
mod inertial;
mod leg;
mod locomotion;
mod look;
mod motion;
mod pose;
mod ragdoll;
pub mod rise;
mod sample;
mod tiers;
pub use face::{Face, FaceError, FacePose, FaceSurface};
pub use ragdoll::{JointFrame, LimitViolation, RagdollError, RagdollMap, ShapePose};
pub use tiers::{MidPose, Tier, TierState};

pub use body::{
    Animator, BEND_SECONDS, Body, ClipPhase, Foothold, HYSTERESIS, LAND_HEIGHT, LEAN_SHARE,
    MAX_LEAN, OVERREACH_SHARE, OVERREACH_SLACK, PACE_HALF_LIFE, Playback, PoseReport,
    RELEASE_SECONDS, SETTLE_HALF_LIFE, START_SHARE, STEP_HEIGHT, STEP_SECONDS, TURN_START,
};
pub use ground::{
    BODY_HALF_LIFE, DROP_HALF_LIFE, EXTENSION_SHARE, FOOT_TILT_LIMIT, GROUND_HALF_LIFE, Ground,
    GroundHit, LANDING_HORIZON, MAX_DROP_SHARE, MAX_PITCH, MAX_ROLL, REACH_SHARE, RISE_HALF_LIFE,
    RISE_RATE, ROLL_SHARE, SWING_AHEAD,
};
pub use inertial::{
    LARGE_CHANGE, LONGEST_TRANSITION_SECONDS, SMALL_CHANGE, TRANSITION_SECONDS, transition_seconds,
};
pub use leg::{STRAIGHT_SHARE, solve as solve_leg};
pub use locomotion::Locomotion;
pub use look::{LOOK_HALF_LIFE, LOOK_SIDE_MARGIN};
pub use motion::{Label, Published, Support};
pub use pose::Pose;
