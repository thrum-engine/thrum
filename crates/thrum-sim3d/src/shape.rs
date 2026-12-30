use thrum_core::profile::{Number, StateEncode};

use crate::{
    ConvexHull, DOMAIN_BOUND, QueryError, Vector3,
    convex::{near::core, solid::Solid},
    domain::{validate_extent, validate_point},
    tree::Bounds,
    vector::n,
};

/// Shapes accepted by the pair tests. A triangle is a two-sided surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A centre and a nonnegative radius.
    Sphere {
        /// Centre in world coordinates.
        center: Vector3,
        /// Radius in world units.
        radius: Number,
    },
    /// A segment thickened by a nonnegative radius.
    Capsule {
        /// Ends of the segment in world coordinates.
        ends: [Vector3; 2],
        /// Radius in world units.
        radius: Number,
    },
    /// An oriented box with mutually perpendicular nonzero half-edges.
    Cuboid {
        /// Centre in world coordinates.
        center: Vector3,
        /// The three half-edges. A zero edge collapses one dimension.
        half_edges: [Vector3; 3],
    },
    /// A solid with flat faces and no hollow.
    Hull {
        /// Its corners and faces, about the middle of its mass.
        hull: &'static ConvexHull,
        /// Where that middle is in world coordinates.
        center: Vector3,
        /// Where the hull's own axes point, each as long as the hull is sized along it.
        axes: [Vector3; 3],
    },
    /// A two-sided triangular surface.
    Triangle {
        /// Corners in world coordinates.
        corners: [Vector3; 3],
    },
}

impl Shape {
    /// Translate the shape using the same coordinate operations as a sweep.
    #[must_use]
    pub fn translated(self, displacement: Vector3) -> Self {
        match self {
            Self::Sphere { center, radius } => Self::Sphere {
                center: center + displacement,
                radius,
            },
            Self::Capsule { ends, radius } => Self::Capsule {
                ends: ends.map(|end| end + displacement),
                radius,
            },
            Self::Cuboid { center, half_edges } => Self::Cuboid {
                center: center + displacement,
                half_edges,
            },
            Self::Hull { hull, center, axes } => Self::Hull {
                hull,
                center: center + displacement,
                axes,
            },
            Self::Triangle { corners } => Self::Triangle {
                corners: corners.map(|corner| corner + displacement),
            },
        }
    }

    /// The unrounded corners about an origin, with the faces that join them.
    pub(crate) fn solid(self, origin: Vector3) -> Solid {
        match self {
            Self::Sphere { center, .. } => Solid::point(center - origin),
            Self::Capsule { ends, .. } => Solid::segment(ends.map(|end| end - origin)),
            Self::Cuboid { center, half_edges } => Solid::cuboid(center - origin, half_edges),
            Self::Hull { hull, center, axes } => Solid::hull(hull, center - origin, axes),
            Self::Triangle { corners } => Solid::triangle(corners.map(|at| at - origin)),
        }
    }

    /// Least and greatest corners of the axis-aligned box that encloses the shape.
    pub fn bounds(self) -> (Vector3, Vector3) {
        let bounds = self.envelope();
        (bounds.min, bounds.max)
    }

    pub(crate) fn envelope(self) -> Bounds {
        match self {
            Shape::Sphere { center, radius } => Bounds::point(center).widen(radius),
            Shape::Capsule {
                ends: [a, b],
                radius,
            } => Bounds::point(a).union(Bounds::point(b)).widen(radius),
            Shape::Cuboid { center, half_edges } => {
                let extent = half_edges
                    .into_iter()
                    .map(Vector3::abs)
                    .fold(Vector3::ZERO, |a, b| a + b);
                Bounds {
                    min: center - extent,
                    max: center + extent,
                }
            }
            Shape::Hull { .. } => {
                let solid = self.solid(Vector3::ZERO);
                let corners = solid.corners().iter().map(|&corner| Bounds::point(corner));
                corners
                    .reduce(Bounds::union)
                    .unwrap_or(Bounds::point(Vector3::ZERO))
            }
            Shape::Triangle { corners: [a, b, c] } => Bounds::point(a)
                .union(Bounds::point(b))
                .union(Bounds::point(c)),
        }
    }

