//! How a 3D scene's finished pictures are graded, on this player's screen.
use crate::{Color, Seconds};

/// The grade of a 3D scene's pictures: `scene.grade` gives the scene one, and a frame function changes it
/// with `Screen<Grade>`, at once or over a while.
///
/// It comes after the light, the lens and the game's own picture shader. The interface keeps its colours.
///
/// ```
/// use thrum::prelude::*;
/// const DREAM: Grade = Grade::plain().saturation(0.3).warmth(-0.4).highlights(Color::hex(0xdfe8ff));
/// #[derive(Event)] struct FellAsleep;
/// fn bedroom(scene: &mut Scene) { scene.grade(Grade::plain().warmth(0.2)); }
/// fn sleep(asleep: Events<FellAsleep>, mut grade: Screen<Grade>) {
///     for _ in asleep.read() { grade.ease_to(DREAM, seconds(2.0)); }
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// How warm the light is, from blue at −1 to orange at 1. At 0 it is as the scene has it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn fever(mut grade: Screen<Grade>) { grade.warmth = 0.6; }
    /// ```
    pub warmth: f32,
    /// How much colour there is: 0 is a grey picture, 1 the scene's own and 2 twice as much.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health { share: Num }
    /// fn fade(me: Me, all: Query<&Health>, mut grade: Screen<Grade>) {
    ///     if let Some(health) = me.character().and_then(|me| all.get(me)) {
    ///         grade.saturation = health.share.f32();
    ///     }
    /// }
    /// ```
    pub saturation: f32,
    /// How far light and dark part about middle grey: 1 is the scene's own.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn harsh(mut grade: Screen<Grade>) { grade.contrast = 1.4; }
    /// ```
    pub contrast: f32,
    /// What the dark parts are multiplied by. White leaves them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn teal(mut grade: Screen<Grade>) { grade.shadows = Color::hex(0xc8f0ff); }
    /// ```
    pub shadows: Color,
    /// What the light parts are multiplied by. White leaves them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn evening(mut grade: Screen<Grade>) { grade.highlights = Color::hex(0xffe2b8); }
    /// ```
    pub highlights: Color,
    ease: Option<Ease>,
}

/// The numbers of a grade: its warmth, saturation and contrast, and the light of its two colours.
type Numbers = [f32; 9];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    from: Numbers,
    to: Numbers,
    time: f32,
    /// The second of the screen's clock in which it first showed.
    start: Option<f64>,
}

impl Default for Grade {
    fn default() -> Self {
        Self::plain()
    }
}

impl Grade {
    /// The grade that changes nothing.
    ///
    /// ```
    /// assert_eq!(thrum::Grade::plain(), thrum::Grade::default());
    /// ```
    pub const fn plain() -> Self {
        Self {
            warmth: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            shadows: Color::WHITE,
            highlights: Color::WHITE,
            ease: None,
        }
    }

    /// Set how warm the light is, from blue at −1 to orange at 1.
    ///
    /// ```
    /// let _autumn = thrum::Grade::plain().warmth(0.4);
    /// ```
    #[must_use]
    pub const fn warmth(mut self, warmth: f32) -> Self {
        self.warmth = warmth;
        self
    }

    /// Set how much colour there is, from a grey picture at 0. The scene's own is 1.
    ///
    /// ```
    /// let _memory = thrum::Grade::plain().saturation(0.0);
    /// ```
    #[must_use]
    pub const fn saturation(mut self, share: f32) -> Self {
        self.saturation = share;
        self
    }

    /// Set how far light and dark part. The scene's own is 1.
    ///
    /// ```
    /// let _haze = thrum::Grade::plain().contrast(0.8);
    /// ```
    #[must_use]
    pub const fn contrast(mut self, share: f32) -> Self {
        self.contrast = share;
        self
    }

    /// Multiply the dark parts by a colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _night = Grade::plain().shadows(Color::hex(0x9fb8ff));
    /// ```
    #[must_use]
    pub const fn shadows(mut self, color: Color) -> Self {
        self.shadows = color;
        self
    }

    /// Multiply the light parts by a colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _dusk = Grade::plain().highlights(Color::hex(0xffd9a8));
    /// ```
    #[must_use]
    pub const fn highlights(mut self, color: Color) -> Self {
        self.highlights = color;
        self
    }

