//! Fixed joint masks and reference positions for the upper body.

use glam::Vec3;
use thrum_asset::animation::{Leg, LocomotionSet};

use crate::Pose;

/// The joints of a skeleton by what this asks of them.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    /// Every joint that is neither a leg's nor carries one, parents first.
    pub(super) over: Vec<usize>,
    /// Those of them that hang from one that is not.
    pub(super) roots: Vec<usize>,
    /// The arm that each joint is of, or neither.
    pub(super) arm_of: Vec<Option<usize>>,
    pub(super) arms: Vec<ArmParts>,
    /// Where the eyes are as each set's idle stands.
    pub(super) eyes: Vec<Vec3>,
}

#[derive(Debug)]
pub(super) struct ArmParts {
    /// All of it, from the collar bone to the fingertips.
    pub(super) joints: Vec<usize>,
    /// The upper arm, the forearm and the hand as a chain that is solved as a leg is.
    pub(super) chain: Leg,
    /// Where the shoulder is as the body stands.
    pub(super) shoulder: Vec3,
}

impl Parts {
    pub(crate) fn new(set: &LocomotionSet, parents: &[Option<usize>]) -> Self {
        let mut under = vec![false; parents.len()];
        for leg in set.legs() {
            let top = leg.chain()[0] as usize;
            let mut up = Some(top);
            while let Some(joint) = up {
                under[joint] = true;
                up = parents[joint];
            }
            for (joint, under) in under.iter_mut().enumerate().skip(top) {
                *under |= hangs(parents, joint, top);
            }
        }
        let over: Vec<usize> = (0..parents.len()).filter(|&joint| !under[joint]).collect();
        let free = |joint: &&usize| parents[**joint].is_none_or(|parent| under[parent]);
        let mut pose = Pose::default();
        let mut stood = |index: usize| {
            crate::sample::sample(set, parents.len(), index, 0.0, &mut pose);
            pose.globals(parents);
            pose.clone()
        };
        let idle = stood(set.idle().unwrap_or(0));
        let arms = set.arms().iter().map(|arm| {
            let from = arm.from as usize;
            ArmParts {
                joints: (from..parents.len())
                    .filter(|&joint| hangs(parents, joint, from))
                    .collect(),
                chain: Leg {
                    name: [0; 32],
                    joints: [arm.joints[0], arm.joints[1], arm.joints[2], 0],
                    segments: 2,
                },
                shoulder: idle.model_position(arm.joints[0] as usize),
            }
        });
        let arms: Vec<ArmParts> = arms.collect();
        let arm_of = |joint: usize| arms.iter().position(|arm| arm.joints.contains(&joint));
        let head = set.sockets().iter().find(|socket| socket.name() == "HEAD");
        let eyes = head.map(|head| {
            let sets = 0..set.set_count();
            let eyes = sets.map(|own| {
                let index = set.idle_in(own).or(set.idle()).unwrap_or(0);
                let head_at = stood(index).model[head.joint as usize];
                head_at.transform_point3(Vec3::from(head.at))
            });
            eyes.collect()
        });
        Self {
            roots: over.iter().filter(free).copied().collect(),
            over,
            arm_of: (0..parents.len()).map(arm_of).collect(),
            arms,
            eyes: eyes.unwrap_or_default(),
        }
    }
}

fn hangs(parents: &[Option<usize>], joint: usize, over: usize) -> bool {
    let mut up = Some(joint);
    while let Some(here) = up {
        if here == over {
            return true;
        }
        up = parents[here];
    }
    false
}
