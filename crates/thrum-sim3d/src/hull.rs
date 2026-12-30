use thrum_core::profile::Number;

use crate::{
    Shape, Vector3,
    predicates::{conditioned, cross, determinant, dot_sum, sum, two_sum},
    vector::n,
};

/// Hull coordinates translated into the same local frame.
#[derive(Clone, Copy)]
pub(crate) enum Hull {
    Point(Vector3),
    Segment([Vector3; 2]),
    Box {
        center: Vector3,
        half_edges: [Vector3; 3],
    },
    Triangle([Vertex; 3]),
}

impl Hull {
    pub(crate) fn new(shape: Shape, origin: Vector3) -> Self {
        if let Shape::Triangle { corners } = shape {
            return Self::Triangle(corners.map(|corner| Vertex::relative(corner, origin)));
        }
        Self::in_frame(shape, |point| point - origin)
    }

    /// Rebase at the exact sum of the ray's start and motion. A rounded
    /// endpoint can erase part of the short distance to the first surface.
    pub(crate) fn at_ray_end(shape: Shape, start: Vector3, motion: Vector3) -> Self {
        Self::in_frame(shape, |point| {
            Vector3::new(
                sum([point.x, -start.x, -motion.x]),
                sum([point.y, -start.y, -motion.y]),
                sum([point.z, -start.z, -motion.z]),
            )
        })
    }

    fn in_frame(shape: Shape, local: impl Fn(Vector3) -> Vector3) -> Self {
        match shape {
            Shape::Sphere { center, .. } => Self::Point(local(center)),
            Shape::Capsule { ends, .. } => Self::Segment(ends.map(local)),
            Shape::Cuboid { center, half_edges } => Self::Box {
                center: local(center),
                half_edges,
            },
            Shape::Triangle { corners } => {
                Self::Triangle(corners.map(|point| Vertex::new(local(point))))
            }
            Shape::Hull { .. } => unreachable!("a pair with a hull has its own test"),
        }
    }

    pub(crate) fn translated(self, displacement: Vector3) -> Self {
        match self {
            Self::Point(point) => Self::Point(point + displacement),
            Self::Segment(ends) => Self::Segment(ends.map(|end| end + displacement)),
            Self::Box { center, half_edges } => Self::Box {
                center: center + displacement,
                half_edges,
            },
            Self::Triangle(corners) => Self::Triangle(corners.map(|corner| {
                let moved = Vertex::relative(corner.point, -displacement);
                Vertex {
                    point: moved.point,
                    residual: moved.residual + corner.residual,
                }
            })),
        }
    }

    fn vertex_count(self) -> usize {
        match self {
            Self::Point(_) => 1,
            Self::Segment(_) => 2,
            Self::Triangle(_) => 3,
            Self::Box { .. } => 8,
        }
    }

    fn vertex(self, index: usize) -> Vertex {
        match self {
            Self::Point(point) => Vertex::new(point),
            Self::Segment(ends) => Vertex::new(ends[index]),
            Self::Triangle(corners) => corners[index],
            Self::Box { center, half_edges } => Vertex::cuboid(center, half_edges, index),
        }
    }

    /// A vertex without what its rounding lost.
    fn rough_vertex(self, index: usize) -> Vector3 {
        let Self::Box { center, half_edges } = self else {
            return self.vertex(index).point;
        };
        let [a, b, c] = signed_edges(half_edges, index);
        center + a + b + c
    }

