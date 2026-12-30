//! Collision geometry and its authored layer, independent of the query index.
use thrum_sim2d::Shape;

use super::coordinates::planar;
use crate::{
    Component, Data, Layer, Num, Transform3d, Vec2,
    data::{FrameComponent, WritableComponent},
    vec2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Geometry {
    Circle(Num),
    Rect(Vec2),
    Capsule(Num, Num),
    /// A convex polygon's points about the entity, as given: `count` may exceed the eight
    /// held, and the points may not be convex, so a body's startup check can name the fault.
    Polygon([Vec2; MAX_POLYGON_POINTS], u8),
}

/// The most points a polygon collider holds.
pub(crate) const MAX_POLYGON_POINTS: usize = 8;

impl Geometry {
    pub(super) fn core(self) -> (Vec2, Num) {
        match self.queried() {
            Self::Circle(radius) => (Vec2::ZERO, radius),
            Self::Rect(half) => (half, Num::ZERO),
            Self::Capsule(radius, half) => (vec2(0, half), radius),
            Self::Polygon(..) => unreachable!("a queried polygon is its bounding circle"),
        }
    }

    /// The radius of the circle about the centre that holds a polygon.
    fn polygon_bound(points: &[Vec2]) -> Num {
        points
            .iter()
            .fold(Num::ZERO, |far, point| far.max(point.length()))
    }

    /// The geometry of an entity with this scale. A mirrored entity keeps its collider's sides.
    pub(crate) fn scaled(self, scale: Num) -> Self {
        let by = scale.abs();
        match self {
            Self::Circle(radius) => Self::Circle(radius * by),
            Self::Rect(half) => Self::Rect(half * by),
            Self::Capsule(radius, half) => Self::Capsule(radius * by, half * by),
            Self::Polygon(points, count) => Self::Polygon(points.map(|point| point * by), count),
        }
    }

    /// How far it reaches from its centre along the longer of its sides.
    pub(crate) fn reach(self) -> Num {
        match self {
            Self::Circle(radius) => radius,
            Self::Rect(half) => half.x.max(half.y),
            Self::Capsule(radius, half) => radius + half,
            Self::Polygon(points, count) => {
                Self::polygon_bound(&points[..usize::from(count).min(MAX_POLYGON_POINTS)])
            }
        }
    }

    /// How far it reaches from its centre that way, a unit direction.
    pub(crate) fn reach_along(self, way: Vec2) -> Num {
        match self {
            Self::Rect(half) => half.x * way.x.abs() + half.y * way.y.abs(),
            Self::Capsule(radius, half) => radius + half * way.y.abs(),
            Self::Circle(_) | Self::Polygon(..) => self.reach(),
        }
    }

    /// The shape `Space2d` asks about: a polygon is the circle that bounds it.
    pub(crate) fn queried(self) -> Self {
        match self {
            Self::Polygon(points, count) => Self::Circle(Self::polygon_bound(
                &points[..usize::from(count).min(MAX_POLYGON_POINTS)],
            )),
            other => other,
        }
    }
}

// The collider's declaration is pinned: a polygon is a fourth kind, and the three kinds
// before it keep the schema and the encoding they had, so no game's world digest moves.
impl Data for Geometry {
    const SCHEMA: &'static str = "thrum::__internal::space::Geometry";
    const SCHEMA_ID: u128 = crate::data::schema_id(
        Self::SCHEMA,
        &[
            Num::SCHEMA_ID,
            Vec2::SCHEMA_ID,
            Num::SCHEMA_ID,
            Num::SCHEMA_ID,
        ],
    );
    const FORMER_SCHEMA: &'static str =
        "thrum::space::GeometryCircle(Num) Rect(Vec2) Capsule(Num, Num)";
    const FORMER_SCHEMA_ID: u128 = crate::data::schema_id(
        Self::FORMER_SCHEMA,
        &[
            Num::FORMER_SCHEMA_ID,
            Vec2::FORMER_SCHEMA_ID,
            Num::FORMER_SCHEMA_ID,
            Num::FORMER_SCHEMA_ID,
        ],
    );
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = 4 + 1 + MAX_POLYGON_POINTS * 8;

    fn same_encoding(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Circle(a), Self::Circle(b)) => a.same_encoding(b),
            (Self::Rect(a), Self::Rect(b)) => a.same_encoding(b),
            (Self::Capsule(a, b), Self::Capsule(c, d)) => a.same_encoding(c) && b.same_encoding(d),
            (Self::Polygon(a, m), Self::Polygon(b, n)) => {
                m == n && a.iter().zip(b).all(|(a, b)| a.same_encoding(b))
            }
            _ => false,
        }
    }

    fn write(&self, writer: &mut crate::__derive::DataWriter<'_, '_>) {
        match self {
            Self::Circle(radius) => {
                0_u32.write(writer);
                radius.write(writer);
            }
            Self::Rect(half) => {
                1_u32.write(writer);
                half.write(writer);
            }
            Self::Capsule(radius, half) => {
                2_u32.write(writer);
                radius.write(writer);
                half.write(writer);
            }
            Self::Polygon(points, count) => {
                3_u32.write(writer);
                count.write(writer);
                for point in points {
                    point.write(writer);
                }
            }
        }
    }

    fn read(
        reader: &mut crate::__derive::DataReader<'_, '_>,
    ) -> Result<Self, crate::__derive::InvalidData> {
        Ok(match u32::read(reader)? {
            0 => Self::Circle(reader.field("0")?),
            1 => Self::Rect(reader.field("0")?),
            2 => Self::Capsule(reader.field("0")?, reader.field("1")?),
            3 => {
                let count: u8 = reader.field("count")?;
                let mut points = [Vec2::ZERO; MAX_POLYGON_POINTS];
                for point in &mut points {
                    *point = reader.field("points")?;
                }
                Self::Polygon(points, count)
            }
            _ => return Err(crate::__derive::InvalidData),
        })
    }
}

