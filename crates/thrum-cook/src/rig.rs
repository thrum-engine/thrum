//! The moving half of a glTF model: its skeleton, skin and clips.
//!
//! A clip in glTF moves nodes, and a mesh follows them by skinning or by hanging from one. Both
//! become one skin here: a mesh that hangs from a moving node follows that joint alone. Joint
//! zero stands still at the model's origin, so a model may move its own root as it likes.
//!
//! Clips are resampled evenly, both ends included, at [`SAMPLE_RATE`]. A mirrored node (negative
//! scale) keeps positive joint scales: its mirror is passed down to its children and vertices.
//!
//! The rest of the skeleton is the pose the skin was bound in. The model at rest is the static
//! mesh, which [`crate::mesh`] cooks from the same file.

use std::collections::BTreeMap;
use std::path::Path;

use glam::{Mat3, Mat4, Vec3};
use thrum_asset::animation::{
    CLIP_MAGIC, Clip, Joint, JointTransform, LocomotionParts, LoopRecord, MAX_JOINTS, NAME_BYTES,
    ROOT_PARENT, SKIN_MAGIC, Skeleton, Skin, SkinVertex, SkinnedProduct,
};
use thrum_asset::layout::{Submesh, mesh_tag};
use thrum_asset::{ContentHash, ProductBytes};

use crate::CookError;
use crate::animation::{AnimationCookReport, influences};
use crate::cloth::{Cloth, ClothFound, only_a_figure};
use crate::material::Model;
use crate::weld::{Became, Run};
use crate::write::ContainerWriter;

pub(crate) mod borrowed;
pub(crate) mod motion;
pub(crate) mod pose;

use motion::{
    ClipName, ClipNote, LEAST_SCALE, Layout, Track, draws, sample, scene_nodes, span, tracks, unit,
};

/// Version of this recipe: the BLAKE3 digest of the pinned products
/// `cooker_identity_golden_model_rig` cooks.
pub(crate) const VERSION: &str = "4b4d3d0e28a42ce7038fd4fa822b8bf1750bc668b97b4793a5e9f24204a38f4c";
/// How far a joint's bind may be from a turn, a move and a stretch before the cook says so.
const SKEW: f32 = 0.02;

/// The cooked products of one moving model.
pub(crate) struct Rig {
    pub(crate) skeleton: Vec<u8>,
    pub(crate) skin: Vec<u8>,
    /// One product for each of [`Model::clips`].
    pub(crate) clips: Vec<Vec<u8>>,
    /// The gaits a figure walks by, of a model whose clips are named for them.
    pub(crate) figure: Option<Vec<u8>>,
    /// What was made of each of [`Model::cloths`], of a model whose clips are named for gaits.
    pub(crate) cloths: Vec<Cloth>,
    /// The joints' names.
    pub(crate) names: Vec<String>,
    /// What the file asks for that is drawn another way, one sentence each.
    pub(crate) notes: Vec<String>,
    /// Which vertex of the skin each of the file's became.
    pub(crate) became: Became<SkinVertex>,
}

/// Whether the scene of `document` has a triangle mesh.
pub(crate) fn draws_anything(document: &gltf::Gltf) -> bool {
    !Layout::read(document, &[]).meshes.is_empty()
}

/// The author's name for `animation`, or `clip <index>` for one without.
fn clip_name(animation: &gltf::Animation<'_>) -> String {
    let name = animation.name().map(str::trim);
    name.filter(|name| !name.is_empty())
        .map_or_else(|| format!("clip {}", animation.index()), str::to_owned)
}

/// The names of the clips of `document` that are not among `clips`.
pub(crate) fn clips_left_out(document: &gltf::Gltf, clips: &[ClipName]) -> Vec<String> {
    let kept = |index: usize| {
        let mut own = clips.iter().filter(|clip| clip.from.is_none());
        own.any(|clip| clip.animation == index)
    };
    let animations = document.animations();
    let left = animations.filter(|animation| !kept(animation.index()));
    left.map(|animation| clip_name(&animation)).collect()
}

