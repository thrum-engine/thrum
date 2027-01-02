//! Drawn 2D shapes for one picture or a lasting time.
//!
//! Shapes are screen state kept in [`Looks`](crate::frame::look::Looks). They never write a
//! component, a resource or the tick page. After each picture's frame functions run,
//! [`ScreenShapes::settle`] validates finiteness, computes each shape's frame-row count in the
//! settled camera view, and enforces the scene's frame-row capacity whole per shape. The test
//! screen reads the settled list, and the play host expands each settled shape into frame rows
//! of the scene's one sprite draw using frames of the SDK's embedded shape sheet.

use crate::{Color, Rect, Shape2d, Vec2, ids::location::Made, vec2};

/// The default headless viewport extent when no window or offscreen surface is attached.
pub(crate) const DEFAULT_VIEWPORT: [f32; 2] = [1280.0, 720.0];

/// Maximum segments emitted for a ring.
const MAX_RING_SEGMENTS: u32 = 128;

/// Minimum segments emitted for a ring so small circles stay round.
const MIN_RING_SEGMENTS: u32 = 12;

/// What kind of shape a frame function drew, as the test screen reports it.
///
/// ```
/// fn is_ring(shape: &thrum::DrawnShape) -> bool {
///     matches!(shape.kind, thrum::DrawnShapeKind::Ring)
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum DrawnShapeKind {
    /// A filled rectangle drawn with [`Draw2d::rect`](crate::Draw2d::rect).
    ///
    /// ```
    /// assert_eq!(thrum::DrawnShapeKind::Rect, thrum::DrawnShapeKind::Rect);
    /// ```
    Rect,
    /// A straight line drawn with [`Draw2d::line`](crate::Draw2d::line), ending at `to`.
    ///
    /// ```
    /// let kind = thrum::DrawnShapeKind::Line { to: thrum::vec2(2, 0) };
    /// assert!(matches!(kind, thrum::DrawnShapeKind::Line { .. }));
    /// ```
    Line {
        /// The line's second endpoint in world units.
        ///
        /// ```
        /// let kind = thrum::DrawnShapeKind::Line { to: thrum::vec2(2, 0) };
        /// if let thrum::DrawnShapeKind::Line { to } = kind { assert_eq!(to, thrum::vec2(2, 0)); }
        /// ```
        to: Vec2,
    },
    /// A line through a sequence of points drawn with [`Draw2d::polyline`](crate::Draw2d::polyline).
    ///
    /// ```
    /// let kind = thrum::DrawnShapeKind::Polyline { points: vec![thrum::Vec2::ZERO] };
    /// assert!(matches!(kind, thrum::DrawnShapeKind::Polyline { .. }));
    /// ```
    Polyline {
        /// The polyline's vertices in world units, in order.
        ///
        /// ```
        /// let kind = thrum::DrawnShapeKind::Polyline { points: vec![thrum::Vec2::ZERO] };
        /// if let thrum::DrawnShapeKind::Polyline { points } = kind { assert_eq!(points.len(), 1); }
        /// ```
        points: Vec<Vec2>,
    },
    /// A filled disc drawn with [`Draw2d::circle`](crate::Draw2d::circle).
    ///
    /// ```
    /// assert_eq!(thrum::DrawnShapeKind::Circle, thrum::DrawnShapeKind::Circle);
    /// ```
    Circle,
    /// A circle's outline drawn with [`Draw2d::ring`](crate::Draw2d::ring).
    ///
    /// ```
    /// assert_eq!(thrum::DrawnShapeKind::Ring, thrum::DrawnShapeKind::Ring);
    /// ```
    Ring,
    /// A [`Shape2d`] drawn with [`Draw2d::shape`](crate::Draw2d::shape).
    ///
    /// ```
    /// let kind = thrum::DrawnShapeKind::Shape(thrum::Shape2d::circle(1));
    /// assert!(matches!(kind, thrum::DrawnShapeKind::Shape(_)));
    /// ```
    Shape(
        /// The [`Shape2d`] specification drawn.
        ///
        /// ```
        /// let thrum::DrawnShapeKind::Shape(_spec) = thrum::DrawnShapeKind::Shape(thrum::Shape2d::circle(1)) else { unreachable!() };
        /// ```
        Shape2d,
    ),
}

