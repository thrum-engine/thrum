//! A body's timed path, shared by fixed and moving shape tests.
//! Resolve every segment locally and convert each hit back into tick time.

use super::{
    collider::Geometry,
    coordinates::{from_planar, planar},
    trajectory::{Path, times},
};
use crate::{Num, Rect, Vec2, vec2};
use thrum_sim2d::{
    CircleContact, CircleMotion, QueryError, Shape, sweep_circle_shape, sweep_circles,
};

pub(crate) struct BodyPath {
    pub(super) path: Path,
    pub(super) geometry: Geometry,
}

impl BodyPath {
    pub(crate) fn core(&self) -> (Vec2, Num) {
        self.geometry.core()
    }

    pub(crate) fn start(&self) -> Vec2 {
        self.path.start
    }

    pub(crate) fn end(&self) -> Vec2 {
        self.path.end
    }

    pub(crate) fn opening_step(&self) -> (Vec2, Num) {
        let (position, time) = self
            .path
            .bends
            .first()
            .map_or((self.path.end, Num::ONE), |point| {
                (point.position, point.time)
            });
        (position - self.path.start, time)
    }

    pub(crate) fn straight(from: Vec2, to: Vec2, geometry: Geometry) -> Self {
        Self {
            path: Path::straight(from, to),
            geometry,
        }
    }

    pub(crate) fn bounds(&self) -> (Vec2, Vec2) {
        let (half, radius) = self.geometry.core();
        let extent = half + vec2(radius, radius);
        let (low, high) =
            self.path
                .waypoints()
                .fold((self.path.start, self.path.start), |(a, b), point| {
                    (
                        vec2(a.x.min(point.position.x), a.y.min(point.position.y)),
                        vec2(b.x.max(point.position.x), b.y.max(point.position.y)),
                    )
                });
        (low - extent, high + extent)
    }

    pub(crate) fn fixed_contact(&self, shape: Shape) -> Result<Option<CircleContact>, QueryError> {
        self.fixed_contact_with(|from, to| {
            Segment {
                from,
                to,
                geometry: self.geometry,
            }
            .fixed_contact(shape)
        })
    }

    pub(crate) fn initial_fixed_contact(
        &self,
        shape: Shape,
    ) -> Result<Option<CircleContact>, QueryError> {
        let at = self.path.start;
        Segment {
            from: at,
            to: at,
            geometry: self.geometry,
        }
        .fixed_contact(shape)
    }

    pub(crate) fn fixed_contact_with(
        &self,
        mut solve: impl FnMut(Vec2, Vec2) -> Result<Option<CircleContact>, QueryError>,
    ) -> Result<Option<CircleContact>, QueryError> {
        let mut start = Num::ZERO;
        for end in self
            .path
            .bends
            .iter()
            .map(|point| point.time)
            .chain(std::iter::once(Num::ONE))
        {
            if let Some(mut hit) = solve(self.path.at(start), self.path.at(end))? {
                if start != 0 || end != 1 {
                    let duration = end - start;
                    let time = if hit.fraction == Num::ONE.0 {
                        end
                    } else {
                        start + duration * Num(hit.fraction)
                    };
                    let position = self.path.at(time);
                    hit.fraction = time.0;
                    hit.mover_position = planar(position);
                    hit.remaining_motion = planar(self.path.end - position);
                    hit.approach = (Num(hit.approach) / duration).0;
                }
                return Ok(Some(hit));
            }
            start = end;
        }
        Ok(None)
    }