/// What `document` rests in that Thrum leaves out: a shape with a weight.
pub(crate) fn resting_shapes(document: &gltf::Gltf) -> Vec<String> {
    let mut nodes: Vec<_> = scene_nodes(document).collect();
    let mut notes = Vec::new();
    while let Some(node) = nodes.pop() {
        nodes.extend(node.children());
        let Some(mesh) = node.mesh().filter(|_| draws(&node)) else {
            continue;
        };
        // A node's own weights stand in for those of its mesh.
        let weights = node.weights().or_else(|| mesh.weights()).unwrap_or(&[]);
        let shaped = mesh.primitives().any(|part| part.morph_targets().len() > 0);
        if shaped && weights.iter().any(|weight| *weight != 0.0) {
            let label = node.name().or_else(|| mesh.name()).map_or_else(
                || format!("node {}", node.index()),
                |name| format!("'{name}'"),
            );
            notes.push(format!(
                "the mesh of {label} rests with a shape applied (a morph target with a weight), \
                 and Thrum draws it without; apply the shape to the mesh and export again"
            ));
        }
    }
    notes
}

/// The clips of `document` that move something Thrum can move, and what is left out.
pub(crate) fn clips(document: &gltf::Gltf, notes: &mut Vec<ClipNote>) -> Vec<ClipName> {
    let mut clips = Vec::<ClipName>::new();
    for animation in document.animations() {
        let index = animation.index();
        let mut name = clip_name(&animation);
        let morphs = |channel: &gltf::animation::Channel<'_>| {
            channel.target().property() == gltf::animation::Property::MorphTargetWeights
        };
        if animation.channels().any(|channel| morphs(&channel)) {
            notes.push(ClipNote {
                clip: Some(name.clone()),
                why: format!(
                    "clip '{name}' changes a mesh's shape by morph targets, which Thrum does not \
                     play; animate it with bones or moving parts instead"
                ),
            });
        }
        if animation.channels().all(|channel| morphs(&channel)) {
            continue;
        }
        if clips.iter().any(|clip| clip.name == name) {
            let plain = name.clone();
            let free = (2..).map(|copy| format!("{plain} {copy}"));
            name = free
                .into_iter()
                .find(|name| clips.iter().all(|clip| clip.name != *name))
                .unwrap_or(plain);
        }
        clips.push(ClipName {
            name,
            animation: index,
            from: None,
        });
    }
    if clips.is_empty() {
        return clips;
    }
    let layout = Layout::read(document, &clips);
    if layout.bones.len() >= MAX_JOINTS {
        notes.push(ClipNote {
            clip: None,
            why: format!(
                "its clips move {} joints and Thrum plays at most {}, so it stands still; remove \
                 helper bones and export again",
                layout.bones.len(),
                MAX_JOINTS - 1
            ),
        });
        clips.clear();
    } else if layout.meshes.is_empty() {
        clips.clear();
    }
    clips
}

/// The name a node's mesh is cloth by: the node's own, or else its mesh's.
fn cloth_name<'n>(node: &gltf::Node<'n>) -> Option<&'n str> {
    let names = [node.name(), node.mesh().and_then(|mesh| mesh.name())];
    let named = |name: &&str| crate::cloth::fabric(name).is_some();
    names.into_iter().flatten().map(str::trim).find(named)
}

/// The names of the meshes of `document` that are cloth.
pub(crate) fn cloths(document: &gltf::Gltf, clips: &[ClipName]) -> Vec<String> {
    let mut found = Vec::<String>::new();
    for (node, ..) in Layout::read(document, clips).meshes {
        if let Some(name) = document
            .nodes()
            .nth(node)
            .and_then(|node| cloth_name(&node))
        {
            let name = crate::figure::motion::title(name);
            if !found.contains(&name) {
                found.push(name);
            }
        }
    }
    found
}