    /// Go over to another grade in this time, starting and stopping gently. Asking for the grade that it is
    /// on its way to, or has, changes nothing, so a frame function may ask in every picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Phase)] enum Hours { Day, Night }
    /// fn hours(hours: Phase<Hours>, mut grade: Screen<Grade>) {
    ///     let blue = Grade::plain().warmth(-0.5).saturation(0.6);
    ///     grade.ease_to(if hours.is(Hours::Night) { blue } else { Grade::plain() }, seconds(3.0));
    /// }
    /// ```
    pub fn ease_to(&mut self, other: Self, over: Seconds) {
        let to = other.numbers();
        let now = self.ease.map_or(self.numbers(), |ease| ease.to);
        if now.map(f32::to_bits) == to.map(f32::to_bits) {
            return;
        }
        let time = over.num().float().max(0.0);
        *self = if time > 0.0 {
            Self {
                ease: Some(Ease {
                    from: self.numbers(),
                    to,
                    time,
                    start: None,
                }),
                ..*self
            }
        } else {
            other
        };
    }

    fn numbers(&self) -> Numbers {
        let light = |color: Color| {
            let [r, g, b, _] = color.0.map(crate::Num::float);
            [r, g, b]
        };
        let ([a, b, c], [d, e, f]) = (light(self.shadows), light(self.highlights));
        [
            self.warmth,
            self.saturation,
            self.contrast,
            a,
            b,
            c,
            d,
            e,
            f,
        ]
    }

    fn of(numbers: Numbers) -> Self {
        let [warmth, saturation, contrast, a, b, c, d, e, f] = numbers;
        Self {
            warmth,
            saturation,
            contrast,
            shadows: Color::rgb(a, b, c),
            highlights: Color::rgb(d, e, f),
            ease: None,
        }
    }

    /// Bring what it goes over to as far as this second of the screen's clock.
    pub(crate) fn settle(&mut self, clock: f64) {
        let Some(mut ease) = self.ease else { return };
        let start = *ease.start.get_or_insert(clock);
        #[expect(clippy::cast_possible_truncation, reason = "a grade eases for seconds")]
        let share = ((clock - start) as f32 / ease.time).clamp(0.0, 1.0);
        if share >= 1.0 {
            *self = Self::of(ease.to);
            return;
        }
        let share = share * share * (3.0 - 2.0 * share);
        let shown = std::array::from_fn(|at| ease.from[at] + (ease.to[at] - ease.from[at]) * share);
        *self = Self {
            ease: Some(ease),
            ..Self::of(shown)
        };
    }

    /// What the display makes of it.
    #[cfg(all(
        feature = "play",
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn picture(&self) -> thrum_render::hook::GradePicture {
        use super::camera3d::finite;
        let [_, _, _, a, b, c, d, e, f] = self.numbers().map(|number| finite(number, 1.0));
        thrum_render::hook::GradePicture {
            warmth: finite(self.warmth, 0.0).clamp(-1.0, 1.0),
            saturation: finite(self.saturation, 1.0).clamp(0.0, 4.0),
            contrast: finite(self.contrast, 1.0).clamp(0.0, 4.0),
            shadows: [a, b, c],
            highlights: [d, e, f],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seconds;

    #[test]
    fn a_grade_goes_over_to_another_and_keeps_on_its_way_when_asked_again() {
        let grey = Grade::plain().saturation(0.0).warmth(0.5);
        let mut grade = Grade::plain();
        grade.ease_to(grey, seconds(2.0));
        grade.settle(10.0);
        assert!((grade.saturation - 1.0).abs() < 1e-6);
        grade.settle(11.0);
        assert!((grade.saturation - 0.5).abs() < 1e-6 && (grade.warmth - 0.25).abs() < 1e-6);
        // Asked again in every picture, it does not begin again.
        grade.ease_to(grey, seconds(2.0));
        grade.settle(12.0);
        assert_eq!(grade, grey);
        grade.ease_to(Grade::plain(), seconds(0.0));
        assert_eq!(grade, Grade::plain());
    }

    #[test]
    fn half_way_it_can_turn_back() {
        let mut grade = Grade::plain();
        grade.ease_to(Grade::plain().contrast(2.0), seconds(1.0));
        grade.settle(0.0);
        grade.settle(0.5);
        assert!((grade.contrast - 1.5).abs() < 1e-6);
        grade.ease_to(Grade::plain(), seconds(1.0));
        grade.settle(0.5);
        assert!((grade.contrast - 1.5).abs() < 1e-6, "from where it was");
        grade.settle(1.5);
        assert_eq!(grade, Grade::plain());
    }
}
