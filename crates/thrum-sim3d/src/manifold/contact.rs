//! Contact points and the feature identities carried from one tick to the next.
use crate::Vector3;
use thrum_core::profile::Number;

/// One contact point in a 3D [`ContactManifold`] between two shapes `A` and `B`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ManifoldPoint {
    /// World-space contact point on the interface between `A` and `B`.
    pub point: Vector3,
    /// Signed separation along [`ContactManifold::normal`]: negative when overlapping,
    /// positive when separated within the requested margin.
    pub separation: Number,
    /// Deterministic feature identity matching the same geometric contact across ticks.
    pub feature: u32,
}

/// Up to four contact points between two shapes `A` and `B`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContactManifold {
    /// Outward unit normal pointing from `A` toward `B`, or zero when empty.
    pub normal: Vector3,
    /// Number of valid points in [`Self::points`], from `0` to `4`.
    pub count: u8,
    /// Contact points occupying `..usize::from(self.count)`.
    pub points: [ManifoldPoint; 4],
}

impl ContactManifold {
    /// Active contact points.
    #[must_use]
    pub fn points(&self) -> &[ManifoldPoint] {
        &self.points[..usize::from(self.count)]
    }

    /// The same contact with its two shapes named the other way round.
    #[must_use]
    pub fn flipped(self) -> Self {
        flip_manifold(self)
    }

    /// Whether no contact point lies within the requested margin.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

pub(super) fn pack_feature(tag: u8, feat_a: u16, feat_b: u16) -> u32 {
    (u32::from(tag & 0x0F) << 28) | (u32::from(feat_a & 0x3FFF) << 14) | u32::from(feat_b & 0x3FFF)
}

fn swap_feature(feature: u32) -> u32 {
    let tag = feature >> 28;
    let a = (feature >> 14) & 0x3FFF;
    let b = feature & 0x3FFF;
    (tag << 28) | (b << 14) | a
}

fn flip_manifold(mut m: ContactManifold) -> ContactManifold {
    if m.count == 0 {
        return m;
    }
    m.normal = -m.normal;
    for pt in &mut m.points[..usize::from(m.count)] {
        pt.feature = swap_feature(pt.feature);
    }
    m
}

pub(super) fn single_point_manifold(
    normal: Vector3,
    point: Vector3,
    separation: Number,
    feature: u32,
) -> ContactManifold {
    let mut m = ContactManifold {
        normal,
        count: 1,
        points: [ManifoldPoint::default(); 4],
    };
    m.points[0] = ManifoldPoint {
        point,
        separation,
        feature,
    };
    m
}
