//! One contribution can offer geometry to either ray provider. Each receiver
//! records only the placements that can be traced by its provider.
use crate::synthetic::raytrace::{
    compute::shape::RayShape, motion::RayMotion, normals::RayNormals,
};

#[cfg(all(feature = "creation-counters", target_os = "macos"))]
pub(crate) mod build_probe;
pub(crate) mod structure;

/// Ray instance mask bit 0: casts shadows (Sun and lamps).
pub const RAY_MASK_CAST_SHADOW: u8 = 0b001;
/// Ray instance mask bit 1: occludes traced ambient light.
pub const RAY_MASK_OCCLUDE_AMBIENT: u8 = 0b010;
/// Ray instance mask bit 2: visible to radiance-at-a-hit reflection rays.
pub const RAY_MASK_REFLECTED: u8 = 0b100;
/// All three ray instance mask bits set for ordinary opaque geometry.
pub const RAY_MASK_OPAQUE: u8 =
    RAY_MASK_CAST_SHADOW | RAY_MASK_OCCLUDE_AMBIENT | RAY_MASK_REFLECTED;
/// Offered beside the mask bits and no bit of a ray's mask: the placement is somebody who carries a lamp, or
/// is worn or held by them. The lamp they stand round ([`Carrier`](crate::synthetic::Carrier)) shines
/// through it.
pub const RAY_OF_CARRIER: u8 = 0b1000;
/// Default linear reflection colour (mid-grey) for a ray instance that supplies none.
pub const DEFAULT_REFLECTION_COLOUR: [f32; 3] = [0.5, 0.5, 0.5];

pub(crate) struct ContributedHit {
    pub(crate) color: [f32; 3],
    pub(crate) normals: Option<RayNormals>,
    pub(crate) motion: RayMotion,
}

pub(crate) struct ContributedShape {
    pub(crate) shape: RayShape,
    pub(crate) transform: [f32; 12],
    pub(crate) mask: u8,
    pub(crate) color: [f32; 3],
    pub(crate) motion: RayMotion,
}

/// Receives opaque placements for the rays of the current scene.
///
/// A scene is traced by hardware or by a shader, as [`crate::contribution::SceneSurface::ray_demand`] and
/// [`crate::contribution::SceneSurface::ray_shape_demand`] say. What is offered for the other of the two is ignored.
pub struct RayInstances<'a>(pub(crate) RayReceiver<'a>);

pub(crate) enum RayReceiver<'a> {
    Structure(StructureInstances<'a>),
    Shapes(&'a mut Vec<ContributedShape>),
}

pub(crate) struct StructureInstances<'a> {
    pub(crate) entries: &'a mut Vec<Option<wgpu::TlasInstance>>,
    pub(crate) hit_entries: Option<&'a mut Vec<ContributedHit>>,
    pub(crate) next_identity: u32,
    /// What lamps are carried by, by identity, with its place.
    pub(crate) carried: Vec<(u32, [f32; 3])>,
    pub(crate) limit: usize,
    pub(crate) overflowed: bool,
}

impl RayInstances<'_> {
    /// Offer one placement of `mesh` using its row-major affine world transform.
    /// Bit 0 enables shadow casting and bit 1 enables ambient light occlusion.
    /// Set both for ordinary opaque geometry, regardless of enabled light effects.
    /// In a scene with radiance at a hit enabled, this marks the instance reflected
    /// (bit 2) with the default mid-grey reflection colour.
    pub fn offer(&mut self, mesh: &wgpu::Blas, transform: [f32; 12], mask: u8) {
        let reflected_mask = match &self.0 {
            RayReceiver::Structure(structure) if structure.hit_entries.is_some() => {
                (mask & 0b11) | RAY_MASK_REFLECTED
            }
            _ => mask & 0b11,
        };
        self.offer_reflected(mesh, [transform; 2], reflected_mask, None, None);
    }

    /// Offer one placement with explicit reflection mask (bit 2), [`RAY_OF_CARRIER`], linear reflection
    /// colour (mid-grey when `None`) and object-space triangle normals for radiance at a hit.
    /// The second transform is where it stood in the last picture. What passes by too fast then leaves
    /// no light behind, and where a door goes the light follows it sooner.
    ///
    /// In a scene without radiance at a hit, bit 2, `reflection_colour`, `normals` and where it stood
    /// are ignored so non-reflection scenes remain unchanged.
    pub fn offer_reflected(
        &mut self,
        mesh: &wgpu::Blas,
        [transform, before]: [[f32; 12]; 2],
        mask: u8,
        reflection_colour: Option<[f32; 3]>,
        normals: Option<&RayNormals>,
    ) {
        let RayReceiver::Structure(structure) = &mut self.0 else {
            return;
        };
        if structure.entries.len() == structure.limit {
            structure.overflowed = true;
            return;
        }
        let effective_mask = if let Some(hits) = &mut structure.hit_entries {
            hits.push(ContributedHit {
                color: reflection_colour.unwrap_or(DEFAULT_REFLECTION_COLOUR),
                normals: normals.cloned(),
                motion: RayMotion::between(&before, &transform),
            });
            mask & RAY_MASK_OPAQUE
        } else {
            mask & 0b11
        };
        structure.entries.push(Some(wgpu::TlasInstance::new(
            mesh,
            transform,
            structure.next_identity,
            effective_mask,
        )));
        if mask & RAY_OF_CARRIER != 0 {
            let foot = [3, 7, 11].map(|row| transform[row]);
            structure.carried.push((structure.next_identity, foot));
        }
        structure.next_identity += 1;
    }

    /// Offer one placement of a mesh for a shader to trace, by its row-major affine world
    /// transforms, with the masks and the reflection colour of [`Self::offer_reflected`].
    pub fn offer_shape(
        &mut self,
        shape: &RayShape,
        [transform, before]: [[f32; 12]; 2],
        mask: u8,
        reflection_colour: Option<[f32; 3]>,
    ) {
        if let RayReceiver::Shapes(shapes) = &mut self.0 {
            shapes.push(ContributedShape {
                shape: shape.clone(),
                transform,
                mask: mask & RAY_MASK_OPAQUE,
                color: reflection_colour.unwrap_or(DEFAULT_REFLECTION_COLOUR),
                motion: RayMotion::between(&before, &transform),
            });
        }
    }
}