/// What the cook makes of each cloth of the opened model. It hangs on an idle and streams at a
/// gait, so a model without those has none.
pub(crate) fn found_cloths(loaded: &crate::material::Loaded) -> Result<Vec<ClothFound>, CookError> {
    let model = loaded.model();
    if model.cloths.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(why) = crate::figure::lacks(&model.clip_names(), model.figure.as_ref()) {
        let left = |name: &String| ClothFound::left(name, only_a_figure(why));
        return Ok(model.cloths.iter().map(left).collect());
    }
    let rig = cook_loaded(loaded)?;
    if rig.cloths.is_empty() {
        let left = |name: &String| ClothFound::left(name, only_a_figure("its clips hold no pose"));
        return Ok(model.cloths.iter().map(left).collect());
    }
    rig.cloths
        .iter()
        .map(|cloth| ClothFound::new(cloth, &rig.names))
        .collect()
}

/// Cook the rig of the model at `path`, whose clips are `model.clips`.
pub(crate) fn cook(path: &Path, model: &Model) -> Result<Rig, CookError> {
    let (document, buffers) = crate::document::load(path)?;
    cook_rig(&document, &buffers, model)
}

pub(crate) fn cook_loaded(loaded: &crate::material::Loaded) -> Result<Rig, CookError> {
    cook_rig(loaded.document(), loaded.buffers(), loaded.model())
}

fn cook_rig(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
) -> Result<Rig, CookError> {
    let layout = Layout::read(document, &model.clips);
    let mut notes = Vec::new();
    let (joints, bound) = joints(document, buffers, &layout, &mut notes)?;
    let skeleton = Skeleton::encode(&joints);
    let rig = Skeleton::open(ProductBytes::copy_from(&skeleton))?;
    let binding = [*rig.binding().as_bytes()];
    let (skinned, became) = skin(
        document, buffers, model, &layout, &bound, &binding, &mut notes,
    )?;
    let lenders = borrowed::lenders(model, document, &layout)?;
    let sampled = sampled(document, buffers, &layout, &lenders, &model.clips);
    let names = names(document, &layout);
    let skin = Skin::open(ProductBytes::copy_from(&skinned))?;
    let gaits = figure(&names, &joints, skin.vertices(), model, &sampled);
    let figure = match &gaits {
        None => None,
        Some(Gaits {
            set,
            missing,
            notes: left,
            ..
        }) => {
            notes.extend(left.iter().cloned());
            let reason = missing.iter();
            notes.extend(reason.map(|reason| format!("a Figure cannot walk it: {reason}")));
            Some(crate::figure::encode(set)?)
        }
    };
    let clips = sampled
        .iter()
        .map(|(seconds, poses)| {
            let count = u32::try_from(joints.len()).unwrap_or(u32::MAX);
            ContainerWriter::new(CLIP_MAGIC)
                .section(*b"BIND", &binding)
                .section(*b"META", &[[count, seconds.to_bits(), 0]])
                .section(*b"POSE", poses)
                .finish()
        })
        .collect::<Vec<_>>();
    let moving = SkinnedProduct::with_clips(
        rig,
        skin,
        clips
            .iter()
            .map(|clip| Clip::open(ProductBytes::copy_from(clip)))
            .collect::<Result<_, _>>()?,
    )?;
    let parts: Vec<_> = became
        .runs
        .iter()
        .map(|run| {
            let name = document
                .nodes()
                .nth(run.node)
                .and_then(|node| cloth_name(&node));
            let name = crate::figure::motion::title(name?);
            model.cloths.iter().position(|cloth| *cloth == name)
        })
        .collect();
    let mut cloths = Vec::new();
    if let Some(gaits) = &gaits {
        let wearer = crate::cloth::Wearer {
            skeleton: moving.skeleton(),
            skin: moving.skin(),
            names: &names,
            parts: &parts,
            gaits: &gaits.set,
            cannot: gaits.missing.as_deref(),
        };
        for (part, name) in model.cloths.iter().enumerate() {
            let cloth = wearer.cook(part, name)?;
            let left = cloth.left.iter();
            notes.extend(left.map(|why| format!("its cloth '{name}' follows the bones. {why}")));
            cloths.push(cloth);
        }
    }
    Ok(Rig {
        skeleton,
        skin: skinned,
        clips,
        figure,
        cloths,
        names,
        notes,
        became,
    })
}

