//! The joints of a model at one moment, as its cooked rig has them and as its file has them.

use glam::{Mat4, Quat, Vec3};
use thrum_asset::ProductBytes;
use thrum_asset::animation::{Clip, JointTransform, Skeleton, Skin, SkinnedProduct};

use super::{
    Rig, borrowed,
    motion::{Layout, Local, pose_at, span, unit},
    tracks_of,
};
use crate::CookError;
use crate::material::Model;
use serde::Serialize;

/// A moment of a clip, and what sampling the clip does to it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Moment {
    /// The clip's name in a game.
    pub clip: String,
    /// Seconds into the clip.
    pub time: f32,
    /// How many seconds the clip lasts.
    pub length: f32,
    /// The same moment on the clock of the file, whose first key need not lie at zero.
    pub time_in_file: f32,
    /// The samples on both sides of the moment, from 0.
    pub between: [usize; 2],
    /// How far the moment lies from the first of them to the second, from 0 to 1.
    pub along: f32,
    /// How many samples the clip was cooked into, spread evenly over its length.
    pub samples: usize,
    /// How far sampling alone puts the farthest joint, in metres, from where the file's own keys
    /// would put it if they were cooked at this very moment.
    pub joints_off: f32,
    /// The same for the farthest vertex.
    pub vertices_off: f32,
}

/// A node that moves or bends something, where it is at the moment.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PosedJoint {
    /// Its name in the file.
    pub name: Option<String>,
    /// Its index among the nodes of the file.
    pub node: usize,
    /// The joint that it hangs from, by its place in this list.
    pub parent: Option<usize>,
    /// Its place below its parent.
    pub translation: [f32; 3],
    /// Its turn below its parent, as a quaternion in XYZW order.
    pub rotation: [f32; 4],
    /// Its scale below its parent.
    pub scale: [f32; 3],
    /// From its own space to the model's, column after column.
    pub matrix: [f32; 16],
}

/// A model's skin at a moment of a clip.
pub(crate) struct Bent {
    pub(crate) joints: Vec<PosedJoint>,
    pub(crate) moment: Moment,
    pub(crate) product: SkinnedProduct,
    /// What moves the vertices of the skin, by the samples of the cooked clip.
    pub(crate) palette: Vec<Mat4>,
    /// The same by the keys of the file.
    pub(crate) keyed: Vec<Mat4>,
}

/// The joints as the file rests.
pub(crate) fn at_rest(document: &gltf::Gltf, model: &Model) -> Vec<PosedJoint> {
    let layout = Layout::read(document, &model.clips);
    let mut worlds = vec![Mat4::IDENTITY];
    for bone in &layout.bones {
        worlds.push(worlds[bone.parent] * bone.still.matrix());
    }
    let locals = layout.bones.iter().map(|bone| bone.still);
    told(document, &layout, locals, &worlds[1..])
}

/// The cooked `rig` at `asked` seconds of the clip `index`, or the clip's length when it has no
/// such moment.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a moment lies between the first sample and the last"
)]
pub(crate) fn in_clip(
    (document, buffers): (&gltf::Gltf, &[gltf::buffer::Data]),
    model: &Model,
    rig: &Rig,
    (index, asked): (usize, f32),
) -> Result<Result<Bent, f32>, CookError> {
    let layout = Layout::read(document, &model.clips);
    let clip = Clip::open(ProductBytes::copy_from(&rig.clips[index]))?;
    let length = clip.duration();
    // The clip's length is printed to a thousandth of a second.
    if !(0.0..=length + 0.001).contains(&asked) {
        return Ok(Err(length));
    }
    let time = asked.min(length);
    let lenders = borrowed::lenders(model, document, &layout)?;
    let tracks = tracks_of(document, buffers, &layout, &lenders, &model.clips[index]);
    let (start, _, steps) = span(&tracks);

    let product = SkinnedProduct::with_clips(
        Skeleton::open(ProductBytes::copy_from(&rig.skeleton))?,
        Skin::open(ProductBytes::copy_from(&rig.skin))?,
        vec![clip],
    )?;
    let (mut worlds, mut palette) = (Vec::new(), Vec::new());
    product.sample_clip_from_rest(0, time, false, 1.0, &mut worlds, &mut palette);
    let joints = product.skeleton().joints();
    let place = |worlds: &[Mat4], local: JointTransform| {
        let parent = worlds.get(joints[worlds.len()].parent as usize);
        parent.copied().unwrap_or(Mat4::IDENTITY) * local.matrix()
    };
    let mut by_keys = Vec::with_capacity(joints.len());
    for local in pose_at(&tracks, &layout, start + time) {
        by_keys.push(place(&by_keys, local));
    }
    let pairs = worlds.iter().zip(&by_keys);
    let apart = pairs.map(|(ours, theirs)| ours.w_axis.distance(theirs.w_axis));
    let keyed = by_keys
        .iter()
        .zip(joints)
        .map(|(world, joint)| *world * Mat4::from_cols_array_2d(&joint.inverse_bind));

    let along = time / length * steps as f32;
    let before = (along as usize).min(steps);
    let moment = Moment {
        clip: model.clips[index].name.clone(),
        time,
        length,
        time_in_file: start + time,
        between: [before, (before + 1).min(steps)],
        along: along - before as f32,
        samples: steps + 1,
        joints_off: apart.fold(0.0, f32::max),
        vertices_off: 0.0,
    };
    // A joint keeps its scale positive in the skeleton. The file's own mirror goes back on here.
    let locals = layout.bones.iter().enumerate().map(|(index, bone)| {
        let above = worlds.get(bone.parent).copied().unwrap_or(Mat4::IDENTITY);
        bone.in_file(
            above.inverse() * worlds[index + 1],
            layout.parity(bone.parent),
        )
    });
    let as_in_file: Vec<Mat4> = layout
        .bones
        .iter()
        .zip(&worlds[1..])
        .map(|(bone, world)| *world * Mat4::from_scale(Vec3::splat(bone.parity)))
        .collect();
    let joints = told(document, &layout, locals, &as_in_file);
    let keyed = keyed.collect();
    Ok(Ok(Bent {
        joints,
        moment,
        product,
        palette,
        keyed,
    }))
}

fn told(
    document: &gltf::Gltf,
    layout: &Layout,
    locals: impl Iterator<Item = Local>,
    worlds: &[Mat4],
) -> Vec<PosedJoint> {
    let nodes: Vec<_> = document.nodes().collect();
    let bones = layout.bones.iter().zip(locals).zip(worlds);
    let joints = bones.map(|((bone, Local(at, turn, scale)), world)| PosedJoint {
        name: nodes[bone.node].name().map(str::to_owned),
        node: bone.node,
        // Joint zero is the model's origin, which the file has no node for.
        parent: bone.parent.checked_sub(1),
        translation: at.to_array(),
        rotation: turned(turn),
        scale: scale.to_array(),
        matrix: world.to_cols_array(),
    });
    joints.collect()
}

/// A turn and its opposite are one. The one with a positive last number is written.
fn turned(turn: Quat) -> [f32; 4] {
    let turn = unit(turn);
    if turn.w < 0.0 { -turn } else { turn }.to_array()
}
