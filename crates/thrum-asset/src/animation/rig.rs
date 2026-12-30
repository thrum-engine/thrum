//! On-disk rig records and the checks for admitting each part against one joint palette.
use std::collections::HashSet;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

use crate::container::Container;
use crate::layout::{Submesh, material_tag, mesh_tag};
use crate::{AssetError, ContentHash, ProductBytes};

/// Container magic for a skeleton.
pub const SKELETON_MAGIC: [u8; 8] = *b"THRIG001";
/// Container magic for a skin.
pub const SKIN_MAGIC: [u8; 8] = *b"THSKN001";
/// Container magic for a clip.
pub const CLIP_MAGIC: [u8; 8] = *b"THCLP001";
/// Parent sentinel. Palette index zero is the sole root.
pub const ROOT_PARENT: u32 = u32::MAX;
/// Portable palette limit.
pub const MAX_JOINTS: usize = 256;

/// Local translation, unit rotation in XYZW order, and positive scale.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct JointTransform {
    /// Translation relative to the parent.
    pub translation: [f32; 3],
    /// Local orientation.
    pub rotation: [f32; 4],
    /// Local stretch.
    pub scale: [f32; 3],
}

impl JointTransform {
    /// Identity local transform.
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// Parent-relative matrix.
    #[must_use]
    pub fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::from_array(self.scale),
            Quat::from_array(self.rotation).normalize(),
            Vec3::from_array(self.translation),
        )
    }

    pub(super) fn interpolate(self, to: Self, fraction: f32) -> Self {
        let start = Quat::from_array(self.rotation).normalize();
        let end = Quat::from_array(to.rotation).normalize();
        Self {
            translation: Vec3::from(self.translation)
                .lerp(Vec3::from(to.translation), fraction)
                .into(),
            rotation: start.slerp(end, fraction).to_array(),
            scale: Vec3::from(self.scale)
                .lerp(Vec3::from(to.scale), fraction)
                .into(),
        }
    }

    pub(super) fn valid(self) -> bool {
        Vec3::from(self.translation).is_finite()
            && Vec3::from(self.scale).is_finite()
            && Vec3::from(self.scale).min_element() >= 0.0001
            && (Quat::from_array(self.rotation).length_squared() - 1.0).abs() <= 0.0001
    }
}

pub(super) fn ground_forward(rotation: Quat) -> Vec3 {
    let forward = rotation * Vec3::X;
    Vec3::new(forward.x, 0.0, forward.z)
}

/// One ordered joint. Its stable authored identity is hashed separately from its palette slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Joint {
    /// BLAKE3 of the authored joint identity.
    pub identity: [u8; 32],
    /// Earlier joint in this palette, except at the root.
    pub parent: u32,
    /// Parent-relative rest transform.
    pub rest: JointTransform,
    /// Inverse model-space bind transform.
    pub inverse_bind: [[f32; 4]; 4],
}

/// Vertex and its four normalized influences, in one GPU-ready record.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SkinVertex {
    /// Bind position.
    pub position: [f32; 3],
    /// Bind normal.
    pub normal: [f32; 3],
    /// Material texture coordinates.
    pub uv: [f32; 2],
    /// Ordered palette indices. Unused slots have index zero.
    pub joints: [u32; 4],
    /// Nonnegative weights summing to one.
    pub weights: [f32; 4],
}

/// An immutable skeleton whose exact ordered records determine its binding identity.
#[derive(Debug)]
pub struct Skeleton {
    bytes: ProductBytes,
    joints: Range<usize>,
    binding: ContentHash,
}

impl Skeleton {
    /// Admit a hierarchy and verify each inverse bind against the ordered rest pose.
    ///
    /// # Errors
    /// Refuses a broken hierarchy, repeated identity or inconsistent transform.
    pub fn open(bytes: ProductBytes) -> Result<Self, AssetError> {
        let c = Container::parse(&bytes, SKELETON_MAGIC)?;
        let joints = c.range::<Joint>(*b"JNTS")?;
        let records = c.slice::<Joint>(*b"JNTS")?;
        validate_joints(records)?;
        let binding = ContentHash::of(&bytes[joints.clone()]);
        Ok(Self {
            bytes,
            joints,
            binding,
        })
    }

    /// Lay out a skeleton product from its ordered joints. The cooker writes skeletons this
    /// way, and a test may build one without it. [`Skeleton::open`] checks the result.
    #[must_use]
    pub fn encode(joints: &[Joint]) -> Vec<u8> {
        crate::container::write(
            SKELETON_MAGIC,
            &[crate::container::section(*b"JNTS", joints)],
        )
    }

    /// Content identity of joint identities, palette order, parentage and bind transforms.
    #[must_use]
    pub fn binding(&self) -> ContentHash {
        self.binding
    }