/// A shape drawn in a picture, as the test screen reports it.
///
/// ```
/// fn place(shape: &thrum::DrawnShape) -> thrum::Vec2 { shape.at }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnShape {
    /// Which kind of shape was drawn.
    ///
    /// ```
    /// fn kind(shape: &thrum::DrawnShape) -> &thrum::DrawnShapeKind { &shape.kind }
    /// ```
    pub kind: DrawnShapeKind,
    /// The world place of the shape: the centre of a rectangle, disc, ring or [`Shape2d`],
    /// or the first point of a line or polyline.
    ///
    /// ```
    /// fn place(shape: &thrum::DrawnShape) -> thrum::Vec2 { shape.at }
    /// ```
    pub at: Vec2,
    /// Width and height in world units: the rectangle's extent, the diameter of a disc or
    /// ring, the bounding extent of a line or polyline, or the [`Shape2d`]'s size.
    ///
    /// ```
    /// fn size(shape: &thrum::DrawnShape) -> thrum::Vec2 { shape.size }
    /// ```
    pub size: Vec2,
    /// The shape's colour, with its opacity.
    ///
    /// ```
    /// fn colour(shape: &thrum::DrawnShape) -> thrum::Color { shape.color }
    /// ```
    pub color: Color,
    /// The stroke width in world units for a line, polyline or ring, or `None` when omitted
    /// (one output pixel wide) or not a stroke.
    ///
    /// ```
    /// fn hairline(shape: &thrum::DrawnShape) -> bool { shape.width.is_none() }
    /// ```
    pub width: Option<f32>,
    /// The dash pattern `[on, off]` in world units for a dashed line or polyline.
    ///
    /// ```
    /// fn is_dashed(shape: &thrum::DrawnShape) -> bool { shape.dashed.is_some() }
    /// ```
    pub dashed: Option<[f32; 2]>,
    /// The sprite layer.
    ///
    /// ```
    /// fn layer(shape: &thrum::DrawnShape) -> i32 { shape.layer }
    /// ```
    pub layer: i32,
    /// Explicit sort value within the layer, if set.
    ///
    /// ```
    /// fn sort_value(shape: &thrum::DrawnShape) -> Option<f32> { shape.sort }
    /// ```
    pub sort: Option<f32>,
    /// Drawn at its own colours in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn bright(shape: &thrum::DrawnShape) -> bool { shape.unlit }
    /// ```
    pub unlit: bool,
    /// How much of its colour it adds to what is under it, from 0 to 1.
    ///
    /// ```
    /// fn halo(shape: &thrum::DrawnShape) -> bool { shape.glow > 0.0 }
    /// ```
    pub glow: f32,
    /// How many frame rows this shape takes in the current picture's view.
    ///
    /// ```
    /// fn row_count(shape: &thrum::DrawnShape) -> u32 { shape.rows }
    /// ```
    pub rows: u32,
}

#[derive(Clone)]
pub(crate) enum PendingGeometry {
    Rect(Rect),
    Line { from: Vec2, to: Vec2 },
    Polyline(Vec<Vec2>),
    Circle { at: Vec2, radius: f32 },
    Ring { at: Vec2, radius: f32 },
    Shape { shape: Shape2d, at: Vec2 },
}

#[derive(Clone)]
pub(crate) struct PendingShape {
    pub(crate) geometry: PendingGeometry,
    pub(crate) color: Color,
    pub(crate) width: Option<f32>,
    pub(crate) dashed: Option<[f32; 2]>,
    pub(crate) layer: i32,
    pub(crate) sort: Option<f32>,
    pub(crate) unlit: bool,
    pub(crate) glow: f32,
    /// `None` lasts only the picture it was drawn for.
    duration: Option<f32>,
    visible_since: Option<f32>,
    made: Made,
}

impl PendingShape {
    #[cfg_attr(feature = "dev", track_caller)]
    fn new(geometry: PendingGeometry, color: Color) -> Self {
        Self {
            geometry,
            color,
            width: None,
            dashed: None,
            layer: 0,
            sort: None,
            unlit: false,
            glow: 0.0,
            duration: None,
            visible_since: None,
            made: Made::here(),
        }
    }

    fn is_valid(&self) -> bool {
        if !self.color.0.iter().all(|c| c.float().is_finite()) {
            return false;
        }
        if let Some(width) = self.width
            && (!width.is_finite() || width <= 0.0)
        {
            return false;
        }
        if let Some([on, off]) = self.dashed
            && (!on.is_finite() || !off.is_finite() || on <= 0.0 || off < 0.0)
        {
            return false;
        }
        if let Some(sort) = self.sort
            && !sort.is_finite()
        {
            return false;
        }
        match &self.geometry {
            PendingGeometry::Rect(rect) => finite_vec2(rect.min) && finite_vec2(rect.max),
            PendingGeometry::Line { from, to } => finite_vec2(*from) && finite_vec2(*to),
            PendingGeometry::Polyline(points) => points.iter().all(|point| finite_vec2(*point)),
            PendingGeometry::Circle { at, radius } | PendingGeometry::Ring { at, radius } => {
                finite_vec2(*at) && radius.is_finite() && *radius >= 0.0
            }
            PendingGeometry::Shape { shape, at } => finite_vec2(*at) && finite_vec2(shape.size),
        }
    }

