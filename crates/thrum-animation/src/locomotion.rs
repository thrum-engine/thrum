//! Admission and reference measurements shared by every body on a rig.

use std::sync::Arc;

use glam::{Quat, Vec3};
use thrum_asset::AssetError;
use thrum_asset::animation::{LocomotionSet, Skeleton};

use crate::{Label, Pose, acts::parts::Parts, ground::stance::Stance, leg, pose::lasts};

/// A locomotion set admitted for its skeleton, shared by every body that plays it.
#[derive(Debug)]
pub struct Locomotion {
    observed: std::sync::OnceLock<std::sync::atomic::AtomicU64>,
    set: Arc<LocomotionSet>,
    parents: Vec<Option<usize>>,
    forward: Vec3,
    grounds: Vec<f32>,
    /// Each foot's lowest height in each loop, loop by loop in leg order.
    lows: Vec<f32>,
    /// For each change from one travel loop to another, by both loops, the phases of the first
    /// where its legs come nearest the second's: a bit for each of `GROUND_SAMPLES`.
    eases: Vec<u64>,
    stance: Stance,
    reach: f32,
    landings: Vec<Vec3>,
    /// How much higher the ball of each foot is than its heel then.
    strikes: Vec<f32>,
    hinges: Vec<Vec3>,
    /// Where the heel and the ball of each foot are from its ankle as the body stands, over the
    /// floor. None for a set whose feet are their joints.
    soles: Vec<[Vec3; 2]>,
    /// The place between the tops of the legs, on the floor.
    hips: Vec3,
    /// The last joint that hangs from each, or the last of all where they do not follow it.
    lasts: Vec<usize>,
    stances: Vec<Label>,
    activities: Vec<Label>,
    /// What a body does over its walk is done by these.
    acts: Parts,
}

/// Phases each loop is sampled at to find where its feet meet the ground.
const GROUND_SAMPLES: u16 = 64;
/// How far from the nearest to the furthest its legs come, over a cycle, a gait may be from the
/// next when it changes to it.
const EASE_SHARE: f32 = 0.25;

