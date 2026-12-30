//! Clip identity, skeleton layout and animation sampling shared by local and borrowed clips.
use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use thrum_asset::animation::JointTransform;

/// Clip samples in a second. Playback interpolates between them.
const SAMPLE_RATE: f32 = 30.0;
/// The smallest joint scale a skeleton holds.
pub(super) const LEAST_SCALE: f32 = 0.0001;
/// One clip of the file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipName {
    /// The author's name, or `clip <index>` for a clip without one. No two clips share a name.
    pub(crate) name: String,
    /// Index of the glTF animation.
    pub(super) animation: usize,
    /// The file it is borrowed from, by its place in the model's list of motion files, when it is not the model's.
    pub(super) from: Option<usize>,
}

/// Why the cook leaves something of a file's clips out.
#[derive(Clone, Debug)]
pub(crate) struct ClipNote {
    /// The clip, or `None` where it is about them all.
    pub(crate) clip: Option<String>,
    pub(crate) why: String,
}

/// A joint: a node that moves, or one that a joint hangs from.
pub(super) struct Bone {
    pub(super) node: usize,
    pub(super) parent: usize,
    pub(super) still: Local,
    /// The turn that a pair of negative scales amounts to.
    turn: Quat,
    signs: Vec3,
    /// -1 when the node and everything above it mirror, else 1.
    pub(super) parity: f32,
}

/// Translation, rotation and scale as the file has them.
#[derive(Clone, Copy)]
pub(super) struct Local(pub(super) Vec3, pub(super) Quat, pub(super) Vec3);

impl Local {
    pub(super) fn of(node: &gltf::Node<'_>) -> Self {
        let (translation, rotation, scale) = node.transform().decomposed();
        Self(translation.into(), Quat::from_array(rotation), scale.into())
    }

    pub(super) fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.2, self.1.normalize(), self.0)
    }
}

impl Bone {
    /// Restore the file's mirrors when inspecting a sampled joint.
    pub(super) fn in_file(&self, relative: Mat4, above: f32) -> Local {
        let (scale, turn, at) = relative.to_scale_rotation_translation();
        Local(at * above, turn * self.turn.inverse(), scale * self.signs)
    }

    /// This joint's transform with positive scales, below a parent whose mirror is `above`.
    pub(super) fn transform(&self, local: Local, above: f32) -> JointTransform {
        JointTransform {
            translation: (local.0 * above).to_array(),
            rotation: (unit(local.1) * self.turn).normalize().to_array(),
            scale: (local.2 * self.signs)
                .max(Vec3::splat(LEAST_SCALE))
                .to_array(),
        }
    }
}

