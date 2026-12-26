//! Which solid things a 3D picture outlines: those that it has in sight, and of too many the nearest.
use glam::Vec3;
use thrum_nav_overlay::OverlayMark;

use super::{Shape, Thing, outline, vector};
use crate::frame::camera3d::View;

/// The most lines that colliders give one picture, which is what four thousand balls take.
const OUTLINES: usize = 240_000;

/// What a picture has in sight: a cone that goes through its corners. The lens bends nothing out of it.
#[derive(Clone, Copy)]
struct Sight {
    eye: Vec3,
    ahead: Vec3,
    /// The angle from the middle of the picture to its corners.
    corner: f32,
}

impl Sight {
    fn of(view: View, extent: [f32; 2]) -> Self {
        let wide = extent[0] / extent[1].max(1.0);
        let up = (view.fov.to_radians() * 0.5).tan();
        Self {
            eye: view.eye.into(),
            ahead: Vec3::from(view.forward()),
            corner: (up * wide.hypot(1.0)).atan(),
        }
    }

    /// How far off a thing is, or nothing for one that is out of sight.
    fn away(self, thing: &Thing) -> Option<f32> {
        let balls = thing.shapes.iter().map(|shape| ball(shape, thing.height));
        let away = balls.filter_map(|(middle, radius)| {
            let to = middle - self.eye;
            let far = to.length();
            if far <= radius {
                return Some(0.0);
            }
            let off = (to.dot(self.ahead) / far).clamp(-1.0, 1.0).acos();
            let seen = off - (radius / far).asin() <= self.corner;
            seen.then_some(far - radius)
        });
        away.min_by(f32::total_cmp)
    }
}

/// A ball that holds the shape.
fn ball(shape: &Shape, height: f32) -> (Vec3, f32) {
    match shape {
        Shape::Flat { at, half, .. } => {
            let middle = Vec3::new(at[0], height, at[1]);
            (middle, half[0].hypot(half[1]))
        }
        Shape::Corners(corners) => {
            let corners = corners.iter().map(|at| Vec3::new(at[0], height, at[1]));
            let middle = corners.clone().next().unwrap_or_default();
            let far = corners.map(|at| at.distance(middle));
            (middle, far.fold(0.0, f32::max))
        }
        Shape::Deep(shape) => {
            let (middle, half) = shape.boxed();
            let corner = half.map(|edge| vector(edge).length_squared());
            (vector(middle), corner.iter().sum::<f32>().sqrt())
        }
    }
}

/// Outline what the picture has in sight. Returns how many of those things there was no room for, which are
/// the farthest off.
pub(super) fn outlines<'t>(
    things: impl Iterator<Item = &'t Thing>,
    view: View,
    extent: [f32; 2],
    marks: &mut Vec<OverlayMark>,
) -> usize {
    let sight = Sight::of(view, extent);
    let seen = things.filter_map(|thing| Some((sight.away(thing)?, thing)));
    let mut seen: Vec<_> = seen.collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    let first = marks.len();
    let mut left_out = 0;
    for (_, thing) in seen {
        if marks.len() - first < OUTLINES {
            outline(thing, marks);
        } else {
            left_out += 1;
        }
    }
    // What is nearest is drawn last, over the rest.
    marks[first..].reverse();
    left_out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Collider3d, Layer, Transform3d, game::dev::solid::Does};

    const EXTENT: [f32; 2] = [1600.0, 900.0];

    /// From the origin along -z.
    fn view() -> View {
        View {
            eye: [0.0; 3],
            rotation: glam::Quat::IDENTITY,
            fov: 60.0,
            near: 0.1,
            bend: 0.0,
        }
    }

    fn thing(collider: &Collider3d, at: Transform3d) -> Thing {
        let parts = collider.parts().iter();
        Thing {
            who: None,
            layer: Layer::new("things"),
            does: Does::Rules,
            shapes: parts.map(|part| Shape::Deep(part.placed(at))).collect(),
            height: 0.0,
        }
    }

    fn ball_at(x: i32, z: i32) -> Thing {
        thing(&Collider3d::sphere(0.5), Transform3d::at(x, 0, z))
    }

    #[test]
    fn only_what_is_in_sight_is_outlined_and_the_nearest_over_the_rest() {
        let far = ball_at(0, -20);
        let near = ball_at(0, -5);
        // Its middle is behind the eye, and it reaches past it.
        let ground = thing(&Collider3d::cuboid(80, 1, 80), Transform3d::at(0, -2, 9));
        let lines = |things: &[&Thing]| {
            let mut marks = Vec::new();
            let left_out = outlines(things.iter().copied(), view(), EXTENT, &mut marks);
            assert_eq!(left_out, 0);
            marks
        };
        for hidden in [ball_at(0, 5), ball_at(40, -10)] {
            assert_eq!(lines(&[&hidden]), []);
        }
        assert_eq!(lines(&[&ground]).len(), 12);
        let both = lines(&[&near, &far]);
        assert_eq!(both, lines(&[&far, &near]), "in whatever order they come");
        assert_eq!(both[60..], lines(&[&near]));
    }

    #[test]
    fn a_crowd_beyond_the_room_leaves_out_the_farthest_and_says_how_many() {
        let crowd: Vec<_> = (0..4100).map(|at| ball_at(at % 3 - 1, -5 - at)).collect();
        let mut marks = Vec::new();
        let left_out = outlines(crowd.iter().rev(), view(), EXTENT, &mut marks);
        assert_eq!((marks.len(), left_out), (OUTLINES, 100));
        let mut nearest = Vec::new();
        outline(&crowd[0], &mut nearest);
        nearest.reverse();
        assert_eq!(marks[OUTLINES - 60..], nearest);
    }
}