impl Locomotion {
    /// Count evaluations of loops on this rig from the first observation.
    /// The count is for whole-rig audits. An actor reports its own work
    /// directly so two jobs can sample the same rig at once.
    #[must_use]
    pub fn loop_poses_evaluated(&self) -> u64 {
        self.observed
            .get_or_init(Default::default)
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Evaluate a loop and count it if observation has begun on this rig.
    pub(crate) fn sample(&self, index: usize, phase: f32, pose: &mut Pose) -> u32 {
        if let Some(count) = self.observed.get() {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        crate::sample::sample(self.set(), self.joint_count(), index, phase, pose)
    }

    /// Admit `set` for `skeleton`.
    ///
    /// # Errors
    /// Refuses a mismatched skeleton or a leg that cannot be solved at rest.
    pub fn new(set: Arc<LocomotionSet>, skeleton: &Skeleton) -> Result<Self, AssetError> {
        set.bind(skeleton)?;
        if thrum_asset::animation::Leg::invalid_at_rest(set.legs(), skeleton.joints()).is_some() {
            return Err(AssetError::Malformed(
                "locomotion leg hierarchy or rest lengths",
            ));
        }
        let joints = skeleton.joints();
        let root = Quat::from_array(joints[0].rest.rotation).normalize();
        let forward = set.forward().map_or(root * Vec3::X, Vec3::from);
        let forward = Vec3::new(forward.x, 0.0, forward.z).normalize_or(Vec3::X);
        let mut locomotion = Self {
            observed: std::sync::OnceLock::new(),
            set,
            parents: joints
                .iter()
                .map(|j| usize::try_from(j.parent).ok().filter(|&p| p < joints.len()))
                .collect(),
            forward,
            grounds: Vec::new(),
            lows: Vec::new(),
            eases: Vec::new(),
            stance: Stance::default(),
            reach: 0.0,
            landings: Vec::new(),
            strikes: Vec::new(),
            hinges: Vec::new(),
            soles: Vec::new(),
            hips: Vec3::ZERO,
            lasts: Vec::new(),
            stances: Vec::new(),
            activities: Vec::new(),
            acts: Parts::default(),
        };
        locomotion.lasts = lasts(&locomotion.parents);
        locomotion.stances = locomotion
            .set
            .stances()
            .iter()
            .map(|s| Label::new(s.name()))
            .collect();
        locomotion.activities = locomotion
            .set
            .activities()
            .iter()
            .map(|a| Label::new(a.name()))
            .collect();
        locomotion.lows = locomotion.find_lows();
        locomotion.grounds = locomotion.find_grounds();
        locomotion.eases = locomotion.find_eases();
        locomotion.hinges = locomotion.find_hinges();
        locomotion.stance = locomotion.find_stance();
        (locomotion.landings, locomotion.strikes) = locomotion.find_landings();
        locomotion.acts = Parts::new(&locomotion.set, &locomotion.parents);
        Ok(locomotion)
    }

    /// The heel and the ball of `leg`'s foot in `pose`, in model space: the ankle twice for a set whose
    /// feet are their joints.
    pub(crate) fn sole_points(&self, leg: usize, pose: &Pose) -> [Vec3; 2] {
        let foot = self.set().legs()[leg].foot() as usize;
        let Some(sole) = self.set().soles().get(leg) else {
            return [pose.model_position(foot); 2];
        };
        [
            pose.model[foot].transform_point3(Vec3::from(sole.heel)),
            pose.model[sole.toe_joint as usize].transform_point3(Vec3::from(sole.ball)),
        ]
    }

    /// Each leg's knee hinge in its top joint's frame: the axis it bends about where its clips
    /// bend it most. A leg the clips hold straight bends about the body's lateral axis.
    fn find_hinges(&self) -> Vec<Vec3> {
        let legs = self.set.legs();
        let lateral = self.forward.cross(Vec3::Y);
        let mut best = vec![(0.0_f32, None); legs.len()];
        let mut pose = Pose::default();
        for index in 0..self.set.loops().len() {
            for k in 0..GROUND_SAMPLES {
                self.sample(index, f32::from(k) / f32::from(GROUND_SAMPLES), &mut pose);
                pose.globals(&self.parents);
                for ((sine, hinge), l) in best.iter_mut().zip(legs) {
                    let (bend, top) = leg::bend(&pose, l);
                    if bend.length() > *sine {
                        *sine = bend.length();
                        *hinge = Some(top.inverse() * bend.normalize());
                    }
                }
            }
        }
        legs.iter()
            .zip(best)
            .map(|(l, (sine, hinge))| {
                hinge
                    .filter(|_| sine > leg::STRAIGHT_SINE)
                    .unwrap_or_else(|| {
                        // Straight in every clip: the lateral axis, in the rest pose's top frame.
                        self.sample(0, 0.0, &mut pose);
                        pose.globals(&self.parents);
                        pose.model_rotation(l.chain()[0] as usize).inverse() * lateral
                    })
            })
            .collect()
    }

    /// The joints that what a body does over its walk is done by.
    pub(crate) fn acts(&self) -> &Parts {
        &self.acts
    }

    /// Each leg's knee hinge in its top joint's frame, in leg order.
    pub(crate) fn hinges(&self) -> &[Vec3] {
        &self.hinges
    }

    /// Each foot's lowest height over the loops a body stands and travels in: where the clips have
    /// it stand on flat ground. An activity may fold a leg lower than it stands, as a deer lying
    /// down does, so it counts only in a rig with nothing else.
    fn find_grounds(&self) -> Vec<f32> {
        let legs = self.set.legs().len();
        let standing: Vec<usize> = (0..self.set.loops().len())
            .filter(|&i| !self.set.loops()[i].role().is_activity())
            .collect();
        let loops = if standing.is_empty() {
            (0..self.set.loops().len()).collect()
        } else {
            standing
        };
        (0..legs)
            .map(|leg| {
                loops
                    .iter()
                    .map(|&l| self.lows[l * legs + leg])
                    .fold(f32::INFINITY, f32::min)
            })
            .collect()
    }

    /// The lowest loop `index` may carry `leg`'s foot over flat ground: where it stands, or lower
    /// in an activity that folds it lower.
    pub(crate) fn floor(&self, index: usize, leg: usize) -> f32 {
        self.grounds[leg].min(self.lows[index * self.set.legs().len() + leg])
    }

    fn find_lows(&self) -> Vec<f32> {
        let legs = self.set.legs();
        let mut lows = vec![f32::INFINITY; self.set.loops().len() * legs.len()];
        let mut pose = Pose::default();
        for index in 0..self.set.loops().len() {
            for k in 0..GROUND_SAMPLES {
                self.sample(index, f32::from(k) / f32::from(GROUND_SAMPLES), &mut pose);
                pose.globals(&self.parents);
                for (low, leg) in lows[index * legs.len()..].iter_mut().zip(legs) {
                    *low = low.min(pose.model_position(leg.foot() as usize).y);
                }
            }
        }
        lows
    }

    /// Whether `from`'s legs at `phase` are near enough `to`'s for one travel loop to change to the
    /// other. A change from any other loop may start at once.
    pub(crate) fn eases(&self, from: usize, to: usize, phase: f32) -> bool {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a phase in 0 to 1"
        )]
        let slot = (phase.rem_euclid(1.0) * f32::from(GROUND_SAMPLES)) as u16 % GROUND_SAMPLES;
        self.eases[from * self.set.loops().len() + to] >> slot & 1 == 1
    }

