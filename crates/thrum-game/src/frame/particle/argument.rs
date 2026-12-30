//! A stream request goes into the current viewer's pending list.
use super::{PendingEmit, ScreenParticles};
use crate::{Color, EffectAsset, Vec2, frame::look::Looks};
use std::{cell::RefCell, panic::Location};
/// Settings for a particle stream asked in the current picture, returned by [`crate::Draw2d::emit`].
///
/// ```
/// fn rain(mut draw: thrum::Draw2d) {
///     draw.emit(thrum::EffectAsset::new("effects/rain"), thrum::Vec2::ZERO)
///         .direction(-1.4)
///         .rate(1.0);
/// }
/// ```
pub struct EmitDraw<'a> {
    pub(crate) looks: &'a RefCell<Looks>,
    pub(crate) index: usize,
}

impl EmitDraw<'_> {
    fn edit(self, change: impl FnOnce(&mut PendingEmit)) -> Self {
        let mut looks = self.looks.borrow_mut();
        if let Some(particles) = looks.particles.as_mut()
            && let Some(emit) = particles.pending_emits.get_mut(self.index)
        {
            change(emit);
        }
        self
    }

    /// Multiply the effect's colour keys for particles born from this stream.
    ///
    /// ```
    /// fn tint(draw: thrum::EmitDraw<'_>) { let _ = draw.color(thrum::Color::rgb(0.6, 0.8, 1.0)); }
    /// ```
    #[must_use = "the stream emits either way; chain the next setting or end the statement"]
    pub fn color(self, color: Color) -> Self {
        self.edit(|emit| emit.color = color)
    }

    /// Multiply the effect's size keys for particles born from this stream.
    ///
    /// ```
    /// fn big(draw: thrum::EmitDraw<'_>) { let _ = draw.scale(1.5); }
    /// ```
    #[must_use = "the stream emits either way; chain the next setting or end the statement"]
    pub fn scale(self, scale: f32) -> Self {
        self.edit(|emit| emit.scale = scale)
    }

    /// Set the base emission direction in radians for particles born from this stream.
    ///
    /// ```
    /// fn gust(draw: thrum::EmitDraw<'_>) { let _ = draw.direction(-1.3); }
    /// ```
    #[must_use = "the stream emits either way; chain the next setting or end the statement"]
    pub fn direction(self, radians: f32) -> Self {
        self.edit(|emit| emit.direction = Some(radians))
    }

    /// Multiply the effect's emission rate for this picture.
    ///
    /// ```
    /// fn heavy(draw: thrum::EmitDraw<'_>) { let _ = draw.rate(2.0); }
    /// ```
    #[must_use = "the stream emits either way; chain the next setting or end the statement"]
    pub fn rate(self, scale: f32) -> Self {
        self.edit(|emit| emit.rate = scale)
    }

    /// Distinguish streams played from the same call site (for example inside a loop over entities).
    ///
    /// ```
    /// fn trail(draw: thrum::EmitDraw<'_>, id: u64) { let _ = draw.key(id); }
    /// ```
    #[must_use = "the stream emits either way; chain the next setting or end the statement"]
    pub fn key(self, key: u64) -> Self {
        self.edit(|emit| emit.key = key)
    }
}

impl crate::Draw2d<'_> {
    /// Play a continuous particle stream at the supplied world position for as long as this
    /// frame function asks for it each picture. When it is no longer asked, no more particles
    /// are born and those alive live out their lives. The first particle is born one interval of
    /// the effect's `rate` after the first ask, at any picture rate.
    ///
    /// ```
    /// fn rain(mut draw: thrum::Draw2d) {
    ///     draw.emit(thrum::EffectAsset::new("effects/rain"), thrum::Vec2::ZERO);
    /// }
    /// ```
    #[track_caller]
    pub fn emit(&mut self, effect: EffectAsset, at: Vec2) -> EmitDraw<'_> {
        let caller = Location::caller();
        let mut looks = self.looks.borrow_mut();
        let particles = looks
            .particles
            .get_or_insert_with(|| Box::new(ScreenParticles::default()));
        let index = particles.pending_emits.len();
        particles.pending_emits.push(PendingEmit {
            effect,
            at: [at.x.float(), at.y.float(), 0.0],
            caller,
            key: 0,
            color: Color::WHITE,
            scale: 1.0,
            direction: None,
            rate: 1.0,
            deep: None,
        });
        EmitDraw {
            looks: self.looks,
            index,
        }
    }
}