pub(super) fn unit(rotation: Quat) -> Quat {
    if rotation.is_finite() && rotation.length_squared() > 1e-12 {
        rotation.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// How the scene's nodes become joints.
pub(super) struct Layout {
    /// Joints from 1 on, each after its parent. Joint 0 is the origin.
    pub(super) bones: Vec<Bone>,
    pub(super) joint_of: BTreeMap<usize, usize>,
    /// Each mesh node with the joint it hangs from and its place there.
    pub(super) meshes: Vec<(usize, usize, Mat4)>,
}

impl Layout {
    pub(super) fn read(document: &gltf::Gltf, clips: &[ClipName]) -> Self {
        let count = document.nodes().len();
        let mut marks = Marks {
            animated: vec![false; count],
            joints: vec![false; count],
            bones: vec![false; count],
        };
        let animations: Vec<_> = document.animations().collect();
        for clip in clips.iter().filter(|clip| clip.from.is_none()) {
            for channel in animations[clip.animation].channels() {
                if channel.target().property() != gltf::animation::Property::MorphTargetWeights {
                    marks.animated[channel.target().node().index()] = true;
                }
            }
        }
        for node in document.nodes().filter(draws) {
            for joint in node.skin().iter().flat_map(gltf::Skin::joints) {
                marks.joints[joint.index()] = true;
            }
        }
        let mut layout = Self {
            bones: Vec::new(),
            joint_of: BTreeMap::new(),
            meshes: Vec::new(),
        };
        for node in scene_nodes(document) {
            marks.mark(&node);
            layout.hang(&node, (0, 1.0, Mat4::IDENTITY), &marks.bones);
        }
        layout
    }

    fn hang(&mut self, node: &gltf::Node<'_>, above: (usize, f32, Mat4), bones: &[bool]) {
        let (parent, parity, offset) = above;
        let local = Local::of(node);
        let here = if bones[node.index()] {
            let signs = local.2.signum();
            let mirror = signs.x * signs.y * signs.z;
            self.bones.push(Bone {
                node: node.index(),
                parent,
                still: local,
                turn: half_turn(signs * mirror),
                signs,
                parity: parity * mirror,
            });
            self.joint_of.insert(node.index(), self.bones.len());
            (self.bones.len(), parity * mirror, Mat4::IDENTITY)
        } else {
            (parent, parity, offset * local.matrix())
        };
        if draws(node) {
            self.meshes.push((node.index(), here.0, here.2));
        }
        for child in node.children() {
            self.hang(&child, here, bones);
        }
    }

    pub(super) fn parity(&self, joint: usize) -> f32 {
        joint
            .checked_sub(1)
            .map_or(1.0, |index| self.bones[index].parity)
    }
}

/// The turn whose matrix is this diagonal of one or no pair of negative signs.
fn half_turn(diagonal: Vec3) -> Quat {
    match diagonal.cmplt(Vec3::ZERO).bitmask() {
        0b110 => Quat::from_xyzw(1.0, 0.0, 0.0, 0.0),
        0b101 => Quat::from_xyzw(0.0, 1.0, 0.0, 0.0),
        0b011 => Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
        _ => Quat::IDENTITY,
    }
}

pub(super) fn scene_nodes(document: &gltf::Gltf) -> impl Iterator<Item = gltf::Node<'_>> {
    document
        .default_scene()
        .or_else(|| document.scenes().next())
        .into_iter()
        .flat_map(|scene| scene.nodes())
}

pub(super) fn draws(node: &gltf::Node<'_>) -> bool {
    node.mesh().is_some_and(|mesh| {
        mesh.primitives()
            .any(|primitive| primitive.mode() == gltf::mesh::Mode::Triangles)
    })
}

/// Which nodes have to be joints.
struct Marks {
    animated: Vec<bool>,
    joints: Vec<bool>,
    bones: Vec<bool>,
}

impl Marks {
    /// Mark `node` and everything below it. Returns whether anything drawn follows it, and
    /// whether it is a joint: a skin names it, a clip moves it with something drawn, or a joint
    /// hangs from it.
    fn mark(&mut self, node: &gltf::Node<'_>) -> (bool, bool) {
        let index = node.index();
        let mut followed = self.joints[index] || draws(node);
        let mut bone = false;
        for child in node.children() {
            let (child_followed, child_bone) = self.mark(&child);
            followed |= child_followed;
            bone |= child_bone;
        }
        bone |= self.joints[index] || (self.animated[index] && followed);
        self.bones[index] = bone;
        (followed, bone)
    }
}

/// One channel's keys.
pub(super) struct Track {
    pub(super) joint: usize,
    times: Vec<f32>,
    pub(super) keys: Keys,
    pub(super) how: gltf::animation::Interpolation,
}

pub(super) enum Keys {
    Move(Vec<Vec3>),
    Turn(Vec<Quat>),
    Stretch(Vec<Vec3>),
}

/// When a clip starts, how long it lasts and how many steps it is sampled in. A clip of one
/// moment is a pose, held for one sample.
pub(super) fn span(tracks: &[Track]) -> (f32, f32, usize) {
    let all = || tracks.iter().flat_map(|track| &track.times).copied();
    let start = all().fold(f32::INFINITY, f32::min);
    let length = all().fold(f32::NEG_INFINITY, f32::max) - start;
    if length.is_finite() && length > 0.0 {
        (start, length, steps(length))
    } else {
        (0.0, 1.0 / SAMPLE_RATE, 0)
    }
}

pub(super) fn tracks(
    animation: &gltf::Animation<'_>,
    buffers: &[gltf::buffer::Data],
    joint_of: impl Fn(usize) -> Option<usize>,
) -> Vec<Track> {
    use gltf::animation::util::ReadOutputs;
    let mut tracks = Vec::new();
    for channel in animation.channels() {
        let Some(joint) = joint_of(channel.target().node().index()) else {
            continue;
        };
        let reader = channel.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
        let (Some(times), Some(outputs)) = (reader.read_inputs(), reader.read_outputs()) else {
            continue;
        };
        let keys = match outputs {
            ReadOutputs::Translations(keys) => Keys::Move(keys.map(Vec3::from).collect()),
            ReadOutputs::Rotations(keys) => {
                Keys::Turn(keys.into_f32().map(Quat::from_array).collect())
            }
            ReadOutputs::Scales(keys) => Keys::Stretch(keys.map(Vec3::from).collect()),
            ReadOutputs::MorphTargetWeights(_) => continue,
        };
        let times: Vec<f32> = times.collect();
        if !times.is_empty() && times.iter().all(|time| time.is_finite()) {
            tracks.push(Track {
                joint,
                times,
                keys,
                how: channel.sampler().interpolation(),
            });
        }
    }
    tracks
}

/// How long a clip lasts and its poses, joints in palette order.
pub(super) fn sample(tracks: &[Track], layout: &Layout) -> (f32, Vec<JointTransform>) {
    let (start, seconds, steps) = span(tracks);
    let mut poses = Vec::with_capacity((steps + 1) * (layout.bones.len() + 1));
    for step in 0..=steps {
        let at = start + seconds * step as f32 / steps.max(1) as f32;
        poses.extend(pose_at(tracks, layout, at));
    }
    (seconds, poses)
}

/// The joints in palette order at a moment of the file, by its own keys.
pub(super) fn pose_at(
    tracks: &[Track],
    layout: &Layout,
    at: f32,
) -> impl Iterator<Item = JointTransform> {
    let mut locals: Vec<Local> = layout.bones.iter().map(|bone| bone.still).collect();
    for track in tracks {
        track.apply(at, &mut locals[track.joint - 1]);
    }
    let bones = layout.bones.iter().zip(locals);
    let moved = bones.map(|(bone, local)| bone.transform(local, layout.parity(bone.parent)));
    std::iter::once(JointTransform::IDENTITY).chain(moved)
}

/// Even steps across a span of this many seconds.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the span is positive and an hour of samples fits"
)]
fn steps(span: f32) -> usize {
    ((span.min(3_600.0) * SAMPLE_RATE).ceil() as usize).max(1)
}