    fn find_eases(&self) -> Vec<u64> {
        let count = self.set.loops().len();
        let mut eases = vec![u64::MAX; count * count];
        let [mut old, mut new] = [Pose::default(), Pose::default()];
        for from in 0..count {
            for to in 0..count {
                let phase = |k: u16| f32::from(k) / f32::from(GROUND_SAMPLES);
                let apart: Option<Vec<f32>> = (0..GROUND_SAMPLES)
                    .map(|k| {
                        let matched = self.set.matching_phase(from, to, phase(k))?;
                        self.sample(from, phase(k), &mut old);
                        self.sample(to, matched, &mut new);
                        old.globals(&self.parents);
                        new.globals(&self.parents);
                        let joints = self
                            .set
                            .legs()
                            .iter()
                            .flat_map(thrum_asset::animation::Leg::chain);
                        Some(
                            joints
                                .map(|&j| {
                                    let j = j as usize;
                                    (old.model_position(j) - new.model_position(j)).length()
                                })
                                .sum(),
                        )
                    })
                    .collect();
                let Some(apart) = apart else { continue };
                let near = apart.iter().copied().fold(f32::INFINITY, f32::min);
                let far = apart.iter().copied().fold(0.0, f32::max);
                let within = near + EASE_SHARE * (far - near);
                eases[from * count + to] = apart
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| **d <= within)
                    .fold(0, |bits, (k, _)| bits | 1 << k);
            }
        }
        eases
    }

    /// Where each foot stands in the idle's first frame (or the first loop's), and the longest
    /// leg's reach there.
    fn find_stance(&mut self) -> Stance {
        let mut pose = Pose::default();
        self.sample(self.set.idle().unwrap_or(0), 0.0, &mut pose);
        pose.globals(&self.parents);
        let legs = self.set.legs();
        self.reach = legs
            .iter()
            .map(|l| leg::reach(&pose, l))
            .fold(0.0, f32::max);
        let tops = legs
            .iter()
            .map(|l| pose.model_position(l.chain()[0] as usize))
            .sum::<Vec3>();
        #[expect(clippy::cast_precision_loss, reason = "at most eight feet")]
        let count = legs.len().max(1) as f32;
        self.hips = (tops / count).with_y(0.0);
        let homes: Vec<Vec3> = legs
            .iter()
            .map(|l| pose.model_position(l.foot() as usize))
            .collect();
        if !self.set.soles().is_empty() {
            let flat = |(leg, home): (usize, &Vec3)| {
                self.sole_points(leg, &pose)
                    .map(|point| (point - *home).with_y(0.0))
            };
            self.soles = homes.iter().enumerate().map(flat).collect();
        }
        Stance::of(homes, self.forward, self.reach)
    }

    /// Where each loop's clip puts each foot when its contact starts, in model space, loop by
    /// loop in leg order.
    fn find_landings(&self) -> (Vec<Vec3>, Vec<f32>) {
        let legs = self.set.legs();
        let mut out = Vec::with_capacity(self.set.loops().len() * legs.len());
        let mut strikes = Vec::with_capacity(out.capacity());
        let mut pose = Pose::default();
        for index in 0..self.set.loops().len() {
            for (i, l) in legs.iter().enumerate() {
                self.sample(index, self.set.contact(index, i).start, &mut pose);
                pose.globals(&self.parents);
                out.push(pose.model_position(l.foot() as usize));
                let [heel, ball] = self.sole_points(i, &pose);
                strikes.push(ball.y - heel.y);
            }
        }
        (out, strikes)
    }

    /// How much higher the ball of `leg`'s foot is than its heel as loop `index` lands it.
    pub(crate) fn strike(&self, index: usize, leg: usize) -> f32 {
        self.strikes[index * self.set.legs().len() + leg]
    }

    /// Where loop `index`'s clip puts `leg`'s foot when its contact starts, in model space.
    pub(crate) fn landing(&self, index: usize, leg: usize) -> Vec3 {
        self.landings[index * self.set.legs().len() + leg]
    }

    pub(crate) fn stance(&self) -> &Stance {
        &self.stance
    }

    /// Where the heel and the ball of `leg`'s foot are from its ankle as the body stands, over the
    /// floor, or `None` for a set whose feet are their joints.
    pub(crate) fn sole(&self, leg: usize) -> Option<[Vec3; 2]> {
        self.soles.get(leg).copied()
    }

    /// The place between the tops of the legs, on the floor.
    pub(crate) fn hips(&self) -> Vec3 {
        self.hips
    }

    /// The last joint that hangs from each joint.
    pub(crate) fn lasts(&self) -> &[usize] {
        &self.lasts
    }

    /// The longest leg's reach in model space.
    #[must_use]
    pub fn leg_reach(&self) -> f32 {
        self.reach
    }

    /// The height, in model space, at which each foot stands on flat ground, in leg order. No
    /// foot is drawn below it.
    #[must_use]
    pub fn grounds(&self) -> &[f32] {
        &self.grounds
    }

    /// The locomotion set `stance` chooses: the stance's own when the rig names it, otherwise
    /// the default set, 0.
    #[must_use]
    pub fn set_for(&self, stance: Option<Label>) -> usize {
        stance
            .and_then(|s| self.stances.iter().position(|&l| l == s))
            .map_or(0, |n| n + 1)
    }

    /// The activity the rig maps `activity` to, by its index, if it names it.
    #[must_use]
    pub fn activity_for(&self, activity: Option<Label>) -> Option<usize> {
        activity.and_then(|a| self.activities.iter().position(|&l| l == a))
    }

    /// The set.
    #[must_use]
    pub fn set(&self) -> &LocomotionSet {
        &self.set
    }

    /// Palette length.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }

    /// Each joint's parent, `None` at the root.
    #[must_use]
    pub fn parents(&self) -> &[Option<usize>] {
        &self.parents
    }

    /// The skeleton's rest forward in model space, on the ground plane.
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        self.forward
    }
}
