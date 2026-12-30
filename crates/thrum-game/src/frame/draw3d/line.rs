//! Tracers and lines, and the joints that every line of a picture is drawn from.
pub(crate) mod argument;
use super::settling::{Caller, Lasting, Notices, Settling};
use glam::Vec3 as Point;

use crate::{Color, Spot3d, frame::sight::Sight, ids::location::Made};

/// A tracer is a warm white.
const WARM: Color = Color::rgb(1.0, 0.72, 0.38);
/// How bright each kind is, in times the brightness of white paper in the same picture.
const TRACER_GLOW: f32 = 8.0;
const LINE_GLOW: f32 = 1.5;

/// Where a line has a corner or an end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Joint {
    pub(crate) at: [f32; 3],
    /// The way out of the ground that a flat ribbon lies on. Any other faces the eye.
    pub(crate) up: Option<[f32; 3]>,
    /// How much of its colour is left, from 1 to 0.
    pub(crate) fade: f32,
}

/// One line of a picture, through some of its joints.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ribbon {
    pub(crate) kind: DrawnLineKind3d,
    pub(crate) first: usize,
    pub(crate) count: usize,
    pub(crate) width: f32,
    pub(crate) color: Color,
    /// In times the brightness of white paper. One that lies on the ground has none and is lit.
    pub(crate) glow: f32,
    pub(crate) flat: bool,
    #[cfg_attr(
        not(all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only a tool beside a drawn game asks")
    )]
    pub(crate) made: Made,
}

impl Ribbon {
    pub(crate) fn joints<'a>(&self, all: &'a [Joint]) -> &'a [Joint] {
        &all[self.first..self.first + self.count]
    }

    pub(crate) fn read(&self, all: &[Joint]) -> DrawnLine3d {
        DrawnLine3d {
            kind: self.kind,
            points: self.joints(all).iter().map(|joint| joint.at).collect(),
            width: self.width,
            color: self.color,
        }
    }

    pub(super) fn shows(&self, all: &[Joint], sight: &Sight) -> bool {
        self.joints(all)
            .windows(2)
            .any(|pair| sight.sees_line([pair[0].at, pair[1].at], self.width))
    }
}

/// What a line of a 3D picture was drawn with.
///
/// ```
/// fn flies(line: &thrum::DrawnLine3d) -> bool { line.kind == thrum::DrawnLineKind3d::Tracer }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DrawnLineKind3d {
    /// [`Draw3d::tracer`](crate::Draw3d::tracer).
    ///
    /// ```
    /// let _kind = thrum::DrawnLineKind3d::Tracer;
    /// ```
    Tracer,
    /// [`Draw3d::trail`](crate::Draw3d::trail).
    ///
    /// ```
    /// let _kind = thrum::DrawnLineKind3d::Trail;
    /// ```
    Trail,
    /// [`Draw3d::line`](crate::Draw3d::line).
    ///
    /// ```
    /// let _kind = thrum::DrawnLineKind3d::Line;
    /// ```
    Line,
}

/// A tracer, a trail or a line of the last 3D picture, returned by
/// [`crate::TestScreen::lines3d`].
///
/// ```
/// fn front(line: &thrum::DrawnLine3d) -> Option<&[f32; 3]> { line.points.last() }
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DrawnLine3d {
    /// What drew it.
    ///
    /// ```
    /// fn kind(line: &thrum::DrawnLine3d) -> thrum::DrawnLineKind3d { line.kind }
    /// ```
    pub kind: DrawnLineKind3d,
    /// Its corners from the back to the front, as this picture has it.
    ///
    /// ```
    /// fn corners(line: &thrum::DrawnLine3d) -> usize { line.points.len() }
    /// ```
    pub points: Vec<[f32; 3]>,
    /// Its width in metres.
    ///
    /// ```
    /// fn wide(line: &thrum::DrawnLine3d) -> bool { line.width > 0.1 }
    /// ```
    pub width: f32,
    /// Its colour.
    ///
    /// ```
    /// fn color(line: &thrum::DrawnLine3d) -> thrum::Color { line.color }
    /// ```
    pub color: Color,
}

struct Tracer {
    from: Spot3d,
    to: Spot3d,
    /// Its two ends, once a picture found them. They stay when the gun moves on.
    ends: Option<[Point; 2]>,
    speed: f32,
    length: f32,
    width: f32,
    color: Color,
    flight: Lasting,
    caller: Caller,
}