impl Track {
    fn apply(&self, at: f32, local: &mut Local) {
        let next = self.times.partition_point(|time| *time <= at);
        let from = next.saturating_sub(1);
        let to = next.min(self.times.len() - 1);
        let gap = self.times[to] - self.times[from];
        let along = if gap > 0.0 {
            ((at - self.times[from]) / gap).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let span = Span {
            from,
            to,
            gap,
            along,
            how: self.how,
        };
        match &self.keys {
            Keys::Move(keys) => local.0 = span.vector(keys).unwrap_or(local.0),
            Keys::Stretch(keys) => local.2 = span.vector(keys).unwrap_or(local.2),
            Keys::Turn(keys) => local.1 = span.turn(keys).unwrap_or(local.1),
        }
    }
}

/// The two keys around a moment.
struct Span {
    from: usize,
    to: usize,
    gap: f32,
    along: f32,
    how: gltf::animation::Interpolation,
}

impl Span {
    fn vector(&self, keys: &[Vec3]) -> Option<Vec3> {
        use gltf::animation::Interpolation::{CubicSpline, Linear, Step};
        let value = match self.how {
            Step => *keys.get(self.from)?,
            Linear => keys.get(self.from)?.lerp(*keys.get(self.to)?, self.along),
            CubicSpline => {
                let [a, leaving, arriving, b] = self.spline();
                let key = |key: usize, part: usize| keys.get(key * 3 + part).copied();
                key(self.from, 1)? * a
                    + key(self.from, 2)? * leaving
                    + key(self.to, 0)? * arriving
                    + key(self.to, 1)? * b
            }
        };
        value.is_finite().then_some(value)
    }

    fn turn(&self, keys: &[Quat]) -> Option<Quat> {
        use gltf::animation::Interpolation::{CubicSpline, Linear, Step};
        Some(match self.how {
            Step => unit(*keys.get(self.from)?),
            Linear => unit(*keys.get(self.from)?).slerp(unit(*keys.get(self.to)?), self.along),
            CubicSpline => {
                let [a, leaving, arriving, b] = self.spline();
                let key = |key: usize, part: usize| keys.get(key * 3 + part).copied();
                unit(
                    key(self.from, 1)? * a
                        + key(self.from, 2)? * leaving
                        + key(self.to, 0)? * arriving
                        + key(self.to, 1)? * b,
                )
            }
        })
    }

    /// Hermite weights of the first value, its tangent, the second value's tangent and it.
    fn spline(&self) -> [f32; 4] {
        let t = self.along;
        let (square, cube) = (t * t, t * t * t);
        [
            2.0 * cube - 3.0 * square + 1.0,
            (cube - 2.0 * square + t) * self.gap,
            (cube - square) * self.gap,
            3.0 * square - 2.0 * cube,
        ]
    }
}
