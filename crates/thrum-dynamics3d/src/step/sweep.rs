//! Bodies that cover more ground in a tick than the gap before them.
//!
//! A contact is found before its two shapes meet, so that the solver can stop them at the
//! surface and no wall is too thin. Found from where the tick starts, though, it is a plane
//! through the nearest corner, and a ball thrown past the corner of a crate would strike a plane
//! that is not there. So a pair whose gap the tick would close is swept: it gets the contact of
//! the place where it meets, or none if it passes.
//!
use super::input::{SPECULATIVE, Settings};
use crate::{Body, BodyKind};
use thrum_core::profile::Number as N;
use thrum_sim3d::{ContactManifold, Shape, SweepGap, Vector3, contact_manifold, sweep};

/// Most of a shape's width that is taken off it to sweep it.
const SLIM: N = N::literal(0.5);

/// A contact, and how far the first shape moves before the two meet.
pub(super) struct Meeting {
    pub(super) manifold: ContactManifold,
    pub(super) shift: Vector3,
}

impl Meeting {
    /// The contact with each gap measured from where the tick starts.
    pub(super) fn at_start(&self) -> ContactManifold {
        let mut manifold = self.manifold;
        let closing = self.shift.dot(manifold.normal);
        for point in &mut manifold.points[..usize::from(manifold.count)] {
            point.separation = point.separation + closing;
        }
        manifold
    }
}

/// How far a body would go this tick and for a time past its end, if it met nothing.
pub(super) fn travel(body: &Body, settings: &Settings, past: N) -> Vector3 {
    let mut motion = body.linear;
    if body.kind() == BodyKind::Dynamic {
        let (force, _) = body.applied();
        let push = force * body.inverse_mass() + settings.gravity * body.gravity_scale;
        motion = motion + push * settings.tick;
    }
    motion * (settings.tick + past)
}

/// The contact between two shapes within `margin` of each other, the first moving by `motion`
/// this tick as the second sees it. None when they pass each other.
///
/// `judge` corrects a found contact for what stands around the second shape, given the first
/// where the contact was found.
pub(super) fn meet(
    first: Shape,
    second: Shape,
    margin: N,
    motion: Vector3,
    judge: impl Fn(ContactManifold, Shape) -> ContactManifold,
) -> Option<Meeting> {
    let find = |first: Shape| {
        let found = contact_manifold(first, second, margin).ok()?;
        Some(judge(found, first)).filter(|manifold| !manifold.is_empty())
    };
    let manifold = find(first)?;
    let standing = Meeting {
        manifold,
        shift: Vector3::ZERO,
    };
    let gap = manifold
        .points()
        .iter()
        .map(|point| point.separation)
        .fold(margin, N::min);
    if gap <= SPECULATIVE || motion.dot(manifold.normal) <= gap {
        return Some(standing);
    }
    // A sweep that the world's edge refuses says nothing, so the contact stands.
    let Ok(swept) = sweep(slim(first), motion, second, SweepGap::Tolerance) else {
        return Some(standing);
    };
    let shift = motion * swept?.fraction;
    find(first.translated(shift)).map(|manifold| Meeting { manifold, shift })
}

/// A shape less the gap at which a sweep stops, so that it stops where the whole shape touches
/// and lets through one that passes by a hair.
fn slim(shape: Shape) -> Shape {
    let gap = SweepGap::Tolerance.units();
    let slimmed = |width: N| width - gap.min(width * SLIM);
    match shape {
        Shape::Sphere { center, radius } => Shape::Sphere {
            center,
            radius: slimmed(radius),
        },
        Shape::Capsule { ends, radius } => Shape::Capsule {
            ends,
            radius: slimmed(radius),
        },
        Shape::Cuboid { center, half_edges } => Shape::Cuboid {
            center,
            half_edges: half_edges.map(|edge| {
                let width = edge.length();
                edge * (slimmed(width) / width)
            }),
        },
        Shape::Hull { hull, center, axes } => {
            let width = shape.inner_radius();
            Shape::Hull {
                hull,
                center,
                axes: axes.map(|axis| axis * (slimmed(width) / width)),
            }
        }
        Shape::Triangle { .. } => shape,
    }
}
