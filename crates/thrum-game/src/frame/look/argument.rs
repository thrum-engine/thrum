//! Lend only this viewer's drawing cursor to an authored frame callback.
use super::{Burst, Drawn, Looks, opacity};
use crate::frame::dressing::Playing;
use crate::frame::{EventCursor, FrameArgument, FrameContext};
use crate::{
    ClipAsset, Color, EffectAsset, Entity, Seconds, Sprite, SpriteAsset, Vec2, ids::location::Made,
};
use std::{cell::RefCell, marker::PhantomData};
/// Dress one screen's views of the world's looks.
///
/// ```
/// fn dress(_: thrum::Shown<thrum::Sprite>) {}
/// ```
pub struct Shown<'a, L> {
    pub(in crate::frame) looks: &'a RefCell<Looks>,
    pub(crate) sounds: &'a RefCell<crate::sound::Speaker>,
    pub(in crate::frame) time: f32,
    kind: PhantomData<L>,
}

impl<'a, L> Shown<'a, L> {
    pub(crate) fn new(context: &'a FrameContext<'_>) -> Self {
        Shown {
            looks: context.looks,
            sounds: context.speaker,
            time: context.frame.seconds(),
            kind: PhantomData,
        }
    }
}

impl Shown<'_, Sprite> {
    /// Dress one entity's sprite on this screen.
    ///
    /// ```
    /// fn dress(mut shown: thrum::Shown<thrum::Sprite>, entity: thrum::Entity) {
    ///     shown.of(entity).flip_x(true);
    /// }
    /// ```
    pub fn of(&mut self, entity: Entity) -> ShownSprite<'_> {
        ShownSprite {
            slot: self.looks.borrow_mut().poses.dressing.slot(entity),
            looks: self.looks,
            time: self.time,
        }
    }
}

impl FrameArgument for Shown<'_, Sprite> {
    type Scratch = ();
    type Item<'a> = Shown<'a, Sprite>;

    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<Shown<'static, Sprite>>(
            crate::frame::NeedKind::Flat,
        ));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Shown::new(context))
    }
}

/// A sprite dressed on the current screen.
///
/// ```
/// fn dress(mut shown: thrum::Shown<thrum::Sprite>, entity: thrum::Entity) {
///     let _sprite = shown.of(entity);
/// }
/// ```
pub struct ShownSprite<'a> {
    /// The entity's dressing slot, found once when the sprite is named.
    slot: u32,
    looks: &'a RefCell<Looks>,
    time: f32,
}