    fn row_count(&self, view: ShapeView) -> u32 {
        match &self.geometry {
            PendingGeometry::Rect(_)
            | PendingGeometry::Circle { .. }
            | PendingGeometry::Shape { .. } => 1,
            PendingGeometry::Line { from, to } => {
                let a = [from.x.float(), from.y.float()];
                let b = [to.x.float(), to.y.float()];
                if let Some([on, off]) = self.dashed
                    && off > 0.0
                {
                    let width = self.width.unwrap_or(1.0 / view.pixels_per_unit);
                    let mut count = 0u32;
                    for_each_dash(a, b, 0.0, on, off, view, width * 0.5, |_, _, _, _| {
                        count = count.saturating_add(1);
                    });
                    count
                } else {
                    1
                }
            }
            PendingGeometry::Polyline(points) => {
                if points.len() < 2 {
                    return 0;
                }
                if let Some([on, off]) = self.dashed
                    && off > 0.0
                {
                    let width = self.width.unwrap_or(1.0 / view.pixels_per_unit);
                    let mut count = 0u32;
                    let mut arc = 0.0f32;
                    for pair in points.windows(2) {
                        let a = [pair[0].x.float(), pair[0].y.float()];
                        let b = [pair[1].x.float(), pair[1].y.float()];
                        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                        for_each_dash(a, b, arc, on, off, view, width * 0.5, |_, _, _, _| {
                            count = count.saturating_add(1);
                        });
                        arc += length;
                    }
                    count
                } else {
                    u32::try_from(points.len() - 1).unwrap_or(u32::MAX)
                }
            }
            PendingGeometry::Ring { radius, .. } => ring_segments(*radius, view.pixels_per_unit),
        }
    }

    fn to_drawn(&self, rows: u32) -> DrawnShape {
        let (kind, at, size) = match &self.geometry {
            PendingGeometry::Rect(rect) => {
                let min_x = rect.min.x.float().min(rect.max.x.float());
                let max_x = rect.min.x.float().max(rect.max.x.float());
                let min_y = rect.min.y.float().min(rect.max.y.float());
                let max_y = rect.min.y.float().max(rect.max.y.float());
                (
                    DrawnShapeKind::Rect,
                    vec2(f32::midpoint(min_x, max_x), f32::midpoint(min_y, max_y)),
                    vec2(max_x - min_x, max_y - min_y),
                )
            }
            PendingGeometry::Line { from, to } => (
                DrawnShapeKind::Line { to: *to },
                *from,
                vec2(
                    (to.x.float() - from.x.float()).abs(),
                    (to.y.float() - from.y.float()).abs(),
                ),
            ),
            PendingGeometry::Polyline(points) => {
                let first = points.first().copied().unwrap_or(Vec2::ZERO);
                let (min_x, max_x, min_y, max_y) = points.iter().fold(
                    (
                        first.x.float(),
                        first.x.float(),
                        first.y.float(),
                        first.y.float(),
                    ),
                    |(min_x, max_x, min_y, max_y), p| {
                        let x = p.x.float();
                        let y = p.y.float();
                        (min_x.min(x), max_x.max(x), min_y.min(y), max_y.max(y))
                    },
                );
                (
                    DrawnShapeKind::Polyline {
                        points: points.clone(),
                    },
                    first,
                    vec2(max_x - min_x, max_y - min_y),
                )
            }
            PendingGeometry::Circle { at, radius } => {
                let diameter = *radius * 2.0;
                (DrawnShapeKind::Circle, *at, vec2(diameter, diameter))
            }
            PendingGeometry::Ring { at, radius } => {
                let diameter = *radius * 2.0;
                (DrawnShapeKind::Ring, *at, vec2(diameter, diameter))
            }
            PendingGeometry::Shape { shape, at } => {
                (DrawnShapeKind::Shape(*shape), *at, shape.size)
            }
        };
        DrawnShape {
            kind,
            at,
            size,
            color: self.color,
            width: self.width,
            dashed: self.dashed,
            layer: self.layer,
            sort: self.sort,
            unlit: self.unlit,
            glow: self.glow,
            rows,
        }
    }
}