    /// Each direction that edges run in, and the vertices that those edges start at.
    fn edges(self) -> &'static [&'static [usize]] {
        match self {
            Self::Point(_) => &[],
            Self::Segment(_) => &[&[0]],
            // The four edges of each orientation use the supplied half-edge.
            // Subtracting rounded vertices can make parallel edges diverge.
            Self::Box { .. } => &[&[0, 2, 4, 6], &[0, 1, 4, 5], &[0, 1, 2, 3]],
            Self::Triangle(_) => &[&[0], &[1], &[2]],
        }
    }

    /// An edge in a direction, as long as it is.
    fn whole_edge(self, direction: usize) -> Vector3 {
        match self {
            Self::Box { half_edges, .. } => half_edges[direction] * n(2),
            _ => self.edge_directions()[direction],
        }
    }

    pub(crate) fn edge_directions(self) -> [Vector3; 3] {
        match self {
            Self::Point(_) => [Vector3::ZERO; 3],
            Self::Segment([a, b]) => [b - a, Vector3::ZERO, Vector3::ZERO],
            Self::Box { half_edges, .. } => half_edges,
            Self::Triangle([a, b, c]) => [b.difference(a), c.difference(b), a.difference(c)],
        }
    }

    fn span(self) -> [Vector3; 3] {
        match self {
            // The two incident edges span the triangle. Subtracting its third
            // edge independently could give it an artificial third dimension.
            Self::Triangle([a, b, c]) => [b.difference(a), c.difference(a), Vector3::ZERO],
            _ => self.edge_directions(),
        }
    }

    fn reference(self) -> Vector3 {
        match self {
            Self::Point(point) | Self::Box { center: point, .. } => point,
            Self::Segment([first, _]) => first,
            Self::Triangle([first, _, _]) => first.point,
        }
    }

    fn project(self, axis: Vector3) -> (Number, Number) {
        match self {
            Self::Point(point) => {
                let at = point.dot(axis);
                (at, at)
            }
            Self::Box { center, half_edges } => {
                let at = center.dot(axis);
                let extent = half_edges[0].dot(axis).abs()
                    + half_edges[1].dot(axis).abs()
                    + half_edges[2].dot(axis).abs();
                (at - extent, at + extent)
            }
            Self::Segment([a, b]) => {
                let a = a.dot(axis);
                let b = b.dot(axis);
                (a.min(b), a.max(b))
            }
            Self::Triangle([a, b, c]) => {
                let [a, b, c] = [a, b, c].map(|corner| corner.point.dot(axis));
                (a.min(b).min(c), a.max(b).max(c))
            }
        }
    }

    /// Terms of the support point, before adding the edges to the centre.
    fn support(self, axis: Vector3) -> [Vector3; 4] {
        let mut terms = [Vector3::ZERO; 4];
        terms[0] = match self {
            Self::Point(point) => point,
            Self::Segment(ends) => extreme_point(ends, axis),
            Self::Triangle(corners) => {
                let mut extreme = corners[0];
                for corner in corners.into_iter().skip(1) {
                    if dot_sum(
                        axis,
                        [
                            corner.point,
                            corner.residual,
                            -extreme.point,
                            -extreme.residual,
                        ],
                    ) > Number::ZERO
                    {
                        extreme = corner;
                    }
                }
                terms[1] = extreme.residual;
                extreme.point
            }
            Self::Box { center, half_edges } => {
                for (term, edge) in terms[1..].iter_mut().zip(half_edges) {
                    *term = if goes_along(axis, edge) { edge } else { -edge };
                }
                center
            }
        };
        terms
    }

    fn projection_scale(self) -> Number {
        match self {
            Self::Point(point) => point.max_component(),
            Self::Segment(ends) => ends[0].max_component().max(ends[1].max_component()),
            Self::Triangle(corners) => corners
                .into_iter()
                .map(|vertex| vertex.point.max_component())
                .fold(Number::ZERO, Number::max),
            Self::Box { center, half_edges } => half_edges
                .into_iter()
                .map(Vector3::max_component)
                .fold(center.max_component(), Number::max),
        }
    }

    /// The distance to a point as rounded numbers have it, or zero where that is dear to say.
    fn rough_distance(self, point: Vector3) -> Number {
        match self {
            Self::Point(position) => (point - position).length(),
            Self::Segment(ends) => (point - closest_on_segment(ends, point)).length(),
            Self::Box { center, half_edges } => {
                let from = point - center;
                let mut square = Number::ZERO;
                for edge in half_edges {
                    let size = edge.dot(edge);
                    // A subnormal denominator can only weaken this lower bound.
                    if size >= Number::literal(f32::MIN_POSITIVE) {
                        // The ratio may overflow when squared even for a short gap.
                        // Restore the length scale before multiplying a second time.
                        let past = (from.dot(edge) / size).abs() - Number::ONE;
                        if past > Number::ZERO {
                            square = square + (past * size) * past;
                        }
                    }
                }
                square.sqrt()
            }
            Self::Triangle(_) => Number::ZERO,
        }
    }

    /// What `closest_to_point` asks about a box, each time the same: its axes, and each again as long
    /// as sums along it are taken, with that length.
    fn frame(self) -> Frame {
        let Self::Box { half_edges, .. } = self else {
            let none = BoxAxis {
                direction: Vector3::ZERO,
                edge: Vector3::ZERO,
            };
            return [(none, Vector3::ZERO, Number::ZERO); 3];
        };
        box_axes(half_edges).map(|axis| {
            let scaled = axis.scaled_direction();
            (axis, scaled, scaled.length())
        })
    }

    fn closest_to_point(self, frame: &Frame, vertex: Vertex) -> (Vector3, Vector3) {
        let Vertex { point, residual } = vertex;
        let nearest = match self {
            Self::Point(position) => position,
            Self::Segment(ends) => closest_on_segment(ends, point),
            Self::Box { center, .. } => {
                // Keep the displacement in the box frame. Subtracting the
                // two rounded world-frame points can erase it or turn it.
                let mut delta = Vector3::ZERO;
                for (axis, scaled, length) in frame {
                    let projected = (point - center).dot(axis.direction);
                    let face = if projected >= Number::ZERO {
                        axis.edge
                    } else {
                        -axis.edge
                    };
                    let excess = dot_sum(*scaled, [point, residual, -center, -face]) / *length;
                    let outside = if projected >= Number::ZERO {
                        excess.max(Number::ZERO)
                    } else {
                        excess.min(Number::ZERO)
                    };
                    delta = delta + axis.direction * outside;
                }
                return (point + (residual - delta), delta);
            }
            Self::Triangle(corners) => return closest_on_triangle(corners, vertex),
        };
        (nearest, (point - nearest) + residual)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Vertex {
    pub(crate) point: Vector3,
    residual: Vector3,
}

impl Vertex {
    fn new(point: Vector3) -> Self {
        Self {
            point,
            residual: Vector3::ZERO,
        }
    }

    pub(crate) fn relative(point: Vector3, origin: Vector3) -> Self {
        let (x, x_tail) = two_sum(point.x, -origin.x);
        let (y, y_tail) = two_sum(point.y, -origin.y);
        let (z, z_tail) = two_sum(point.z, -origin.z);
        Self {
            point: Vector3::new(x, y, z),
            residual: Vector3::new(x_tail, y_tail, z_tail),
        }
    }

    pub(crate) fn parts(self) -> [Vector3; 2] {
        [self.point, self.residual]
    }

    fn difference(self, other: Self) -> Vector3 {
        if self.residual == Vector3::ZERO && other.residual == Vector3::ZERO {
            return self.point - other.point;
        }
        let first = self.point;
        let second = other.point;
        let a = self.residual;
        let b = other.residual;
        Vector3::new(
            sum([first.x, -second.x, a.x, -b.x]),
            sum([first.y, -second.y, a.y, -b.y]),
            sum([first.z, -second.z, a.z, -b.z]),
        )
    }

    fn cuboid(center: Vector3, edges: [Vector3; 3], index: usize) -> Self {
        let [a, b, c] = signed_edges(edges, index);
        let coordinate = |center, a, b, c| {
            let (head, first) = two_sum(center, a);
            let (head, second) = two_sum(head, b);
            let (head, third) = two_sum(head, c);
            (head, sum([first, second, third]))
        };
        let (x, x_tail) = coordinate(center.x, a.x, b.x, c.x);
        let (y, y_tail) = coordinate(center.y, a.y, b.y, c.y);
        let (z, z_tail) = coordinate(center.z, a.z, b.z, c.z);
        Self {
            point: Vector3::new(x, y, z),
            residual: Vector3::new(x_tail, y_tail, z_tail),
        }
    }
}

fn signed_edges(edges: [Vector3; 3], index: usize) -> [Vector3; 3] {
    std::array::from_fn(|axis| {
        if index & (1 << axis) == 0 {
            -edges[axis]
        } else {
            edges[axis]
        }
    })
}

/// Whether an edge does not go against an axis.
fn goes_along(axis: Vector3, edge: Vector3) -> bool {
    let [x, y, z] = [axis.x * edge.x, axis.y * edge.y, axis.z * edge.z];
    let along = x + y + z;
    // Far more than its rounding could turn.
    if along.abs() > (x.abs() + y.abs() + z.abs()) / n(1 << 20) {
        debug_assert_eq!(along > Number::ZERO, dot_sum(axis, [edge]) >= Number::ZERO);
        return along > Number::ZERO;
    }
    dot_sum(axis, [edge]) >= Number::ZERO
}

fn extreme_point<const N: usize>(points: [Vector3; N], axis: Vector3) -> Vector3 {
    let mut extreme = points[0];
    for point in points.into_iter().skip(1) {
        if dot_sum(axis, [point, -extreme]) > Number::ZERO {
            extreme = point;
        }
    }
    extreme
}

type Frame = [(BoxAxis, Vector3, Number); 3];

#[derive(Clone, Copy)]
pub(crate) struct BoxAxis {
    pub(crate) direction: Vector3,
    pub(crate) edge: Vector3,
}

impl BoxAxis {
    pub(crate) fn scaled_direction(&self) -> Vector3 {
        if self.edge == Vector3::ZERO {
            self.direction
        } else {
            conditioned(self.edge)
        }
    }
}

/// Nonzero half-edges give the frame directly. Complete it for a flat box,
/// a line or a point so slab and projection tests still constrain every axis.
pub(crate) fn box_axes(half_edges: [Vector3; 3]) -> [BoxAxis; 3] {
    let mut axes = std::array::from_fn(|_| BoxAxis {
        direction: Vector3::ZERO,
        edge: Vector3::ZERO,
    });
    let mut count = 0;
    for edge in half_edges {
        if let Some(direction) = edge.unit() {
            axes[count] = BoxAxis { direction, edge };
            count += 1;
        }
    }
    if count == 0 {
        for (axis, direction) in axes.iter_mut().zip(Vector3::AXES) {
            axis.direction = direction;
        }
        return axes;
    }
    if count == 1 {
        axes[1].direction = perpendicular(axes[0].direction);
    }
    if count < 3 {
        axes[2].direction = axes[0]
            .direction
            .cross(axes[1].direction)
            .unit()
            .expect("box axes are independent");
    }
    axes
}

pub(crate) fn perpendicular(line: Vector3) -> Vector3 {
    // Prefer the world axis with the smallest absolute component along the line.
    let [x, y, z] = Vector3::AXES;
    let axis = if line.x.abs() <= line.y.abs() && line.x.abs() <= line.z.abs() {
        x
    } else if line.y.abs() <= line.z.abs() {
        y
    } else {
        z
    };
    line.cross(axis)
        .unit()
        .expect("the world axis is independent of the line")
}

pub(crate) fn closest_on_segment([a, b]: [Vector3; 2], point: Vector3) -> Vector3 {
    let edge = b - a;
    let scale = edge.max_component();
    if scale == Number::ZERO {
        return a;
    }
    let direction = edge / scale;
    let along = ((point - a).dot(direction) / direction.dot(direction)).clamp(Number::ZERO, scale);
    a + direction * along
}

/// Test the three inward half-planes in the triangle's plane.
fn triangle_contains([a, b, c]: [Vector3; 3], point: Vector3, normal: Vector3) -> bool {
    [(a, b), (b, c), (c, a)]
        .into_iter()
        .all(|(start, end)| normal.cross(end - start).dot(point - start) >= Number::ZERO)
}

fn closest_on_triangle(corners: [Vertex; 3], vertex: Vertex) -> (Vector3, Vector3) {
    let [a, b, c] = corners;
    let Vertex { point, residual } = vertex;
    let axis = cross(conditioned(b.difference(a)), conditioned(c.difference(a)));
    if let Some(normal) = axis.unit() {
        // Preserve the signed plane displacement before the projected point
        // is rounded. Their subtraction can turn a nearly touching normal.
        let delta =
            normal * (dot_sum(axis, [point, residual, -a.point, -a.residual]) / axis.length());
        let projected = point + (residual - delta);
        if triangle_contains(corners.map(|corner| corner.point), projected, normal) {
            return (projected, delta);
        }
    }
    let [a, b, c] = corners.map(|corner| corner.point);
    let mut nearest = a;
    let mut best = (point - a).length();
    for edge in [[a, b], [b, c], [c, a]] {
        let candidate = closest_on_segment(edge, point);
        let distance = (point - candidate).length();
        if distance < best {
            nearest = candidate;
            best = distance;
        }
    }
    (nearest, (point - nearest) + residual)
}

#[derive(Clone, Copy)]
pub(crate) struct Witness {
    pub(crate) delta: Vector3,
    pub(crate) point_on_second: Vector3,
    pub(crate) distance: Number,
}

impl Witness {
    fn new(second: Vector3, delta: Vector3) -> Self {
        Self {
            delta,
            point_on_second: second,
            distance: delta.length(),
        }
    }

    fn consider(&mut self, second: Vector3, delta: Vector3) {
        let candidate = Self::new(second, delta);
        if candidate.distance < self.distance {
            *self = candidate;
        }
    }
}

/// The minimum for disjoint hulls is attained by a vertex against a hull or
/// between two edges. Edge endpoints are already covered by vertex projection.
/// Keep the first witness on a tie: first-hull vertices, second-hull vertices,
/// then edge pairs, all in stored order.
///
/// Whatever a rough look shows to be further off than the best so far is not
/// worked out, since it cannot win.
pub(crate) fn closest(first: Hull, second: Hull, separation: Option<(Vector3, Number)>) -> Witness {
    // Many times what rounding can take from a rough look.
    let slack = first.projection_scale().max(second.projection_scale()) / n(1 << 14);
    let frame = second.frame();
    let (point, delta) = second.closest_to_point(&frame, first.vertex(0));
    let mut fallback = Witness::new(point, delta);
    let mut nearest: Option<Witness> = None;
    let consider = |nearest: &mut Option<Witness>, point, delta| {
        if separation.is_none_or(|(axis, gap)| axis.dot(delta) >= gap - gap / n(1 << 16)) {
            let candidate = Witness::new(point, delta);
            if nearest.is_none_or(|best| candidate.distance < best.distance) {
                *nearest = Some(candidate);
            }
        }
    };
    let loses = |rough: Number, nearest: &Option<Witness>| {
        nearest.is_some_and(|best| rough > best.distance + slack)
    };
    consider(&mut nearest, point, delta);
    for index in 1..first.vertex_count() {
        let look = || second.closest_to_point(&frame, first.vertex(index));
        if loses(second.rough_distance(first.rough_vertex(index)), &nearest) {
            debug_assert!(is_further(look(), nearest));
            continue;
        }
        let (nearest_point, delta) = look();
        fallback.consider(nearest_point, delta);
        consider(&mut nearest, nearest_point, delta);
    }
    if !matches!(first, Hull::Point(_)) {
        let frame = first.frame();
        for index in 0..second.vertex_count() {
            let look = || first.closest_to_point(&frame, second.vertex(index));
            if loses(first.rough_distance(second.rough_vertex(index)), &nearest) {
                debug_assert!(is_further(look(), nearest));
                continue;
            }
            let point = second.vertex(index);
            let (_, delta) = look();
            let point = point.point + point.residual;
            fallback.consider(point, -delta);
            consider(&mut nearest, point, -delta);
        }
        for (along, starts) in first.edges().iter().enumerate() {
            let first_edge = first.whole_edge(along);
            let mut bridges = [None; 3];
            for (bridge, across) in bridges.iter_mut().zip(0..second.edges().len()) {
                *bridge = Bridge::new(first_edge, second.whole_edge(across));
            }
            if bridges.iter().all(Option::is_none) {
                continue;
            }
            for &start in *starts {
                let a = first.vertex(start);
                for (bridge, starts) in bridges.iter().zip(second.edges()) {
                    let Some(bridge) = bridge else {
                        continue;
                    };
                    for &start in *starts {
                        let look = || bridge.witness(a, second.vertex(start));
                        let rough = bridge.rough_distance(a.point, second.rough_vertex(start));
                        if loses(rough, &nearest) {
                            debug_assert!(look().is_none_or(|found| is_further(found, nearest)));
                        } else if let Some((point, delta)) = look() {
                            consider(&mut nearest, point, delta);
                        }
                    }
                }
            }
        }
    }
    nearest.unwrap_or_else(|| {
        let (axis, gap) = separation.expect("a separating plane excluded the rounded witnesses");
        let correction = gap - axis.dot(fallback.delta);
        Witness::new(fallback.point_on_second, fallback.delta + axis * correction)
    })
}

/// Whether what was passed over could indeed not have won.
fn is_further((_, delta): (Vector3, Vector3), nearest: Option<Witness>) -> bool {
    nearest.is_some_and(|best| delta.length() > best.distance)
}

/// The shortest way between two lines that are not parallel, for all edges that run along them.
#[derive(Clone, Copy)]
struct Bridge {
    units: [Vector3; 2],
    lengths: [Number; 2],
    /// Across both edges, as long as their cross product.
    axis: Vector3,
    normal: Vector3,
    denominator: Number,
}

impl Bridge {
    fn new(first_edge: Vector3, second_edge: Vector3) -> Option<Self> {
        let u = first_edge.unit()?;
        let v = second_edge.unit()?;
        let axis = cross(conditioned(first_edge), conditioned(second_edge));
        let normal = axis.unit()?;
        let denominator = cross(u, v).dot(normal);
        (denominator > Number::ZERO).then(|| Self {
            units: [u, v],
            lengths: [first_edge.length(), second_edge.length()],
            axis,
            normal,
            denominator,
        })
    }

    /// The point on the second edge where the shortest way ends, and the way from there to the first,
    /// if it ends inside both edges.
    fn witness(&self, a: Vertex, c: Vertex) -> Option<(Vector3, Vector3)> {
        let [u, v] = self.units;
        let between = (c.point - a.point) + (c.residual - a.residual);
        let first = between.cross(v).dot(self.normal) / self.denominator;
        let second = between.cross(u).dot(self.normal) / self.denominator;
        if first <= Number::ZERO
            || first >= self.lengths[0]
            || second <= Number::ZERO
            || second >= self.lengths[1]
        {
            return None;
        }
        // An interior edge pair differs only along its common normal.
        // Project the edge origins before adding the closest-point offsets.
        let offset = dot_sum(self.axis, [a.point, a.residual, -c.point, -c.residual]);
        Some((
            c.point + (c.residual + v * second),
            self.normal * (offset / self.axis.length()),
        ))
    }

    /// How far apart the two lines are, as rounded numbers have it.
    fn rough_distance(&self, a: Vector3, c: Vector3) -> Number {
        self.normal.dot(a - c).abs()
    }
}

/// A positive projection overlap measures the shallowest hull penetration.
/// A negative one bounds the closest witnesses on the separating side.
/// The facet normals are the nonzero cross products of the edge directions.
pub(crate) fn signed_overlap(first: Hull, second: Hull) -> Option<(Vector3, Number)> {
    let [a, b, c] = first.edge_directions().map(conditioned);
    let [d, e, f] = second.edge_directions().map(conditioned);
    let edges = [a, b, c, d, e, f];
    let [a, b, c] = first.span().map(conditioned);
    let [d, e, f] = second.span().map(conditioned);
    let span = [a, b, c, d, e, f];
    let offset = conditioned(second.reference() - first.reference());
    let Some(line) = span.into_iter().find(|edge| *edge != Vector3::ZERO) else {
        return (offset == Vector3::ZERO).then_some((Vector3::AXES[0], Number::ZERO));
    };
    let plane = span
        .into_iter()
        .find_map(|edge| cross(line, edge).unit().map(|normal| (edge, normal)));
    let Some((second_edge, plane)) = plane else {
        if cross(line, offset) != Vector3::ZERO {
            return None;
        }
        // A world axis through the largest line component orders the points
        // along the line without a rounded projection onto a unit vector.
        let largest = line.max_component();
        let axis = if line.x.abs() == largest {
            Vector3::AXES[0]
        } else if line.y.abs() == largest {
            Vector3::AXES[1]
        } else {
            Vector3::AXES[2]
        };
        let separation = overlap_on_axis(first, second, axis);
        if separation.1 < Number::ZERO {
            return Some(separation);
        }
        return Some((perpendicular(line), Number::ZERO));
    };

    if !span.iter().any(|edge| leaves(line, second_edge, *edge))
        && span
            .iter()
            .all(|edge| determinant(line, second_edge, *edge) == Number::ZERO)
    {
        if determinant(line, second_edge, offset) != Number::ZERO {
            return None;
        }
        // A shared plane has zero depth along either normal. Its in-plane
        // separating axes still distinguish disjoint coplanar hulls.
        return edges
            .into_iter()
            .filter_map(|edge| cross(edge, plane).unit())
            .map(|axis| overlap_on_axis(first, second, axis))
            .fold(Some((plane, Number::ZERO)), keep_shallower);
    }

    let mut best = None;
    for (index, &edge) in edges.iter().enumerate() {
        for &next in &edges[index + 1..] {
            if let Some(axis) = cross(edge, next).unit() {
                best = keep_shallower(best, overlap_on_axis(first, second, axis));
            }
        }
    }
    best
}

/// Whether an edge certainly leaves the plane of two others. A false answer says nothing.
fn leaves(a: Vector3, b: Vector3, edge: Vector3) -> bool {
    let size = |v: Vector3| Vector3::new(v.x.abs(), v.y.abs(), v.z.abs());
    let [across, within] = [a.cross(b), {
        let (a, b) = (size(a), size(b));
        Vector3::new(
            a.y * b.z + a.z * b.y,
            a.z * b.x + a.x * b.z,
            a.x * b.y + a.y * b.x,
        )
    }];
    let leaves = across.dot(edge).abs() > within.dot(size(edge)) / n(1 << 18);
    debug_assert!(!leaves || determinant(a, b, edge) != Number::ZERO);
    leaves
}

fn keep_shallower(
    best: Option<(Vector3, Number)>,
    candidate: (Vector3, Number),
) -> Option<(Vector3, Number)> {
    if best.is_none_or(|(_, depth)| candidate.1 < depth) {
        Some(candidate)
    } else {
        best
    }
}

fn overlap_on_axis(first: Hull, second: Hull, axis: Vector3) -> (Vector3, Number) {
    let (first_min, first_max) = first.project(axis);
    let (second_min, second_max) = second.project(axis);
    let positive = projection_gap(second, first, axis, second_max, first_min);
    let negative = projection_gap(first, second, axis, first_max, second_min);
    if positive <= negative {
        (axis, positive)
    } else {
        (-axis, negative)
    }
}

fn projection_gap(
    high_hull: Hull,
    low_hull: Hull,
    axis: Vector3,
    high: Number,
    low: Number,
) -> Number {
    let rounded = high - low;
    let scale = high_hull
        .projection_scale()
        .max(low_hull.projection_scale());
    let margin = scale / n(1 << 19);
    if rounded.abs() > margin {
        return rounded;
    }
    projection_gap_exact(high_hull, low_hull, axis)
}

pub(crate) fn projection_gap_exact(high: Hull, low: Hull, axis: Vector3) -> Number {
    let [a, b, c, d] = high.support(axis);
    let [e, f, g, h] = low.support(-axis);
    dot_sum(axis, [a, b, c, d, -e, -f, -g, -h])
}