/// Each clip's length and poses.
fn sampled(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    layout: &Layout,
    lenders: &[borrowed::Lender],
    clips: &[ClipName],
) -> Vec<(f32, Vec<JointTransform>)> {
    let tracks = |clip: &ClipName| tracks_of(document, buffers, layout, lenders, clip);
    let sampled = clips.iter().map(|clip| sample(&tracks(clip), layout));
    sampled.collect()
}

/// What moves in one clip, from the file that has it.
fn tracks_of(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    layout: &Layout,
    lenders: &[borrowed::Lender],
    clip: &ClipName,
) -> Vec<Track> {
    let lender = clip.from.and_then(|index| lenders.get(index));
    let from = lender.map_or(document, |lender| &lender.document);
    let Some(animation) = from.animations().nth(clip.animation) else {
        return Vec::new();
    };
    let own = |node: usize| layout.joint_of.get(&node).copied();
    lender.map_or_else(
        || tracks(&animation, buffers, own),
        |lender| lender.tracks(&animation),
    )
}

/// What a figure found in a model whose clips are named like one's.
pub(crate) struct Gaits {
    pub(crate) set: LocomotionParts,
    /// The speed of each clip that was chosen as a gait, in metres a second.
    paces: BTreeMap<String, f32>,
    /// Why the set only stands, when it does.
    pub(crate) missing: Option<String>,
    /// What each clip was chosen for, by its place in the model.
    pub(crate) uses: Vec<(usize, crate::figure::Use)>,
    /// How the feet of each clip slide by themselves.
    pub(crate) slides: BTreeMap<usize, crate::figure::step::Slide>,
    /// The clips it goes without, one sentence each.
    pub(crate) notes: Vec<String>,
    /// The joints' names.
    pub(crate) names: Vec<String>,
}

impl Gaits {
    /// The speed of the gait that the clip `name` is, in metres a second.
    pub(crate) fn pace(&self, name: &str) -> Option<f32> {
        self.paces.get(name).copied()
    }
}

/// The gaits of a model, or `None` when its clips are not named for an idle and a gait.
pub(crate) fn gaits(loaded: &crate::material::Loaded) -> Result<Option<Gaits>, CookError> {
    let model = loaded.model();
    if crate::figure::lacks(&model.clip_names(), model.figure.as_ref()).is_some() {
        return Ok(None);
    }
    Ok(posed(loaded)?.and_then(|posed| posed.gaits))
}

/// A model on its skeleton, and every pose of its clips.
pub(crate) struct Posed {
    pub(crate) skeleton: crate::locomotion::Skeleton,
    pub(crate) vertices: Vec<SkinVertex>,
    /// The length of each clip of the model and its poses, one skeleton after another.
    pub(crate) clips: Vec<(f32, Vec<JointTransform>)>,
    pub(crate) gaits: Option<Gaits>,
}

/// The opened model with its poses, or None when nothing in it moves by a joint.
pub(crate) fn posed(loaded: &crate::material::Loaded) -> Result<Option<Posed>, CookError> {
    let (document, buffers, model) = (loaded.document(), loaded.buffers(), loaded.model());
    let layout = Layout::read(document, &model.clips);
    if layout.meshes.is_empty() || !(1..MAX_JOINTS).contains(&layout.bones.len()) {
        return Ok(None);
    }
    let mut notes = Vec::new();
    let (joints, bound) = joints(document, buffers, &layout, &mut notes)?;
    let skeleton = Skeleton::open(ProductBytes::copy_from(&Skeleton::encode(&joints)))?;
    let binding = [*skeleton.binding().as_bytes()];
    let (skin, _) = skin(
        document, buffers, model, &layout, &bound, &binding, &mut notes,
    )?;
    let skin = Skin::open(ProductBytes::copy_from(&skin))?;
    let lenders = borrowed::lenders(model, document, &layout)?;
    let clips = sampled(document, buffers, &layout, &lenders, &model.clips);
    let names = names(document, &layout);
    let gaits = figure(&names, &joints, skin.vertices(), model, &clips);
    Ok(Some(Posed {
        skeleton: crate::locomotion::Skeleton { names, joints },
        vertices: skin.vertices().to_vec(),
        clips,
        gaits,
    }))
}

