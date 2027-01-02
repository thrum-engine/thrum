//! An authored influence for a place, independent of collision and of the choice of listener.
use super::place::SoundSpot;

/// A place whose influence is one inside and falls smoothly to zero outside.
/// Use it to change any number of layers, a room's echo or the rate of ambient events.
/// Supply world positions. A model attachment does not have a position until later in the picture.
///
/// ```
/// use thrum::prelude::*;
/// fn bank(mut audio: Audio) {
///     let spring = SoundZone::around(vec2(0, 0), 2.).fade(8.);
///     let flow = spring.weight(vec2(6, 0));
///     audio.layer(SoundLayer::new("spring").volume(flow), SoundAsset::new("sounds/stream"));
/// }
/// ```
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundZone {
    shape: Option<Shape>,
    fade: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Round([f32; 3], f32),
    Box([f32; 3], [f32; 3]),
}

fn position(point: impl Into<SoundSpot>) -> Option<[f32; 3]> {
    point
        .into()
        .0
        .position()
        .filter(|v| v.iter().all(|n| n.is_finite()))
}

impl SoundZone {
    /// A disc in a flat scene or a sphere in a deep one. The radius covers the full-strength part.
    /// A negative radius becomes zero. Nonfinite coordinates or radius disable the zone.
    ///
    /// ```
    /// let well = thrum::SoundZone::around([3., 1., 5.], 2.);
    /// assert_eq!(well.weight([4., 1., 5.]), 1.);
    /// ```
    pub fn around(centre: impl Into<SoundSpot>, radius: f32) -> Self {
        let shape = position(centre)
            .filter(|_| radius.is_finite())
            .map(|centre| Shape::Round(centre, radius.max(0.)));
        Self { shape, fade: 0. }
    }

    /// The rectangle or box between two opposite corners, in either order.
    /// Its sides follow the world axes. Invalid corners disable the zone.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let room = SoundZone::from_corners(vec2(-3, -5), vec2(3, 5));
    /// assert_eq!(room.weight(vec2(2, 1)), 1.0);
    /// ```
    pub fn from_corners(a: impl Into<SoundSpot>, b: impl Into<SoundSpot>) -> Self {
        let shape = position(a).zip(position(b)).map(|(a, b)| {
            Shape::Box(
                std::array::from_fn(|i| a[i].min(b[i])),
                std::array::from_fn(|i| a[i].max(b[i])),
            )
        });
        Self { shape, fade: 0. }
    }

    /// Fade across this many world units outside the boundary. The default, zero,
    /// keeps a sharp edge. Negative and nonfinite distances restore the sharp edge.
    ///
    /// ```
    /// let den = thrum::SoundZone::around([0.; 3], 3.).fade(4.);
    /// assert_eq!(den.weight([5., 0., 0.]), 0.5);
    /// ```
    pub fn fade(mut self, distance: f32) -> Self {
        self.fade = if distance.is_finite() {
            distance.max(0.)
        } else {
            0.
        };
        self
    }

    /// Influence at this point, from zero to one. With two dimensions, Z is zero.
    /// Invalid positions and unresolved attachments return zero.
    ///
    /// ```
    /// let cellar = thrum::SoundZone::from_corners([-2., -4., -2.], [2., 0., 2.]).fade(1.);
    /// assert_eq!(cellar.weight([0., 2., 0.]), 0.);
    /// ```
    pub fn weight(self, at: impl Into<SoundSpot>) -> f32 {
        let (Some(shape), Some(p)) = (self.shape, position(at)) else {
            return 0.;
        };
        let norm = |a: [f32; 3]| a[0].hypot(a[1]).hypot(a[2]);
        let outside = match shape {
            Shape::Round(centre, radius) => {
                norm(std::array::from_fn(|i| p[i] - centre[i])) - radius
            }
            Shape::Box(low, high) => {
                norm(std::array::from_fn(|i| p[i] - p[i].clamp(low[i], high[i])))
            }
        };
        if outside <= 0. {
            return 1.;
        }
        if outside >= self.fade {
            return 0.;
        }
        let t = 1. - outside / self.fade;
        t * t * (3. - 2. * t)
    }
}