/// A shape that detects contact in the plane.
#[derive(Data, Copy)]
#[thrum_schema("thrum::Collider2d", "space")]
#[thrum_former_private]
/// ```
/// use thrum::prelude::*;
/// let body = Collider2d::circle(0.5);
/// assert_eq!(body, Collider2d::circle(0.5));
/// ```
pub struct Collider2d {
    pub(super) geometry: Geometry,
    pub(super) offset: Vec2,
    pub(super) layer: Layer,
}

impl Component for Collider2d {}
impl FrameComponent for Collider2d {}
impl WritableComponent for Collider2d {
    type Edit = Self;
    const BUFFERED: bool = true;
}

impl Collider2d {
    pub(crate) fn shape(self, centre: Vec2) -> Shape {
        match self.geometry.queried() {
            Geometry::Circle(radius) => Shape::Circle {
                centre: planar(centre),
                radius: radius.0,
            },
            Geometry::Rect(half) => Shape::Box {
                minimum: planar(centre - half),
                maximum: planar(centre + half),
            },
            Geometry::Capsule(radius, half) => {
                let height = vec2(0, half);
                Shape::Capsule {
                    start: planar(centre - height),
                    end: planar(centre + height),
                    radius: radius.0,
                }
            }
            Geometry::Polygon(..) => unreachable!("a queried polygon is its bounding circle"),
        }
    }

    // Keep the serialized collider declaration stable across SDK packages.
    pub(crate) const fn geometry(self) -> Geometry {
        self.geometry
    }

    pub(crate) fn centre_at(self, position: Vec2) -> Vec2 {
        position + self.offset
    }

    /// A circle with the given radius.
    /// ```
    /// use thrum::prelude::*;
    /// let _ball = Collider2d::circle(0.5);
    /// ```
    pub fn circle(radius: impl Into<Num>) -> Self {
        Self::new(Geometry::Circle(radius.into()))
    }

    /// A rectangle with the given full width and height.
    /// ```
    /// use thrum::prelude::*;
    /// let _crate = Collider2d::rect(2.0, 1.5);
    /// ```
    pub fn rect(width: impl Into<Num>, height: impl Into<Num>) -> Self {
        Self::new(Geometry::Rect(vec2(width, height) / 2))
    }

    /// A vertical capsule with the given radius and full length, including caps.
    /// ```
    /// use thrum::prelude::*;
    /// let _walker = Collider2d::capsule(0.5, 2.0);
    /// ```
    pub fn capsule(radius: impl Into<Num>, length: impl Into<Num>) -> Self {
        let radius = radius.into();
        Self::new(Geometry::Capsule(
            radius,
            (length.into() / 2 - radius).max(0),
        ))
    }

    fn new(geometry: Geometry) -> Self {
        Self {
            geometry,
            offset: Vec2::ZERO,
            layer: Layer::new("default"),
        }
    }

    /// A convex polygon of three to eight points about the entity, in either winding. It
    /// is a rigid body's shape only: a game that gives it no `Body2d`, more than eight
    /// points or points that are not convex is refused at startup. `Space2d` finds it by
    /// the circle that bounds it.
    /// ```
    /// use thrum::prelude::*;
    /// let _wedge = Collider2d::polygon(&[vec2(-1, 0), vec2(1, 0), vec2(0, 1)]);
    /// ```
    pub fn polygon(points: &[Vec2]) -> Self {
        let mut held = [Vec2::ZERO; MAX_POLYGON_POINTS];
        for (slot, point) in held.iter_mut().zip(points) {
            *slot = *point;
        }
        let count = u8::try_from(points.len()).unwrap_or(u8::MAX);
        Self::new(Geometry::Polygon(held, count))
    }

    #[cfg(feature = "dev")]
    pub(crate) const fn layer_now(self) -> Layer {
        self.layer
    }

    pub(crate) const fn offset_now(self) -> Vec2 {
        self.offset
    }

    /// How far its middle is on the ground from an entity of a 3D world that stands so.
    pub(crate) fn shift_on(self, at: Transform3d) -> Vec2 {
        let offset = self.offset * at.scale;
        let shift = at.rotation.rotate(crate::vec3(offset.x, 0, offset.y));
        vec2(shift.x, shift.z)
    }

    /// Place the shape relative to its entity's origin.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// let _lower = Collider2d::circle(0.25).offset(0, -1);
    /// ```
    pub fn offset(mut self, x: impl Into<Num>, y: impl Into<Num>) -> Self {
        self.offset = vec2(x, y);
        self
    }

    /// Put the shape on a named collision layer.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// let _coin = Collider2d::circle(0.25).on(Layer::new("coins"));
    /// ```
    pub const fn on(mut self, layer: Layer) -> Self {
        self.layer = layer;
        self
    }
}

/// The collision grid's cell size, fixed for a scene.
#[derive(Data, Copy)]
#[thrum_schema("thrum::CellSize", "space")]
/// ```
/// use thrum::prelude::*;
/// let size: thrum::CellSize = Space2d::cells(4);
/// Scene::<()>::default().space2d(size);
/// ```
pub struct CellSize(pub(crate) Num);

impl Default for CellSize {
    fn default() -> Self {
        Self(crate::num(4.0))
    }
}