struct Line3d {
    from: Spot3d,
    to: Spot3d,
    width: f32,
    color: Color,
    caller: Caller,
    lasting: Lasting,
}

#[derive(Default)]
pub(super) struct Lines {
    tracers: Vec<Tracer>,
    lines: Vec<Line3d>,
}

#[cfg(feature = "multiplayer")]
impl Lines {
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        // One that no picture has found the ends of yet does not fly when one is gone.
        self.tracers.retain_mut(|tracer| {
            tracer.from.renumber(renumbered) & tracer.to.renumber(renumbered)
                || tracer.ends.is_some()
        });
        self.lines
            .retain_mut(|line| line.from.renumber(renumbered) & line.to.renumber(renumbered));
    }
}

/// Borrow only this picture's output. A trail and a line share the same strip format.
pub(super) struct Strokes<'a> {
    pub(super) joints: &'a mut Vec<Joint>,
    pub(super) ribbons: &'a mut Vec<Ribbon>,
}
impl Strokes<'_> {
    /// Add a line through `joints` to the picture.
    pub(super) fn add_ribbon(
        &mut self,
        kind: DrawnLineKind3d,
        joints: impl IntoIterator<Item = Joint>,
        width: f32,
        color: Color,
        flat: bool,
        caller: Caller,
    ) {
        let first = self.joints.len();
        self.joints.extend(joints);
        let count = self.joints.len() - first;
        // One that ends beyond all numbers has no way to go.
        let long = |pair: &[Joint]| {
            Point::from_array(pair[0].at)
                .distance_squared(pair[1].at.into())
                .is_finite()
        };
        if count < 2 || !self.joints[first..].windows(2).all(long) {
            self.joints.truncate(first);
            return;
        }
        self.ribbons.push(Ribbon {
            kind,
            first,
            count,
            width,
            color,
            glow: match kind {
                _ if flat => 0.0,
                DrawnLineKind3d::Tracer => TRACER_GLOW,
                DrawnLineKind3d::Trail | DrawnLineKind3d::Line => LINE_GLOW,
            },
            flat,
            made: caller.into(),
        });
    }
}
impl Lines {
    pub(super) fn settle(
        &mut self,
        picture: &Settling<'_>,
        strokes: &mut Strokes<'_>,
        notes: &mut Notices,
    ) {
        self.tracers.retain_mut(|tracer| {
            if tracer.ends.is_none() {
                for spot in [tracer.from, tracer.to] {
                    let Some(place) = picture.place(spot) else {
                        notes.lost("tracer", spot, tracer.caller);
                        return false;
                    };
                    let at = Point::from_array(place.at);
                    tracer.ends = Some([tracer.ends.map_or(at, |[from, _]| from), at]);
                }
            }
            let Some([from, to]) = tracer.ends else {
                return false;
            };
            tracer.flight.shows(picture.now);
            #[expect(clippy::cast_possible_truncation, reason = "a flight of a few seconds")]
            let flown = tracer.flight.age(picture.now) as f32 * tracer.speed;
            let far = from.distance(to);
            if flown >= far || !far.is_finite() {
                return false;
            }
            let way = (to - from) / far;
            // It leaves whole, so that a shot across a room shows in its one picture.
            let ends = [flown, (flown + tracer.length).min(far)];
            strokes.add_ribbon(
                DrawnLineKind3d::Tracer,
                ends.map(|along| Joint {
                    at: (from + way * along).to_array(),
                    up: None,
                    fade: 1.0,
                }),
                tracer.width,
                tracer.color,
                false,
                tracer.caller,
            );
            true
        });
        self.lines.retain_mut(|line| {
            if !line.lasting.shows(picture.now) {
                return false;
            }
            let mut ends = [[0.0; 3]; 2];
            for (end, spot) in ends.iter_mut().zip([line.from, line.to]) {
                let Some(place) = picture.place(spot) else {
                    // One that lasts ends with what it hangs on.
                    if line.lasting.age(picture.now) <= 0.0 {
                        notes.lost("line", spot, line.caller);
                    }
                    return false;
                };
                *end = place.at;
            }
            let joints = ends.map(|at| Joint {
                at,
                up: None,
                fade: 1.0,
            });
            strokes.add_ribbon(
                DrawnLineKind3d::Line,
                joints,
                line.width,
                line.color,
                false,
                line.caller,
            );
            true
        });
    }
}
