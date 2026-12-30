//! Portable C05 skeleton, skin and in-place clip products.
//!
//! The rig checks each part against its ordered joints. [`SkinnedProduct`] admits
//! the combination, including the conservative envelope over its bound clips.

mod bounds;
mod cloth;
mod face;
mod locomotion;
mod product;
mod ragdoll;
mod reach;
mod rig;

pub use cloth::{
    CLOTH_MAGIC, ClothHeld, ClothLength, ClothLevel, ClothLimb, ClothNet, ClothParts, ClothRig,
    ClothShare, MAX_CLOTH_LIMBS, MAX_CLOTH_POINTS,
};

pub use face::{
    Channel, ChannelParts, ChannelTarget, ClipParts, FACE_MAGIC, FaceClip, FaceParts, FaceRig,
    Interpolation, MAX_SHAPES, MIN_JOINT_SCALE, Shape, ShapeOffset, ShapeParts,
};

pub use locomotion::{
    ActivityRecord, Arm, Bend, Contact, LOCOMOTION_MAGIC, Leg, LimbKind, LimbRecord,
    LocomotionParts, LocomotionSet, LookJoint, LoopLink, LoopRecord, LoopRole, MATCH_SAMPLES,
    MAX_BEND_LIMIT, MAX_FEET, MAX_LIMBS, MAX_LOOK_JOINTS, MAX_LOOK_LIMIT, MAX_POSE_ROWS,
    NAME_BYTES, NO_LOOP, SocketRecord, Sole, StanceRecord, pack_name,
};

pub use product::SkinnedProduct;

pub use ragdoll::{
    MAX_RAGDOLL_BODIES, RAGDOLL_MAGIC, RagdollBody, RagdollExclude, RagdollHeader, RagdollJoint,
    RagdollJointKind, RagdollParts, RagdollRig, RagdollShapeKind,
};

pub use reach::{LimbReach, MAX_BODY_DROP, MAX_REACH_CORRECTION, MAX_REACHES};

pub use rig::{
    CLIP_MAGIC, Clip, Joint, JointTransform, MAX_JOINTS, ROOT_PARENT, SKELETON_MAGIC, SKIN_MAGIC,
    Skeleton, Skin, SkinVertex,
};