    /// How far a hull or a box holds a ball about its middle, or zero for the other shapes.
    pub fn inner_radius(self) -> Number {
        let (Self::Hull { center, .. } | Self::Cuboid { center, .. }) = self else {
            return Number::ZERO;
        };
        let solid = self.solid(center);
        let heights = solid.faces().filter_map(|face| {
            let normal = solid.normal(face)?;
            Some(solid.corner(face[0]).dot(normal))
        });
        heights.reduce(Number::min).unwrap_or(Number::ZERO)
    }

    /// The middle and the half edges of the box round a hull, on the hull's own axes. Another shape
    /// gives the box round it on the world's.
    #[must_use]
    pub fn boxed(self) -> (Vector3, [Vector3; 3]) {
        let half = Number::ONE / n(2);
        let (low, high, center, axes) = if let Self::Hull { hull, center, axes } = self {
            (hull.low, hull.high, center, axes)
        } else {
            let (low, high) = self.bounds();
            (low, high, Vector3::ZERO, Vector3::AXES)
        };
        let [middle, extent] = [(low + high) * half, (high - low) * half];
        let along = |[x, y, z]: [Vector3; 3]| [x * extent.x, y * extent.y, z * extent.z];
        let middle = axes[0] * middle.x + axes[1] * middle.y + axes[2] * middle.z;
        (center + middle, along(axes))
    }

    /// The corner that is farthest along a direction. A round shape gives the middle of its end.
    #[must_use]
    pub fn farthest(self, along: Vector3) -> Vector3 {
        let from = self.reference();
        let solid = self.solid(from);
        from + solid.corners()[solid.farthest(along)]
    }

    /// The point of the shape without its radius that is nearest to another.
    #[must_use]
    pub fn nearest(self, at: Vector3) -> Vector3 {
        let point = Self::Sphere {
            center: at,
            radius: Number::ZERO,
        };
        core(&point.solid(at), &self.solid(at)).map_or(at, |[_, near]| at + near)
    }

    pub(crate) fn radius(self) -> Number {
        match self {
            Self::Sphere { radius, .. } | Self::Capsule { radius, .. } => radius,
            _ => Number::ZERO,
        }
    }

    pub(crate) fn reference(self) -> Vector3 {
        match self {
            Self::Sphere { center, .. }
            | Self::Cuboid { center, .. }
            | Self::Hull { center, .. } => center,
            Self::Capsule { ends, .. } => ends[0],
            Self::Triangle { corners } => corners[0],
        }
    }

    /// Distance down from the reference point to the lowest point of the shape.
    pub(crate) fn foot(self, up: Vector3) -> Number {
        match self {
            Self::Sphere { radius, .. } => radius,
            Self::Capsule {
                ends: [a, b],
                radius,
            } => radius + (a - b).dot(up).max(Number::ZERO),
            Self::Cuboid { half_edges, .. } => half_edges
                .into_iter()
                .fold(Number::ZERO, |reach, edge| reach + edge.dot(up).abs()),
            Self::Hull { center, .. } => self.solid(center).reach(-up),
            Self::Triangle { corners } => {
                corners.into_iter().fold(Number::ZERO, |reach, corner| {
                    reach.max((corners[0] - corner).dot(up))
                })
            }
        }
    }