/// Each joint's name in the file, or one of its own where the file has none that can be kept.
fn names(document: &gltf::Gltf, layout: &Layout) -> Vec<String> {
    let nodes: Vec<_> = document.nodes().collect();
    let mut names = vec!["origin".to_owned()];
    for bone in &layout.bones {
        let name = nodes[bone.node].name().unwrap_or_default().trim();
        let own = !name.is_empty() && name.len() <= NAME_BYTES && !names.iter().any(|n| n == name);
        names.push(if own {
            name.to_owned()
        } else {
            format!("joint {}", names.len())
        });
    }
    names
}

fn figure(
    names: &[String],
    joints: &[Joint],
    vertices: &[SkinVertex],
    model: &Model,
    sampled: &[(f32, Vec<JointTransform>)],
) -> Option<Gaits> {
    use crate::figure::{
        Use, chosen, find,
        motion::{Motion, title},
        stances, standing,
    };
    let clips = &model.clips;
    // A name that nobody has was refused as the model was read.
    let chosen = chosen(&model.clip_names(), model.figure.as_ref()).ok()??;
    let skeleton = crate::locomotion::Skeleton {
        names: names.to_vec(),
        joints: joints.to_vec(),
    };
    let motions: Vec<_> = clips
        .iter()
        .zip(sampled)
        .map(|(clip, (seconds, poses))| Motion {
            name: &clip.name,
            seconds: *seconds,
            poses,
        })
        .collect();
    let file = model.figure.as_ref();
    let stances = stances(&model.clip_names(), file);
    match find(&skeleton, vertices, &motions, (&chosen, &stances), file) {
        Ok(crate::figure::Found { set, slides, notes }) => {
            let pace = |&(clip, _): &(usize, Use)| {
                let name = &clips[clip].name;
                let own = title(name);
                let goes = |l: &&LoopRecord| l.role().goes() && !l.reversed();
                let mut gaits = set.loops.iter().filter(goes);
                let gait = gaits.find(|record| record.name() == own)?;
                Some((name.clone(), gait.own_speed()))
            };
            Some(Gaits {
                paces: chosen.iter().filter_map(pace).collect(),
                set,
                missing: None,
                uses: chosen,
                slides,
                notes,
                names: skeleton.names,
            })
        }
        Err(reason) => Some(Gaits {
            set: standing(&skeleton, &motions, &chosen).ok()?,
            paces: BTreeMap::new(),
            uses: chosen,
            slides: BTreeMap::new(),
            notes: Vec::new(),
            names: skeleton.names,
            missing: Some(match reason {
                // Its maker reads this, and never named a locomotion set.
                CookError::Source(why) => match why.strip_prefix("locomotion: ") {
                    Some(why) => why.to_owned(),
                    None => why,
                },
                other => other.to_string(),
            }),
        }),
    }
}

/// The skeleton in its bind pose.
struct Bound {
    /// Model space of each joint at rest.
    worlds: Vec<Mat4>,
    /// What moves each skin's vertices into the space the first skin of its joints was bound in.
    fits: BTreeMap<usize, Mat4>,
}

