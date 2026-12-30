//! Display time and the interpolated simulation clock of the picture being shown.
use crate::{Cooldown, Tick, TickNumber, Timer};

/// The screen's elapsed time and the game's time at the sampled picture.
///
/// ```
/// fn animate(frame: thrum::Frame) -> f32 { frame.seconds() }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// Set only for the copy lent to a game's callback. Internal timekeeping
    /// (menu dispatch, shader clocks, and look bookkeeping) is not animation.
    observed: Option<&'a std::sync::atomic::AtomicBool>,
    pub(crate) tick: Tick,
    pub(crate) behind: f32,
    age: f32,
    dt: f32,
}

impl<'a> Frame<'a> {
    pub(super) fn observing(mut self, flag: &'a std::sync::atomic::AtomicBool) -> Self {
        self.observed = Some(flag);
        self
    }

    fn observe_time(self) {
        if let Some(flag) = self.observed {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub(crate) fn sample(tick: Tick, alpha: f32, adjacent: bool, age: f32, dt: f32) -> Self {
        Self {
            observed: None,
            tick,
            behind: if adjacent {
                1.0 - alpha.clamp(0.0, 1.0)
            } else {
                0.0
            },
            age,
            dt,
        }
    }

    /// Seconds since this screen began producing pictures.
    ///
    /// ```
    /// fn age(frame: thrum::Frame) -> f32 { frame.seconds() }
    /// ```
    pub fn seconds(self) -> f32 {
        self.observe_time();
        self.age
    }

    /// Seconds since this screen's previous picture.
    ///
    /// ```
    /// fn step(frame: thrum::Frame) -> f32 { frame.dt() }
    /// ```
    pub fn dt(self) -> f32 {
        self.observe_time();
        self.dt
    }

    /// Sampled seconds from the scene's entry.
    ///
    /// ```
    /// fn age(frame: thrum::Frame) -> f32 { frame.in_scene() }
    /// ```
    pub fn in_scene(self) -> f32 {
        (self.tick.in_scene().num().float() - self.behind * self.tick.dt().float()).max(0.0)
    }

    /// Sampled seconds from the phase's entry.
    ///
    /// ```
    /// fn age(frame: thrum::Frame) -> f32 { frame.in_phase() }
    /// ```
    pub fn in_phase(self) -> f32 {
        (self.tick.in_phase().num().float() - self.behind * self.tick.dt().float()).max(0.0)
    }

    /// Seconds until the supplied game tick.
    ///
    /// ```
    /// fn wait(frame: thrum::Frame, now: thrum::TickNumber) -> f32 { frame.seconds_until(now) }
    /// ```
    #[expect(
        clippy::cast_precision_loss,
        reason = "screen time is a float by design"
    )]
    pub fn seconds_until(self, deadline: TickNumber) -> f32 {
        if deadline < self.tick.number() {
            return 0.0;
        }
        (deadline.0.saturating_sub(self.tick.number.0) as f32 + self.behind)
            * self.tick.dt().float()
    }

    /// Sampled seconds remaining on a timer or cooldown.
    ///
    /// ```
    /// fn wait(frame: thrum::Frame, timer: &thrum::Timer) -> f32 { frame.left(timer) }
    /// ```
    pub fn left(self, time: &impl FrameTime) -> f32 {
        time.bounds()
            .map_or(0.0, |(_, end)| self.seconds_until(end))
    }

    /// Sampled elapsed fraction of a timer or cooldown.
    ///
    /// ```
    /// fn ready(frame: thrum::Frame, gate: &thrum::Cooldown) -> f32 { frame.fraction(gate) }
    /// ```
    #[expect(
        clippy::cast_precision_loss,
        reason = "screen time is a float by design"
    )]
    pub fn fraction(self, time: &impl FrameTime) -> f32 {
        time.bounds().map_or_else(
            || time.idle_fraction(),
            |(start, end)| {
                if self.tick.number > end || start == end {
                    return 1.0;
                }
                let duration = end.0.wrapping_sub(start.0);
                let elapsed = duration.saturating_sub(end.0.saturating_sub(self.tick.number.0));
                ((elapsed as f32 - self.behind) / duration as f32).clamp(0.0, 1.0)
            },
        )
    }
}

/// The tick interval sampled by `Frame`.
///
/// ```
/// fn progress(frame: thrum::Frame) -> f32 { frame.fraction(&thrum::Timer::IDLE) }
/// ```
#[doc(hidden)]
pub trait FrameTime {
    /// The start and deadline, when set.
    ///
    /// ```
    /// use thrum::__derive::FrameTime;
    /// assert_eq!(thrum::Timer::IDLE.bounds(), None);
    /// ```
    fn bounds(&self) -> Option<(TickNumber, TickNumber)>;

    /// The elapsed fraction when no interval is set.
    ///
    /// ```
    /// use thrum::__derive::FrameTime;
    /// assert_eq!(thrum::Cooldown::READY.idle_fraction(), 1.0);
    /// ```
    fn idle_fraction(&self) -> f32;
}

impl FrameTime for Timer {
    fn bounds(&self) -> Option<(TickNumber, TickNumber)> {
        self.bounds()
    }

    fn idle_fraction(&self) -> f32 {
        0.0
    }
}

impl FrameTime for Cooldown {
    fn bounds(&self) -> Option<(TickNumber, TickNumber)> {
        self.bounds()
    }

    fn idle_fraction(&self) -> f32 {
        1.0
    }
}
