//! Mesh-space caster bounds and their projections over one simulation tick.

use crate::abi::InstanceRecord;
use crate::features::shadow::bounds::ShadowBounds;
use crate::synthetic::mesh_arena::row::MeshRow;
use glam::{Vec3, Vec4};

/// A caster's local bounding box: the unit cube for legacy scenes, or the
/// selected arena mesh's bounds. Fits and containment transform it by the
/// instance basis, so every Sun cascade and the height layer see the caster's
/// actual extent, on screen or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::synthetic) struct CasterBox {
    pub(in crate::synthetic) center: [f32; 3],
    pub(in crate::synthetic) half: [f32; 3],
    pub(in crate::synthetic) cast_width: f32,
}

impl CasterBox {
    pub(in crate::synthetic) const UNIT: Self = Self {
        center: [0.0; 3],
        half: [1.0; 3],
        cast_width: 2.0,
    };

    pub(in crate::synthetic) fn from_mesh(row: &MeshRow) -> Self {
        let [minimum, maximum] = row.bounds;
        Self {
            center: std::array::from_fn(|axis| minimum[axis].midpoint(maximum[axis])),
            half: std::array::from_fn(|axis| (maximum[axis] - minimum[axis]) * 0.5),
            cast_width: row.cast_width,
        }
    }

    /// The farthest the box reaches from its instance's origin on each axis.
    pub(in crate::synthetic) fn axis_reach(self) -> [f32; 3] {
        std::array::from_fn(|axis| self.center[axis].abs() + self.half[axis])
    }

    pub(in crate::synthetic) fn world_cast_width(local: f32, instance: &InstanceRecord) -> f32 {
        let scale = instance.current[..3]
            .iter()
            .map(|column| Vec4::from_array(*column).truncate().length())
            .fold(f32::INFINITY, f32::min);
        local * scale
    }

    /// The ball a turning or scaling box stays inside all tick, around its
    /// instance's origin, or `None` for a box that only moves. Turning a basis
    /// changes no length in it, so the row's two stored shapes bound every one
    /// between them.
    pub(in crate::synthetic) fn swept(self, instance: &InstanceRecord) -> Option<f32> {
        instance.basis_blends().then(|| {
            let side = self.axis_reach();
            // The farthest corner, exact for a box without shear.
            let reach = |model: &[[f32; 4]; 4]| {
                let [x, y, z] = std::array::from_fn(|axis| {
                    Vec4::from_array(model[axis]).truncate() * side[axis]
                });
                let square = x.length_squared() + y.length_squared() + z.length_squared();
                (square + 2.0 * (x.dot(y).abs() + y.dot(z).abs() + z.dot(x).abs())).sqrt()
            };
            reach(&instance.current).max(reach(&instance.previous))
        })
    }

    /// The box in the world that holds all of it at every moment of the tick, or `None` for a row
    /// that casts nothing.
    pub(super) fn world(self, instance: &InstanceRecord) -> Option<ShadowBounds> {
        if !instance.casts_shadow() {
            return None;
        }
        self.filled(instance)
    }

    /// The box in the world that holds a row at every moment of the tick, whether or not it casts.
    pub(in crate::synthetic) fn filled(self, instance: &InstanceRecord) -> Option<ShadowBounds> {
        if !instance.is_active() {
            return None;
        }
        let vector = |row: &[f32; 4]| Vec3::new(row[0], row[1], row[2]);
        let (half, offset) = if let Some(reach) = self.swept(instance) {
            (Vec3::splat(reach), Vec3::ZERO)
        } else {
            let [x, y, z, _] = &instance.current;
            let (x, y, z) = (vector(x), vector(y), vector(z));
            (
                x.abs() * self.half[0] + y.abs() * self.half[1] + z.abs() * self.half[2],
                x * self.center[0] + y * self.center[1] + z * self.center[2],
            )
        };
        let [from, to] =
            [&instance.previous[3], &instance.current[3]].map(|at| vector(at) + offset);
        ShadowBounds::new(
            (from.min(to) - half).to_array(),
            (from.max(to) + half).to_array(),
        )
    }

    /// The box's half-extent along `axis` and its centre at each translation
    /// endpoint, both in world units. The unit box reproduces the legacy cube
    /// arithmetic exactly. A turning or scaling box counts as its
    /// [swept](Self::swept) ball, so the bounds hold at every presentation alpha.
    pub(in crate::synthetic) fn along(
        self,
        axis: Vec3,
        instance: &InstanceRecord,
        swept: Option<f32>,
    ) -> (f32, [Vec3; 2]) {
        if let Some(reach) = swept {
            let centers = [instance.previous[3], instance.current[3]]
                .map(|center| Vec4::from_array(center).truncate());
            return (reach * axis.length(), centers);
        }
        // Written out: this runs for every instance and cascade, and an unoptimised build pays for each closure.
        let [x, y, z, current] = &instance.current;
        let vector = |row: &[f32; 4]| Vec3::new(row[0], row[1], row[2]);
        let (x, y, z) = (vector(x), vector(y), vector(z));
        let extent = self.half[0] * axis.dot(x).abs()
            + self.half[1] * axis.dot(y).abs()
            + self.half[2] * axis.dot(z).abs();
        let offset = x * self.center[0] + y * self.center[1] + z * self.center[2];
        let centers = [
            vector(&instance.previous[3]) + offset,
            vector(current) + offset,
        ];
        (extent, centers)
    }
}

pub(in crate::synthetic) fn caster_box(boxes: Option<&[CasterBox]>, slot: usize) -> CasterBox {
    boxes
        .and_then(|boxes| boxes.get(slot).copied())
        .unwrap_or(CasterBox::UNIT)
}