impl ShownSprite<'_> {
    /// Play a clip, preserving its age if it is already playing.
    ///
    /// ```
    /// fn run(sprite: &mut thrum::ShownSprite) { sprite.play(thrum::ClipAsset::new("hero/run")); }
    /// ```
    pub fn play(&mut self, clip: ClipAsset) {
        let mut looks = self.looks.borrow_mut();
        let dressing = looks.poses.dressing.at(self.slot);
        if dressing.playing.is_none_or(|playing| playing.clip != clip) {
            dressing.playing = Some(Playing {
                clip,
                since: self.time,
            });
        }
    }

    /// Multiply the colour for this picture.
    ///
    /// ```
    /// fn light(sprite: &mut thrum::ShownSprite) { sprite.tint(thrum::Color::WHITE); }
    /// ```
    pub fn tint(&mut self, tint: Color) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).tint = Some(tint);
    }

    /// Light the sprite white for a duration on the screen's clock.
    ///
    /// ```
    /// fn hit(sprite: &mut thrum::ShownSprite) { sprite.flash(thrum::seconds(0.3)); }
    /// ```
    pub fn flash(&mut self, duration: Seconds) {
        let looks = &mut *self.looks.borrow_mut();
        looks.poses.dressing.at(self.slot).flash = looks.flashes.begin(self.time, duration);
    }

    /// Multiply both axes about the sprite's pivot for this picture.
    ///
    /// ```
    /// fn stretch(sprite: &mut thrum::ShownSprite) { sprite.scale(2.0); }
    /// ```
    pub fn scale(&mut self, multiplier: f32) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).scale = Some([multiplier; 2]);
    }

    /// Displace the sprite's pivot along the world axes for this picture.
    ///
    /// ```
    /// fn lean(sprite: &mut thrum::ShownSprite) { sprite.offset([0.25, 0.0]); }
    /// ```
    pub fn offset(&mut self, displacement: [f32; 2]) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).offset = Some(displacement);
    }

    /// Reflect the sprite on the X axis for this picture.
    ///
    /// ```
    /// fn left(sprite: &mut thrum::ShownSprite) { sprite.flip_x(true); }
    /// ```
    pub fn flip_x(&mut self, flip: bool) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).flip = flip;
    }

    /// Turn (rotate) the sprite counterclockwise by an angle in radians for this picture,
    /// on top of the entity's own turn, about its pivot. The entity's pose still glides
    /// between ticks.
    ///
    /// ```
    /// fn tumble(sprite: &mut thrum::ShownSprite, frame: thrum::Frame) {
    ///     sprite.turn(frame.seconds() * std::f32::consts::TAU);
    /// }
    /// ```
    pub fn turn(&mut self, radians: f32) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).turn = Some(radians);
    }

    /// Scale (squash or stretch) the sprite's width and height separately about its pivot,
    /// in the sprite's own axes, for this picture. `scale(s)` is `scale_xy(s, s)`.
    ///
    /// ```
    /// fn land(sprite: &mut thrum::ShownSprite) { sprite.scale_xy(1.2, 0.8); }
    /// ```
    pub fn scale_xy(&mut self, x: f32, y: f32) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).scale = Some([x, y]);
    }

    /// Mirror the sprite top to bottom about its pivot for this picture.
    ///
    /// ```
    /// fn upside_down(sprite: &mut thrum::ShownSprite) { sprite.flip_y(true); }
    /// ```
    pub fn flip_y(&mut self, flip: bool) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).flip_y = flip;
    }

    /// Multiply the sprite's opacity by `alpha`, from 0 (clear) to 1 (unchanged), for this
    /// picture, whatever its tint. A value outside that range is clamped to it.
    ///
    /// ```
    /// fn fade(sprite: &mut thrum::ShownSprite) { sprite.alpha(0.5); }
    /// ```
    pub fn alpha(&mut self, alpha: f32) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).alpha = Some(opacity(alpha));
    }

    /// Hide the sprite for this picture.
    ///
    /// ```
    /// fn hide(sprite: &mut thrum::ShownSprite) { sprite.hide(); }
    /// ```
    pub fn hide(&mut self) {
        self.looks.borrow_mut().poses.dressing.at(self.slot).hidden = true;
    }
}

/// Draw temporary marks and effects in the 2D world.
///
/// ```
/// fn draw(_: thrum::Draw2d) {}
/// ```
pub struct Draw2d<'a> {
    pub(in crate::frame) looks: &'a RefCell<Looks>,
}

impl Draw2d<'_> {
    /// Draw a frame of the game's catalog that is no entity, with its pivot at a world
    /// place, for this picture. It is drawn in the one sprite draw among the world's
    /// sprites, on [`Sprite`]'s default layer unless [`SpriteDraw::layer`] says otherwise.
    /// To follow an entity, draw it at the entity's [`Pose2d`](crate::Pose2d) in every
    /// picture. A draw past the scene's limit, its entity capacity, is dropped and named in
    /// the screen's diagnostics.
    ///
    /// ```
    /// fn ring(mut draw: thrum::Draw2d) {
    ///     draw.sprite(thrum::SpriteAsset::new("fx/ring"), thrum::vec2(0, 1))
    ///         .layer(-1)
    ///         .alpha(0.5);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn sprite(&mut self, asset: SpriteAsset, at: Vec2) -> SpriteDraw<'_> {
        let mut looks = self.looks.borrow_mut();
        if looks.sprites.len() >= looks.sprite_limit {
            looks.dropped_sprites = looks.dropped_sprites.saturating_add(1);
            return SpriteDraw {
                looks: self.looks,
                index: None,
            };
        }
        let index = looks.sprites.len();
        looks.sprites.push(Drawn {
            asset,
            position: at,
            turn: 0.0,
            scale: [1.0; 2],
            flip: [false; 2],
            tint: Color::WHITE,
            alpha: 1.0,
            layer: 0,
            unlit: false,
            glow: 0.0,
            duration: None,
            visible_since: None,
            made: Made::here(),
        });
        SpriteDraw {
            looks: self.looks,
            index: Some(index),
        }
    }

    /// Begin an effect at the supplied world position.
    ///
    /// ```
    /// fn dust(mut draw: thrum::Draw2d) {
    ///     draw.burst(thrum::EffectAsset::new("dust"), thrum::vec2(0, 1));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn burst(&mut self, effect: EffectAsset, position: Vec2) -> BurstDraw<'_> {
        let mut looks = self.looks.borrow_mut();
        let index = looks.bursts.len();
        looks.bursts.push(Burst {
            effect,
            color: Color::rgb(0.8, 0.85, 1.0),
            color_set: false,
            scale: 1.0,
            direction: None,
            rate: 1.0,
            position,
            duration: 0.25,
            unlit: false,
            visible_since: None,
            made: Made::here(),
        });
        BurstDraw {
            looks: self.looks,
            index,
        }
    }
}

