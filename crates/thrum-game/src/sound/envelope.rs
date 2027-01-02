//! An envelope for a control signal on the screen's clock.
use crate::{Frame, Seconds};

/// Smooth a level from zero to one with separate attack and release. Starts silent.
/// Keep one per independent signal in screen state.
///
/// ```
/// use thrum::prelude::*;
/// fn duck(mut amount: Screen<SoundEnvelope>, frame: Frame, mut audio: Audio) {
///     let talking = frame.in_scene() < 2.0;
///     let speech = amount.follow(if talking { 1.0 } else { 0.0 }, seconds(0.03), seconds(0.4), frame);
///     let room = SoundLayer::new("room").volume(1.0 - 0.6 * speech);
///     audio.layer(room, SoundAsset::new("sounds/room"));
/// }
/// ```
#[derive(Default, Debug, Clone, Copy)]
pub struct SoundEnvelope(f32);

impl SoundEnvelope {
    /// Move toward the level once per picture. Attack is the time to cover 90% of a rise,
    /// release the same for a fall. Zero is immediate. Uses screen time, even during pause.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn skid(level: &mut SoundEnvelope, slip: f32, frame: Frame) -> f32 {
    ///     level.follow(slip, seconds(0.02), seconds(0.16), frame)
    /// }
    /// ```
    pub fn follow(
        &mut self,
        target: f32,
        attack: Seconds,
        release: Seconds,
        frame: Frame<'_>,
    ) -> f32 {
        let target = super::layer::share(target);
        let time = if target > self.0 { attack } else { release };
        let duration = time.num().float();
        if duration <= 0.0 {
            self.0 = target;
        } else {
            let portion = -(-std::f32::consts::LN_10 * frame.dt() / duration).exp_m1();
            self.0 += (target - self.0) * portion;
        }
        self.0
    }
}