    /// Ordered palette records.
    #[must_use]
    pub fn joints(&self) -> &[Joint] {
        bytemuck::cast_slice(&self.bytes[self.joints.clone()])
    }
}

fn validate_joints(joints: &[Joint]) -> Result<(), AssetError> {
    if joints.is_empty() || joints.len() > MAX_JOINTS {
        return Err(AssetError::Malformed("skeleton joint count"));
    }
    let mut ids = HashSet::with_capacity(joints.len());
    let mut global = Vec::with_capacity(joints.len());
    for (index, joint) in joints.iter().enumerate() {
        let parent = joint.parent as usize;
        if !ids.insert(joint.identity)
            || !joint.rest.valid()
            || if index == 0 {
                joint.parent != ROOT_PARENT
            } else {
                parent >= index
            }
        {
            return Err(AssetError::Malformed(
                "skeleton hierarchy, identity or rest transform",
            ));
        }
        let world = if index == 0 {
            Mat4::IDENTITY
        } else {
            global[parent]
        } * joint.rest.matrix();
        let identity = world * Mat4::from_cols_array_2d(&joint.inverse_bind);
        if !identity.is_finite() || !identity.abs_diff_eq(Mat4::IDENTITY, 0.002) {
            return Err(AssetError::Malformed("skeleton inverse bind"));
        }
        global.push(world);
    }
    Ok(())
}

/// Immutable skin geometry and its declared skeleton binding.
#[derive(Debug)]
pub struct Skin {
    bytes: ProductBytes,
    vertices: Range<usize>,
    indices: Range<usize>,
    submeshes: Vec<Submesh>,
    material_uvs: Option<Range<usize>>,
    binding: ContentHash,
}

impl Skin {
    /// Check geometry and normalization. Palette range is checked at assembled draw admission.
    ///
    /// # Errors
    /// Refuses malformed geometry, non-finite attributes or invalid weights.
    pub fn open(bytes: ProductBytes) -> Result<Self, AssetError> {
        let c = Container::parse(&bytes, SKIN_MAGIC)?;
        let vertices = c.range::<SkinVertex>(*b"VERT")?;
        let indices = c.range::<u32>(*b"INDX")?;
        let mut submeshes = c.slice_or_empty::<Submesh>(mesh_tag::SUBMESHES)?.to_vec();
        if submeshes.is_empty() {
            submeshes.push(Submesh {
                index_count: u32::try_from(indices.len() / size_of::<u32>())
                    .map_err(|_| AssetError::Malformed("skin triangle indices"))?,
                ..Submesh::default()
            });
        }
        let material_uvs = c.range_or_empty::<[f32; 2]>(material_tag::UV)?;
        let binding = ContentHash::from_bytes(*c.one::<[u8; 32]>(*b"BIND")?);
        let skin = Self {
            bytes,
            vertices,
            indices,
            submeshes,
            material_uvs,
            binding,
        };
        if skin.vertices().is_empty()
            || skin.indices().is_empty()
            || !skin.indices().len().is_multiple_of(3)
            || skin
                .indices()
                .iter()
                .any(|&i| i as usize >= skin.vertices().len())
        {
            return Err(AssetError::Malformed("skin triangle indices"));
        }
        if skin.material_uvs().is_some_and(|uvs| {
            uvs.len() != skin.vertices().len() || !uvs.as_flattened().iter().all(|x| x.is_finite())
        }) {
            return Err(AssetError::Malformed("skin material texture coordinates"));
        }
        let mut covered = 0_usize;
        for submesh in &skin.submeshes {
            if submesh.index_offset as usize != covered || !submesh.index_count.is_multiple_of(3) {
                return Err(AssetError::Malformed("skin submesh range"));
            }
            covered += submesh.index_count as usize;
        }
        if covered != skin.indices().len() {
            return Err(AssetError::Malformed("skin submesh range"));
        }
        for v in skin.vertices() {
            if !v
                .position
                .iter()
                .chain(&v.normal)
                .chain(&v.uv)
                .all(|x| x.is_finite())
                || Vec3::from(v.normal).length_squared() < 0.0001
                || v.weights
                    .iter()
                    .zip(v.joints)
                    .any(|(&w, j)| !w.is_finite() || w < 0.0 || (w == 0.0 && j != 0))
                || (v.weights.iter().sum::<f32>() - 1.0).abs() > 0.00001
            {
                return Err(AssetError::Malformed(
                    "skin attributes or influence weights",
                ));
            }
        }
        Ok(skin)
    }

    /// GPU vertex records.
    #[must_use]
    pub fn vertices(&self) -> &[SkinVertex] {
        bytemuck::cast_slice(&self.bytes[self.vertices.clone()])
    }