fn joints(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    layout: &Layout,
    notes: &mut Vec<String>,
) -> Result<(Vec<Joint>, Bound), CookError> {
    let mut binds = BTreeMap::<usize, Mat4>::new();
    let mut fits = BTreeMap::new();
    let nodes: Vec<_> = document.nodes().collect();
    for (node, ..) in &layout.meshes {
        let Some(skin) = nodes[*node].skin() else {
            continue;
        };
        if fits.contains_key(&skin.index()) {
            continue;
        }
        let matrices = inverse_binds(&skin, buffers)?;
        // Skins may bind the same joints from different places, as two meshes with different
        // origins do. The later one is moved to where the first was.
        let fit = skin
            .joints()
            .zip(&matrices)
            .find_map(|(joint, inverse)| Some(*binds.get(&joint.index())? * *inverse))
            .unwrap_or(Mat4::IDENTITY);
        for (joint, inverse) in skin.joints().zip(&matrices) {
            let bind = fit * inverse.inverse();
            let known = binds.entry(joint.index()).or_insert(bind);
            if !known.abs_diff_eq(bind, SKEW * known.w_axis.length().max(1.0)) {
                notes.push(format!(
                    "two skins bind the joint {} differently; the second may look bent. Bind both \
                     in one pose and export again",
                    label(&joint)
                ));
            }
        }
        fits.insert(skin.index(), fit);
    }
    let origin = Joint {
        identity: *ContentHash::of(b"origin").as_bytes(),
        parent: ROOT_PARENT,
        rest: JointTransform::IDENTITY,
        inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
    };
    let mut joints = vec![origin];
    let mut worlds = vec![Mat4::IDENTITY];
    for (index, bone) in layout.bones.iter().enumerate() {
        let above = worlds[bone.parent];
        let mut rest = bone.transform(bone.still, layout.parity(bone.parent));
        let bind = binds
            .get(&bone.node)
            .filter(|bind| bind.is_finite())
            .map(|bind| *bind * Mat4::from_scale(Vec3::splat(bone.parity)));
        if let Some(bind) = bind {
            let (scale, rotation, translation) =
                (above.inverse() * bind).to_scale_rotation_translation();
            if scale.is_finite() && rotation.is_finite() && translation.is_finite() {
                rest = JointTransform {
                    translation: translation.to_array(),
                    rotation: unit(rotation).to_array(),
                    scale: scale.abs().max(Vec3::splat(LEAST_SCALE)).to_array(),
                };
            }
        }
        let world = above * rest.matrix();
        if let Some(bind) = bind
            && !(world * bind.inverse()).abs_diff_eq(Mat4::IDENTITY, SKEW)
        {
            notes.push(format!(
                "the joint {} is bound skewed or mirrored, which Thrum cannot pose; it may look \
                 bent. Apply the armature's scale and export again",
                label(&nodes[bone.node])
            ));
        }
        joints.push(Joint {
            identity: *ContentHash::of(format!("{index} {}", bone.node).as_bytes()).as_bytes(),
            parent: u32::try_from(bone.parent).unwrap_or(u32::MAX),
            rest,
            inverse_bind: world.inverse().to_cols_array_2d(),
        });
        worlds.push(world);
    }
    Ok((joints, Bound { worlds, fits }))
}

fn label(node: &gltf::Node<'_>) -> String {
    node.name()
        .map_or_else(|| node.index().to_string(), |name| format!("'{name}'"))
}

fn inverse_binds(
    skin: &gltf::Skin<'_>,
    buffers: &[gltf::buffer::Data],
) -> Result<Vec<Mat4>, CookError> {
    let count = skin.joints().len();
    let reader = skin.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
    let matrices: Vec<Mat4> = reader.read_inverse_bind_matrices().map_or_else(
        || vec![Mat4::IDENTITY; count],
        |matrices| {
            matrices
                .map(|matrix| Mat4::from_cols_array_2d(&matrix))
                .collect()
        },
    );
    if matrices.len() < count || matrices.iter().any(|matrix| !matrix.is_finite()) {
        return Err(CookError::Source(
            "a glTF skin has too few or broken inverse bind matrices".into(),
        ));
    }
    Ok(matrices)
}

/// Every set of joints and weights of a primitive, one list for each vertex.
fn weights(
    primitive: &gltf::Primitive<'_>,
    buffers: &[gltf::buffer::Data],
    vertices: usize,
) -> Vec<Vec<(usize, f32)>> {
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
    let mut followed = vec![Vec::new(); vertices];
    for set in 0.. {
        let (Some(joints), Some(weights)) = (reader.read_joints(set), reader.read_weights(set))
        else {
            break;
        };
        for ((vertex, joints), weights) in followed
            .iter_mut()
            .zip(joints.into_u16())
            .zip(weights.into_f32())
        {
            let pairs = joints.map(usize::from).into_iter().zip(weights);
            vertex.extend(pairs.filter(|&(_, weight)| weight.is_finite() && weight > 0.0));
        }
    }
    followed
}