    /// Outward normals of the flat faces that meet at a point on the surface. A triangle has two
    /// sides, so it gives both. A rounded shape has no flat face.
    pub(crate) fn rim_faces(self, point: Vector3) -> [Option<Vector3>; 6] {
        let mut faces = [None; 6];
        match self {
            Self::Sphere { .. } | Self::Capsule { .. } => {}
            Self::Triangle { corners: [a, b, c] } => {
                let normal = (b - a).cross(c - a).unit();
                faces[0] = normal;
                faces[1] = normal.map(|normal| -normal);
            }
            Self::Hull { center, .. } => {
                let solid = self.solid(center);
                let near = Number::ONE / n(256);
                let meets = solid.faces().filter_map(|face| {
                    let normal = solid.normal(face)?;
                    let height = (point - center - solid.corner(face[0])).dot(normal);
                    (height >= -near).then_some(normal)
                });
                for (slot, normal) in faces.iter_mut().zip(meets) {
                    *slot = Some(normal);
                }
            }
            Self::Cuboid { center, half_edges } => {
                let near = Number::ONE / n(256);
                for (axis, edge) in half_edges.into_iter().enumerate() {
                    let Some(normal) = edge.unit() else { continue };
                    let along = (point - center).dot(normal);
                    if along.abs() >= edge.length() - near {
                        faces[axis] = Some(if along < Number::ZERO {
                            -normal
                        } else {
                            normal
                        });
                    }
                }
            }
        }
        faces
    }

    pub(crate) fn validate(self) -> Result<(), QueryError> {
        let radius = self.radius();
        if !radius.is_finite() {
            return Err(QueryError::NonFinite);
        }
        if radius < Number::ZERO {
            return Err(QueryError::NegativeRadius);
        }

        if let Self::Cuboid { half_edges, .. } = self {
            for edge in half_edges {
                validate_point(edge)?;
            }
            let directions = half_edges.map(Vector3::unit);
            for (index, first) in directions.iter().enumerate() {
                for second in directions.iter().skip(index + 1) {
                    if let (Some(first), Some(second)) = (first, second)
                        && first.dot(*second).abs() > Number::ONE / n(1 << 20)
                    {
                        return Err(QueryError::SkewedCuboid);
                    }
                }
            }
        }
        if let Self::Hull { axes, .. } = self {
            for axis in axes {
                validate_point(axis)?;
            }
            let volume = axes[0].cross(axes[1]).dot(axes[2]);
            if !volume.is_finite() || volume <= Number::ZERO {
                return Err(QueryError::FlatHull);
            }
        }
        self.validate_bounds(Vector3::ZERO)
    }

    /// Also test the exact endpoint so rounding the translation onto a domain
    /// face cannot hide a coordinate outside it.
    pub(crate) fn validate_motion_end(self, motion: Vector3) -> Result<(), QueryError> {
        if motion == Vector3::ZERO {
            return Ok(());
        }
        if motion.max_component() > n(2 * DOMAIN_BOUND) {
            return Err(QueryError::MotionOutsideDomain);
        }
        self.validate_bounds(motion)
            .and_then(|()| self.translated(motion).validate_bounds(Vector3::ZERO))
            .map_err(|_| QueryError::MotionOutsideDomain)
    }

    fn validate_bounds(self, motion: Vector3) -> Result<(), QueryError> {
        let check = |point, extents| validate_extent(point, motion, extents);
        match self {
            Self::Sphere { center, radius } => {
                check(center, [splat(radius), Vector3::ZERO, Vector3::ZERO])
            }
            Self::Capsule { ends, radius } => {
                for end in ends {
                    check(end, [splat(radius), Vector3::ZERO, Vector3::ZERO])?;
                }
                Ok(())
            }
            Self::Triangle { corners } => {
                for corner in corners {
                    check(corner, [Vector3::ZERO; 3])?;
                }
                Ok(())
            }
            Self::Cuboid { center, half_edges } => check(center, half_edges),
            Self::Hull { center, .. } => {
                let solid = self.solid(center);
                let corners = solid.corners().iter();
                let reach = |along: fn(&Vector3) -> Number| {
                    corners
                        .clone()
                        .map(along)
                        .fold(Number::ZERO, |a, b| a.max(b.abs()))
                };
                let half = Vector3::new(reach(|at| at.x), reach(|at| at.y), reach(|at| at.z));
                check(center, [half, Vector3::ZERO, Vector3::ZERO])
            }
        }
    }
}

fn splat(value: Number) -> Vector3 {
    Vector3::new(value, value, value)
}