fn finite_vec2(v: Vec2) -> bool {
    v.x.float().is_finite() && v.y.float().is_finite()
}

/// The settled camera bounds used to count dashes and ring segments.
#[derive(Clone, Copy)]
pub(crate) struct ShapeView {
    pub(crate) min: [f32; 2],
    pub(crate) max: [f32; 2],
    pub(crate) pixels_per_unit: f32,
}

impl ShapeView {
    pub(crate) fn from_camera(camera: crate::Camera2d, viewport: Option<[f32; 2]>) -> Self {
        let extent = viewport.unwrap_or(DEFAULT_VIEWPORT);
        let (density, exact) = camera.bounds(extent);
        let size = exact.unwrap_or_else(|| extent.map(|axis| axis / density));
        let half = size.map(|axis| axis * 0.5);
        let shown = camera.shown();
        Self {
            min: [shown[0] - half[0], shown[1] - half[1]],
            max: [shown[0] + half[0], shown[1] + half[1]],
            pixels_per_unit: density.max(0.000_001),
        }
    }
}

/// Number of segments for a ring so no edge is more than half an output pixel from the true
/// circle, capped at 128.
pub(crate) fn ring_segments(radius: f32, pixels_per_unit: f32) -> u32 {
    let r_px = (radius * pixels_per_unit).max(0.0);
    if r_px <= 0.5 {
        return MIN_RING_SEGMENTS;
    }
    let cos_half = (1.0 - 0.5 / r_px).clamp(-1.0, 1.0);
    let half_angle = cos_half.acos();
    if half_angle <= 0.0 {
        return MAX_RING_SEGMENTS;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "segment count is positive and clamped to 12..=128"
    )]
    let count = (std::f32::consts::PI / half_angle).ceil() as u32;
    count.clamp(MIN_RING_SEGMENTS, MAX_RING_SEGMENTS)
}

/// Clip segment `a -> b` against axis-aligned box `[min, max]`, returning parametric `[t0, t1]`.
fn clip_segment(a: [f32; 2], b: [f32; 2], min: [f32; 2], max: [f32; 2]) -> Option<(f32, f32)> {
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    for axis in 0..2 {
        let d = b[axis] - a[axis];
        if d.abs() < 1e-12 {
            if a[axis] < min[axis] || a[axis] > max[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut near = (min[axis] - a[axis]) * inv;
            let mut far = (max[axis] - a[axis]) * inv;
            if near > far {
                std::mem::swap(&mut near, &mut far);
            }
            t0 = t0.max(near);
            t1 = t1.min(far);
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((t0, t1))
}

/// Visit each visible dash along segment `a -> b` starting at arc-length `arc_start`.
/// The two booleans report whether the dash reaches the segment's start or end vertex.
pub(crate) fn for_each_dash(
    a: [f32; 2],
    b: [f32; 2],
    arc_start: f32,
    on: f32,
    off: f32,
    view: ShapeView,
    pad: f32,
    mut visit: impl FnMut([f32; 2], [f32; 2], bool, bool),
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length = dx.hypot(dy);
    if !length.is_finite() || length <= 1e-9 {
        return;
    }
    let min = [view.min[0] - pad, view.min[1] - pad];
    let max = [view.max[0] + pad, view.max[1] + pad];
    let Some((t0, t1)) = clip_segment(a, b, min, max) else {
        return;
    };
    let period = f64::from(on) + f64::from(off);
    if !period.is_finite() || period <= 1e-9 {
        return;
    }
    let arc_start64 = f64::from(arc_start);
    let length64 = f64::from(length);
    let on64 = f64::from(on);
    let s_start = arc_start64 + f64::from(t0) * length64;
    let s_end = arc_start64 + f64::from(t1) * length64;
    let seg_end = arc_start64 + length64;
    let start_idx = (s_start / period).floor().max(0.0);
    if !start_idx.is_finite() || start_idx >= u64::MAX as f64 {
        return;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "start_idx is non-negative, finite, and bounded below u64::MAX"
    )]
    let mut k = start_idx as u64;
    if (k as f64) * period + on64 <= s_start {
        let Some(next) = k.checked_add(1) else {
            return;
        };
        k = next;
    }
    while (k as f64) * period < s_end {
        let d0 = ((k as f64) * period).max(arc_start64);
        let d1 = ((k as f64) * period + on64).min(seg_end);
        if d1 > d0 && d1 > s_start && d0 < s_end {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "segment parameters lie in [0, 1] and interpolate f32 endpoints"
            )]
            let u0 = ((d0 - arc_start64) / length64) as f32;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "segment parameters lie in [0, 1] and interpolate f32 endpoints"
            )]
            let u1 = ((d1 - arc_start64) / length64) as f32;
            let at_start = (d0 - arc_start64).abs() <= 1e-6;
            let at_end = (seg_end - d1).abs() <= 1e-6;
            visit(
                [a[0] + dx * u0, a[1] + dy * u0],
                [a[0] + dx * u1, a[1] + dy * u1],
                at_start,
                at_end,
            );
        }
        let Some(next) = k.checked_add(1) else {
            break;
        };
        k = next;
    }
}