/// Settings for a burst started in the current picture.
///
/// ```
/// fn dust(mut draw: thrum::Draw2d) {
///     draw.burst(thrum::EffectAsset::new("dust"), thrum::Vec2::ZERO).lasting(thrum::seconds(0.4));
/// }
/// ```
pub struct BurstDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

impl BurstDraw<'_> {
    /// Set the color of this burst's 2D mark, or multiply the effect file's colour keys.
    ///
    /// ```
    /// use thrum::{BurstDraw, Color};
    /// fn warm(burst: BurstDraw<'_>) { let _ = burst.color(Color::rgb(1.0, 0.8, 0.4)); }
    /// ```
    #[must_use]
    pub fn color(self, color: Color) -> Self {
        let mut looks = self.looks.borrow_mut();
        let burst = &mut looks.bursts[self.index];
        burst.color = color;
        burst.color_set = true;
        self
    }

    /// Multiply the effect file's size keys for particles born from this burst.
    ///
    /// ```
    /// fn big(burst: thrum::BurstDraw<'_>) { let _ = burst.scale(1.5); }
    /// ```
    #[must_use]
    pub fn scale(self, scale: f32) -> Self {
        self.looks.borrow_mut().bursts[self.index].scale = scale;
        self
    }

    /// Set the base emission direction in radians for particles born from this burst.
    ///
    /// ```
    /// fn aim(burst: thrum::BurstDraw<'_>) { let _ = burst.direction(1.0); }
    /// ```
    #[must_use]
    pub fn direction(self, radians: f32) -> Self {
        self.looks.borrow_mut().bursts[self.index].direction = Some(radians);
        self
    }

    /// Multiply the effect file's burst count.
    ///
    /// ```
    /// fn heavy(burst: thrum::BurstDraw<'_>) { let _ = burst.rate(2.0); }
    /// ```
    #[must_use]
    pub fn rate(self, scale: f32) -> Self {
        self.looks.borrow_mut().bursts[self.index].rate = scale;
        self
    }

    /// Draw the burst's mark at its own colour in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn spark(burst: thrum::BurstDraw<'_>) { let _ = burst.unlit(); }
    /// ```
    #[must_use]
    pub fn unlit(self) -> Self {
        self.looks.borrow_mut().bursts[self.index].unlit = true;
        self
    }

    /// Keep the effect on the screen for this duration.
    ///
    /// ```
    /// fn keep(burst: thrum::BurstDraw) { burst.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        self.looks.borrow_mut().bursts[self.index].duration = duration.num().float();
    }
}

/// Settings for a sprite drawn in the current picture. Each call sets one value of the
/// one drawn sprite, and they chain.
///
/// ```
/// fn mark(mut draw: thrum::Draw2d) {
///     draw.sprite(thrum::SpriteAsset::new("fx/mark"), thrum::Vec2::ZERO)
///         .turn(0.5)
///         .scale_xy(2.0, 0.5)
///         .flip_x(true)
///         .tint(thrum::Color::rgb(1.0, 0.8, 0.4))
///         .layer(2)
///         .lasting(thrum::seconds(0.4));
/// }
/// ```
pub struct SpriteDraw<'a> {
    looks: &'a RefCell<Looks>,
    /// `None` when the draw was past the scene's limit.
    index: Option<usize>,
}