/// How each vertex of a skinned primitive is moved while the scene is at rest, or `None` when
/// `node` has no skin.
pub(crate) fn at_rest(
    document: &gltf::Gltf,
    node: &gltf::Node<'_>,
    primitive: &gltf::Primitive<'_>,
    buffers: &[gltf::buffer::Data],
    vertices: usize,
) -> Result<Option<Vec<Mat4>>, CookError> {
    let Some(skin) = node.skin() else {
        return Ok(None);
    };
    let mut worlds = BTreeMap::new();
    let mut open: Vec<_> = scene_nodes(document)
        .map(|node| (node, Mat4::IDENTITY))
        .collect();
    while let Some((node, above)) = open.pop() {
        let world = above * Mat4::from_cols_array_2d(&node.transform().matrix());
        worlds.insert(node.index(), world);
        open.extend(node.children().map(|child| (child, world)));
    }
    let palette: Vec<Mat4> = skin
        .joints()
        .zip(inverse_binds(&skin, buffers)?)
        .map(|(joint, inverse)| {
            let world = worlds.get(&joint.index()).copied();
            world.unwrap_or(Mat4::IDENTITY) * inverse
        })
        .collect();
    let blend = |followed: Vec<(usize, f32)>| {
        let total: f32 = followed.iter().map(|(_, weight)| weight).sum();
        let mut blended = Mat4::ZERO;
        for (joint, weight) in followed {
            blended += palette.get(joint).copied().unwrap_or(Mat4::IDENTITY) * (weight / total);
        }
        if total > 0.0 {
            blended
        } else {
            palette.first().copied().unwrap_or(Mat4::IDENTITY)
        }
    };
    Ok(Some(
        weights(primitive, buffers, vertices)
            .into_iter()
            .map(blend)
            .collect(),
    ))
}

/// One corner while the skin is welded: what it stores, and where its own material's maps are read.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Corner {
    vertex: SkinVertex,
    material_uv: [f32; 2],
}