    pub(super) fn contact(&self, other: &Self) -> Result<Option<CircleContact>, QueryError> {
        if self.path.bends.is_empty() && other.path.bends.is_empty() {
            return Segment::new(self, Num::ZERO, Num::ONE).contact(Segment::new(
                other,
                Num::ZERO,
                Num::ONE,
            ));
        }
        let mut start = Num::ZERO;
        for end in times(&self.path, &other.path).chain(std::iter::once(Num::ONE)) {
            let moving = Segment::new(self, start, end);
            let struck = Segment::new(other, start, end);
            if let Some(mut hit) = moving.contact(struck)? {
                let duration = end - start;
                let fraction = if hit.fraction == Num::ONE.0 {
                    end
                } else {
                    start + duration * Num(hit.fraction)
                };
                let position = self.path.at(fraction);
                hit.fraction = fraction.0;
                hit.mover_position = planar(position);
                hit.remaining_motion = planar(self.path.end - position);
                hit.approach = (Num(hit.approach) / duration).0;
                return Ok(Some(hit));
            }
            start = end;
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
struct Segment {
    from: Vec2,
    to: Vec2,
    geometry: Geometry,
}

impl Segment {
    fn new(path: &BodyPath, start: Num, end: Num) -> Self {
        Self {
            from: path.path.at(start),
            to: path.path.at(end),
            geometry: path.geometry,
        }
    }

    fn fixed_contact(self, shape: Shape) -> Result<Option<CircleContact>, QueryError> {
        match shape {
            Shape::Box { minimum, maximum } => {
                let min = from_planar(minimum);
                let max = from_planar(maximum);
                let (core, radius) = self.geometry.core();
                // Use the recipe's exact faces rather than reconstructing
                // them from a rounded centre and half-extent.
                let expanded = Shape::Box {
                    minimum: planar(min - core),
                    maximum: planar(max + core),
                };
                let result = sweep_circle_shape(self.circle(radius), expanded, planar(Vec2::ZERO))?;
                Ok(result.map(|mut hit| {
                    let normal = from_planar(hit.normal);
                    let at = from_planar(hit.mover_position);
                    let nearest = at.clamp_to(Rect::new(min, max));
                    hit.point = planar(vec2(
                        if normal.x > 0 {
                            max.x
                        } else if normal.x < 0 {
                            min.x
                        } else {
                            nearest.x
                        },
                        if normal.y > 0 {
                            max.y
                        } else if normal.y < 0 {
                            min.y
                        } else {
                            nearest.y
                        },
                    ));
                    hit
                }))
            }
            Shape::Capsule { start, end, .. } => {
                let (core, radius) = self.geometry.core();
                thrum_sim2d::sweep_box_segment(self.circle(radius), planar(core), start, end)
            }
            Shape::Circle { .. } => unreachable!("fixed collision contains boxes and segments"),
        }
    }

    fn contact(self, other: Self) -> Result<Option<CircleContact>, QueryError> {
        if let (Geometry::Circle(a), Geometry::Circle(b)) =
            (self.geometry.queried(), other.geometry.queried())
        {
            return sweep_circles(self.circle(a), other.circle(b));
        }

        // All colliders are axis-aligned rectangles with a rounding radius.
        // Their relative configuration space is the sum of the two cores and
        // rounding radii, including zero-width cores for circles and capsules.
        let (a_half, a_round) = self.geometry.core();
        let (b_half, b_round) = other.geometry.core();
        let half = a_half + b_half;
        let core = Shape::Box {
            minimum: planar(other.from - half),
            maximum: planar(other.from + half),
        };
        let result = sweep_circle_shape(
            self.circle(a_round + b_round),
            core,
            planar(other.to - other.from),
        )?;
        Ok(result.map(|mut hit| {
            let at = other.from.lerp(other.to, Num(hit.fraction));
            let struck_core = Rect::new(at - b_half, at + b_half);
            let normal = from_planar(hit.normal);
            let position = from_planar(hit.mover_position);
            let nearest = position.clamp_to(struck_core);
            let point = vec2(
                if normal.x == 0 {
                    nearest.x
                } else {
                    at.x + normal.x.sign() * b_half.x
                },
                if normal.y == 0 {
                    nearest.y
                } else {
                    at.y + normal.y.sign() * b_half.y
                },
            );
            hit.point = planar(point + normal * b_round);
            hit
        }))
    }

    fn circle(self, radius: Num) -> CircleMotion {
        CircleMotion {
            from: planar(self.from),
            to: planar(self.to),
            radius: radius.0,
        }
    }
}