    /// Triangle indices.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        bytemuck::cast_slice(&self.bytes[self.indices.clone()])
    }

    /// Index ranges, one per source primitive, covering every triangle in order. A skin has no
    /// meshlets, so those fields are zero.
    #[must_use]
    pub fn submeshes(&self) -> &[Submesh] {
        &self.submeshes
    }

    /// The model's own materials, as [`crate::MeshProduct::materials`].
    ///
    /// # Errors
    /// Refuses a material table that does not cover the submeshes or holds invalid values.
    pub fn materials(&self) -> Result<crate::ModelMaterials, AssetError> {
        let c = Container::parse(&self.bytes, SKIN_MAGIC)?;
        crate::ModelMaterials::read(&c, self.submeshes.len())
    }

    /// Texture coordinates of the model's own materials, as [`crate::MeshProduct::material_uvs`].
    #[must_use]
    pub fn material_uvs(&self) -> Option<&[[f32; 2]]> {
        self.material_uvs
            .clone()
            .map(|range| bytemuck::cast_slice(&self.bytes[range]))
    }

    /// Require the declared binding and validate every palette reference.
    ///
    /// # Errors
    /// Refuses a different binding or a vertex influence outside the selected palette.
    pub fn bind(&self, skeleton: &Skeleton) -> Result<(), AssetError> {
        if self.binding != skeleton.binding() {
            return Err(AssetError::Malformed("skin skeleton binding"));
        }
        if self.vertices().iter().any(|vertex| {
            vertex
                .joints
                .iter()
                .any(|&joint| joint as usize >= skeleton.joints().len())
        }) {
            return Err(AssetError::Malformed(
                "skin influence outside the selected palette",
            ));
        }
        Ok(())
    }
}

/// A looping clip with evenly spaced local poses in palette order. The last sample blends
/// to the first. Root convention zero is in-place only.
#[derive(Debug)]
pub struct Clip {
    bytes: ProductBytes,
    samples: Range<usize>,
    binding: ContentHash,
    joints: usize,
    duration: f32,
}

impl Clip {
    /// Open a clip, validating its range and local transforms.
    ///
    /// # Errors
    /// Refuses incomplete frames, unsupported root conventions or invalid transforms.
    pub fn open(bytes: ProductBytes) -> Result<Self, AssetError> {
        let c = Container::parse(&bytes, CLIP_MAGIC)?;
        let &[joints, duration, convention] = c.one::<[u32; 3]>(*b"META")?;
        let binding = ContentHash::from_bytes(*c.one::<[u8; 32]>(*b"BIND")?);
        let duration = f32::from_bits(duration);
        let joints = joints as usize;
        let samples = c.range::<JointTransform>(*b"POSE")?;
        let records = c.slice::<JointTransform>(*b"POSE")?;
        if convention != 0
            || !duration.is_finite()
            || duration <= 0.0
            || !(1..=MAX_JOINTS).contains(&joints)
            || records.is_empty()
            || !records.len().is_multiple_of(joints)
            || records.iter().any(|record| !record.valid())
        {
            return Err(AssetError::Malformed(
                "clip convention, samples or duration",
            ));
        }
        Ok(Self {
            bytes,
            samples,
            binding,
            joints,
            duration,
        })
    }

    /// Duration in seconds.
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// Joints in each frame.
    #[must_use]
    pub fn joints(&self) -> usize {
        self.joints
    }

    /// Pose samples, one complete ordered palette per frame.
    #[must_use]
    pub fn samples(&self) -> &[JointTransform] {
        bytemuck::cast_slice(&self.bytes[self.samples.clone()])
    }

    /// Admit this clip against the selected skeleton, without route translation or heading.
    ///
    /// # Errors
    /// Refuses a different ordered binding or a travelling root.
    pub fn bind(&self, skeleton: &Skeleton) -> Result<(), AssetError> {
        if self.binding != skeleton.binding() || self.joints != skeleton.joints().len() {
            return Err(AssetError::Malformed("clip skeleton binding"));
        }
        let rest = skeleton.joints()[0].rest;
        let route = |pose: JointTransform| {
            [pose.translation[0], pose.translation[2]].map(|value| {
                let bits = value.to_bits();
                if bits == (-0.0_f32).to_bits() {
                    0
                } else {
                    bits
                }
            })
        };
        let orientation = Quat::from_array(rest.rotation).normalize();
        // The root's local +X is forward. Compare its heading in the Y-up
        // ground plane, not the whole rotation. A vertical forward has no heading.
        let heading = ground_forward(orientation).normalize_or_zero();
        let keeps_heading = |root: Quat| {
            let direction = ground_forward(root);
            direction.dot(heading) > 0.000_01
                && direction.cross(heading).length() <= 0.000_01 * direction.length()
        };
        if self.samples().chunks_exact(self.joints).any(|frame| {
            let root = frame[0];
            route(root) != route(rest)
                || !keeps_heading(Quat::from_array(root.rotation).normalize())
        }) {
            return Err(AssetError::Malformed(
                "in-place clip carries route travel or heading",
            ));
        }
        Ok(())
    }
}