/// Screen state for drawn shapes in one picture.
#[derive(Default)]
pub(crate) struct ScreenShapes {
    /// Shapes queued by frame functions or carried from a lasting draw.
    pending: Vec<PendingShape>,
    /// Shapes accepted for the current picture, with their settled row counts.
    pub(crate) settled: Vec<DrawnShape>,
    /// Which line of the game drew each of them.
    pub(crate) made: Vec<Made>,
    /// Shapes dropped in the current picture because of non-finite values.
    pub(crate) dropped_invalid: u32,
    /// Shapes dropped in the current picture because they exceeded the frame-row limit.
    pub(crate) dropped_limit: u32,
    limit_reported: bool,
    invalid_reported: bool,
}

impl ScreenShapes {
    pub(crate) fn submitted(&mut self, now: f32) {
        for shape in &mut self.pending {
            shape.visible_since.get_or_insert(now);
        }
    }

    pub(crate) fn begin(&mut self, time: f32) {
        self.pending.retain(|shape| {
            shape.duration.is_some_and(|duration| {
                shape
                    .visible_since
                    .is_none_or(|since| since + duration > time)
            })
        });
        self.settled.clear();
        self.made.clear();
        self.dropped_invalid = 0;
        self.dropped_limit = 0;
    }

    /// Validate queued shapes, count their frame rows in `view`, and drop whole any shape
    /// that does not fit in the remaining frame-row capacity.
    pub(crate) fn settle(&mut self, view: ShapeView, remaining_rows: usize) {
        self.settled.clear();
        self.made.clear();
        self.dropped_invalid = 0;
        self.dropped_limit = 0;
        let mut used = 0usize;
        let mut kept = Vec::with_capacity(self.pending.len());
        for shape in self.pending.drain(..) {
            if !shape.is_valid() {
                self.dropped_invalid = self.dropped_invalid.saturating_add(1);
                continue;
            }
            let rows = shape.row_count(view);
            if used.saturating_add(rows as usize) > remaining_rows {
                self.dropped_limit = self.dropped_limit.saturating_add(1);
                // Keep already-live lasting shapes if a transient spike crowded this picture;
                // drop newly drawn shapes that did not fit.
                if shape.visible_since.is_some() {
                    kept.push(shape);
                }
                continue;
            }
            used += rows as usize;
            self.settled.push(shape.to_drawn(rows));
            self.made.push(shape.made);
            kept.push(shape);
        }
        self.pending = kept;
    }

    #[cfg_attr(
        not(thrum_play),
        expect(dead_code, reason = "the play host counts dropped draws")
    )]
    pub(crate) fn dropped_total(&self) -> u32 {
        self.dropped_invalid.saturating_add(self.dropped_limit)
    }

    pub(crate) fn limit_diagnostic(&mut self, limit: usize) -> Option<String> {
        if self.dropped_limit == 0 {
            self.limit_reported = false;
            return None;
        }
        if std::mem::replace(&mut self.limit_reported, true) {
            return None;
        }
        Some(format!(
            "Draw2d: {} shapes past the scene's frame-row limit of {} were not drawn in this picture. Draw fewer shapes, give them shorter lasting times, or increase Game::max_entities(..).",
            self.dropped_limit, limit
        ))
    }

    pub(crate) fn invalid_diagnostic(&mut self) -> Option<String> {
        if self.dropped_invalid == 0 {
            self.invalid_reported = false;
            return None;
        }
        if std::mem::replace(&mut self.invalid_reported, true) {
            return None;
        }
        Some(format!(
            "Draw2d: {} shapes with non-finite or non-positive values were dropped in this picture.",
            self.dropped_invalid
        ))
    }

    fn push(&mut self, shape: PendingShape) -> usize {
        let index = self.pending.len();
        self.pending.push(shape);
        index
    }

    fn at_mut(&mut self, index: usize) -> &mut PendingShape {
        &mut self.pending[index]
    }
}
pub(crate) mod argument;