/// The skin's product, whose submeshes are the runs of what the file's vertices became.
fn skin(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
    layout: &Layout,
    bound: &Bound,
    binding: &[[u8; 32]; 1],
    notes: &mut Vec<String>,
) -> Result<(Vec<u8>, Became<SkinVertex>), CookError> {
    let nodes: Vec<_> = document.nodes().collect();
    let palette = bound.worlds.len();
    let mut report = AnimationCookReport::default();
    let mut corners = Vec::<Corner>::new();
    let mut indices = Vec::<u32>::new();
    let mut submeshes = Vec::new();
    let mut worn = Vec::new();
    let mut runs = Vec::new();
    for &(node, joint, offset) in &layout.meshes {
        let node = &nodes[node];
        let skin = node.skin();
        let slots: Vec<u32> = skin
            .iter()
            .flat_map(gltf::Skin::joints)
            .map(|slot| layout.joint_of.get(&slot.index()).copied().unwrap_or(0))
            .filter_map(|joint| u32::try_from(joint).ok())
            .collect();
        // Where the vertices are while the skeleton rests, and whether that mirrors them.
        let (place, mirrored) = if let Some(skin) = &skin {
            let fit = bound.fits.get(&skin.index()).copied();
            let fit = fit.unwrap_or(Mat4::IDENTITY);
            (fit, fit.determinant() < 0.0)
        } else {
            let mirror = Mat4::from_scale(Vec3::splat(layout.parity(joint)));
            let hung = mirror * offset;
            (bound.worlds[joint] * hung, hung.determinant() < 0.0)
        };
        let normals_by = crate::mesh::primitive::normal_matrix(Mat3::from_mat4(place));
        let own = u32::try_from(joint).unwrap_or(0);
        for primitive in node
            .mesh()
            .iter()
            .flat_map(gltf::Mesh::primitives)
            .filter(|primitive| primitive.mode() == gltf::mesh::Mode::Triangles)
        {
            let Some(part) = crate::mesh::primitive::Part::read(&primitive, buffers, model)? else {
                continue;
            };
            let mut followed = if skin.is_some() {
                weights(&primitive, buffers, part.positions.len())
            } else {
                vec![Vec::new(); part.positions.len()]
            };
            let base = u32::try_from(corners.len()).unwrap_or(u32::MAX);
            for (index, position) in part.positions.iter().enumerate() {
                let pairs = std::mem::take(&mut followed[index]);
                let (mut joints, shares): (Vec<u32>, Vec<f32>) = pairs
                    .into_iter()
                    .filter_map(|(slot, weight)| Some((*slots.get(slot)?, weight)))
                    .unzip();
                let shares = if joints.is_empty() {
                    joints.push(slots.first().copied().unwrap_or(own));
                    vec![1.0]
                } else {
                    shares
                };
                let (joints, weights) = influences(&joints, &shares, palette, &mut report)
                    .map_err(|reason| CookError::Source(format!("glTF skin: {reason}")))?;
                let normal = normals_by * Vec3::from(part.normals[index]);
                let vertex = SkinVertex {
                    position: place.transform_point3(Vec3::from(*position)).to_array(),
                    normal: normal.normalize_or(Vec3::Y).to_array(),
                    uv: part.uvs[index],
                    joints,
                    weights,
                };
                corners.push(Corner {
                    vertex,
                    material_uv: part.material_uvs[index],
                });
            }
            let start = indices.len();
            for &[a, b, c] in part.indices.as_chunks::<3>().0 {
                let triangle = if mirrored { [a, c, b] } else { [a, b, c] };
                indices.extend(triangle.map(|corner| corner + base));
            }
            submeshes.push(Submesh {
                index_offset: u32::try_from(start).unwrap_or(u32::MAX),
                index_count: u32::try_from(indices.len() - start).unwrap_or(u32::MAX),
                ..Submesh::default()
            });
            worn.push(part.material);
            runs.push(Run {
                node: node.index(),
                primitive: primitive.index(),
                count: part.positions.len(),
            });
        }
    }
    if report.max_dropped_skin_weight > 0.05 {
        notes.push(
            "some of its vertices follow more than four joints; Thrum keeps the four strongest"
                .into(),
        );
    }
    let (unique, remap) = meshopt::generate_vertex_remap(&corners, Some(&indices));
    let whole = std::mem::take(&mut corners);
    let mut corners = meshopt::remap_vertex_buffer(&whole, unique, &remap);
    let mut indices = meshopt::remap_index_buffer(Some(&indices), unique, &remap);
    for part in &submeshes {
        let range = part.index_offset as usize..(part.index_offset + part.index_count) as usize;
        meshopt::optimize_vertex_cache_in_place(&mut indices[range], corners.len());
    }
    let whole = whole.iter().map(|corner| corner.vertex);
    let became = Became::follow(runs, whole, (unique, &remap), &indices);
    meshopt::optimize_vertex_fetch_in_place(&mut indices, &mut corners);
    let vertices: Vec<_> = corners.iter().map(|corner| corner.vertex).collect();
    let material_uvs = crate::material::stored_uvs(
        vertices.iter().map(|vertex| vertex.uv),
        corners.iter().map(|corner| corner.material_uv).collect(),
    );
    let bytes = ContainerWriter::new(SKIN_MAGIC)
        .section(*b"BIND", binding)
        .section(*b"VERT", &vertices)
        .section(*b"INDX", &indices)
        .section(mesh_tag::SUBMESHES, &submeshes)
        .materials(model.table(worn)?.as_ref(), &material_uvs)
        .finish();
    Ok((bytes, became))
}

/// How long each clip of `model` plays.
pub(crate) fn seconds(
    document: &gltf::Gltf,
    buffers: &[gltf::buffer::Data],
    model: &Model,
) -> Result<Vec<f32>, CookError> {
    if model.clips.is_empty() {
        return Ok(Vec::new());
    }
    let layout = Layout::read(document, &model.clips);
    let lenders = borrowed::lenders(model, document, &layout)?;
    let tracks = |clip| tracks_of(document, buffers, &layout, &lenders, clip);
    let clips = model.clips.iter();
    Ok(clips.map(|clip| span(&tracks(clip)).1).collect())
}

#[cfg(test)]
mod tests;