impl SpriteDraw<'_> {
    fn set(self, change: impl FnOnce(&mut Drawn)) -> Self {
        if let Some(index) = self.index {
            change(&mut self.looks.borrow_mut().sprites[index]);
        }
        self
    }

    /// Turn (rotate) the sprite counterclockwise by an angle in radians about its pivot.
    ///
    /// ```
    /// fn spin(draw: thrum::SpriteDraw<'_>) { draw.turn(std::f32::consts::FRAC_PI_2); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn turn(self, radians: f32) -> Self {
        self.set(|sprite| sprite.turn = radians)
    }

    /// Scale both axes about the pivot.
    ///
    /// ```
    /// fn grow(draw: thrum::SpriteDraw<'_>) { let _ = draw.scale(2.0); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn scale(self, multiplier: f32) -> Self {
        self.set(|sprite| sprite.scale = [multiplier; 2])
    }

    /// Scale (squash or stretch) width and height separately about the pivot, in the
    /// sprite's own axes.
    ///
    /// ```
    /// fn squash(draw: thrum::SpriteDraw<'_>) { let _ = draw.scale_xy(1.2, 0.8); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn scale_xy(self, x: f32, y: f32) -> Self {
        self.set(|sprite| sprite.scale = [x, y])
    }

    /// Mirror the art left to right about the pivot.
    ///
    /// ```
    /// fn left(draw: thrum::SpriteDraw<'_>) { let _ = draw.flip_x(true); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn flip_x(self, flip: bool) -> Self {
        self.set(|sprite| sprite.flip[0] = flip)
    }

    /// Mirror the art top to bottom about the pivot.
    ///
    /// ```
    /// fn under(draw: thrum::SpriteDraw<'_>) { let _ = draw.flip_y(true); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn flip_y(self, flip: bool) -> Self {
        self.set(|sprite| sprite.flip[1] = flip)
    }

    /// Multiply the frame's colour, with the colour's opacity.
    ///
    /// ```
    /// fn warm(draw: thrum::SpriteDraw<'_>) { let _ = draw.tint(thrum::Color::rgb(1.0, 0.8, 0.4)); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn tint(self, tint: Color) -> Self {
        self.set(|sprite| sprite.tint = tint)
    }

    /// Multiply the opacity by `alpha`, from 0 (clear) to 1 (unchanged), whatever the tint.
    /// A value outside that range is clamped to it.
    ///
    /// ```
    /// fn faint(draw: thrum::SpriteDraw<'_>) { let _ = draw.alpha(0.25); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn alpha(self, alpha: f32) -> Self {
        self.set(|sprite| sprite.alpha = opacity(alpha))
    }

    /// Sort the sprite on a layer, as [`Sprite::layer`] does. Within a layer it sorts by its
    /// place among the world's sprites, and sprites drawn at one place keep their order.
    ///
    /// ```
    /// fn over(draw: thrum::SpriteDraw<'_>) { let _ = draw.layer(1); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn layer(self, layer: i32) -> Self {
        self.set(|sprite| sprite.layer = layer)
    }

    /// Draw the sprite at its own colours in a lit scene, whatever light falls on it, as
    /// [`Sprite::unlit`] does.
    ///
    /// ```
    /// fn mark(draw: thrum::SpriteDraw<'_>) { let _ = draw.unlit(); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn unlit(self) -> Self {
        self.set(|sprite| sprite.unlit = true)
    }

    /// Add the sprite's colour to what is under it by an amount from 0 to 1, as
    /// [`Sprite::glow`] does, for a halo or a flash. An amount outside that range is clamped.
    ///
    /// ```
    /// fn halo(draw: thrum::SpriteDraw<'_>) { let _ = draw.glow(1.0); }
    /// ```
    #[must_use = "the sprite is drawn either way; chain the next setting or end the statement"]
    pub fn glow(self, amount: f32) -> Self {
        self.set(|sprite| sprite.glow = opacity(amount))
    }

    /// Keep the sprite on the screen, as drawn, for a duration on the screen's clock, from
    /// the first picture that shows it. It runs through a pause.
    ///
    /// ```
    /// fn linger(draw: thrum::SpriteDraw<'_>) { draw.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        let duration = duration.num().float().max(0.0);
        let _ = self.set(|sprite| sprite.duration = Some(duration));
    }
}

impl FrameArgument for Draw2d<'_> {
    type Scratch = ();
    type Item<'a> = Draw2d<'a>;

    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<Draw2d<'static>>(
            crate::frame::NeedKind::Flat,
        ));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Draw2d {
            looks: context.looks,
        })
    }
}
