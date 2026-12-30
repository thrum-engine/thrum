pub(crate) use crate::ids::hash::IdentityHasher;

use super::dressing::Flashes;

use crate::{Entity, Vec2, ids::location::Made};

pub(crate) use crate::definition::picture::opacity;
use crate::{Color, EffectAsset, Sprite, SpriteAsset};

/// A sprite a frame function drew that is no entity.
#[derive(Clone, Copy)]
pub(crate) struct Drawn {
    pub(crate) asset: SpriteAsset,
    pub(crate) position: Vec2,
    pub(crate) turn: f32,
    pub(crate) scale: [f32; 2],
    pub(crate) flip: [bool; 2],
    pub(crate) tint: Color,
    pub(crate) alpha: f32,
    pub(crate) layer: i32,
    pub(crate) unlit: bool,
    pub(crate) glow: f32,
    /// `None` lasts the picture it was drawn for.
    duration: Option<f32>,
    visible_since: Option<f32>,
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

impl Drawn {
    /// The tint with the drawn alpha folded into its opacity.
    #[cfg_attr(
        not(thrum_play),
        expect(dead_code, reason = "the play host draws the shown tint")
    )]
    pub(crate) fn shown_tint(&self) -> Color {
        let mut tint = self.tint;
        tint.0[3] = crate::num(tint.alpha() * self.alpha);
        tint
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Burst {
    pub(crate) effect: EffectAsset,
    pub(crate) color: Color,
    pub(crate) color_set: bool,
    pub(crate) scale: f32,
    pub(crate) direction: Option<f32>,
    pub(crate) rate: f32,
    pub(crate) position: Vec2,
    pub(crate) duration: f32,
    pub(crate) unlit: bool,
    visible_since: Option<f32>,
    pub(crate) made: Made,
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl Burst {
    pub(crate) fn quad(self) -> ([f32; 2], [f32; 2]) {
        (
            [self.position.x.float(), self.position.y.float()],
            [0.28, 0.14],
        )
    }
}

#[derive(Default)]
pub(crate) struct Looks {
    pub(crate) poses: super::standing::Poses,
    pub(crate) flashes: Flashes,
    /// The outlines and the numbers of 3D models in the current picture.
    pub(crate) marked: super::outline::MarkedModels,
    /// The feet of figures that came down since the picture before.
    pub(crate) steps: std::sync::Arc<[super::figure::Footstep]>,
    pub(crate) bursts: Vec<Burst>,
    /// Sprites drawn with no entity, in the order they were drawn.
    pub(crate) sprites: Vec<Drawn>,
    /// The most sprites a picture may draw: the scene's entity capacity.
    pub(crate) sprite_limit: usize,
    /// Draws refused by the limit in the current picture.
    pub(crate) dropped_sprites: u32,
    /// The limit is already named in the diagnostics for this run of refusals.
    pub(crate) limit_reported: bool,
    /// The lights frame functions dressed and drew, and the picture's lights.
    pub(crate) lights: super::light::ScreenLights,
    /// The 3D lamps frame functions dressed, and the picture's.
    pub(crate) lamps: super::light3d::ScreenLights3d,
    /// The world pose each visible entity sprite or shape was drawn at in the last test
    /// picture (position, turn and scale, after prediction and frame dressing).
    pub(crate) entity_poses: std::collections::BTreeMap<Entity, crate::Pose2d>,
    /// Shapes frame functions drew for this picture or a lasting time.
    pub(crate) shapes: super::shape::ScreenShapes,
    /// Particle effects storage, allocated lazily on first use.
    pub(crate) particles: Option<Box<super::particle::ScreenParticles>>,
    /// What `Draw3d` drew, allocated on first use.
    pub(crate) drawn3d: Option<Box<super::draw3d::Drawings>>,
}

impl Looks {
    pub(crate) fn submitted(&mut self, now: f32) {
        for burst in &mut self.bursts {
            burst.visible_since.get_or_insert(now);
        }
        for sprite in &mut self.sprites {
            sprite.visible_since.get_or_insert(now);
        }
        self.lights.submitted(now);
        self.shapes.submitted(now);
    }

    pub(crate) fn begin(&mut self, time: f32) {
        self.bursts.retain(|burst| {
            burst
                .visible_since
                .is_none_or(|since| since + burst.duration > time)
        });
        if let Some(particles) = self.particles.as_mut() {
            particles.begin_picture();
        }
        if let Some(drawn) = self.drawn3d.as_mut() {
            drawn.begin();
        }
        self.sprites.retain(|sprite| {
            sprite.duration.is_some_and(|duration| {
                sprite
                    .visible_since
                    .is_none_or(|since| since + duration > time)
            })
        });
        self.dropped_sprites = 0;
        self.lights.begin(time);
        self.lamps.begin();
        self.poses.models.begin(time);
        self.marked.clear();
        self.shapes.begin(time);
        self.poses.dressing.retain(|_, dressing| {
            // A slot no frame function dressed in the last picture is freed.
            let kept = !dressing.is_plain();
            dressing.clear_picture(time);
            kept
        });
    }

    pub(crate) fn settle_particles(
        &mut self,
        now: f64,
        max_particles: usize,
        amount: f32,
        effects: &std::collections::BTreeMap<u128, super::particle::EffectSpec>,
    ) {
        let has_authored_burst = self
            .bursts
            .iter()
            .any(|b| b.visible_since.is_none() && effects.contains_key(&b.effect.id));
        if self.particles.is_none() && !has_authored_burst {
            return;
        }
        let particles = self
            .particles
            .get_or_insert_with(|| Box::new(super::particle::ScreenParticles::default()));
        if has_authored_burst {
            let mut kept = Vec::with_capacity(self.bursts.len());
            for burst in self.bursts.drain(..) {
                if burst.visible_since.is_none()
                    && let Some(spec) = effects.get(&burst.effect.id)
                {
                    if !particles.fits(burst.effect, spec, false) {
                        continue;
                    }
                    let color = if burst.color_set {
                        burst.color
                    } else {
                        Color::WHITE
                    };
                    particles.spawn_burst(
                        burst.effect,
                        spec,
                        now,
                        [burst.position.x.float(), burst.position.y.float()],
                        color,
                        burst.scale,
                        burst.direction,
                        burst.rate,
                        burst.unlit,
                        amount,
                        max_particles,
                        burst.made,
                    );
                } else {
                    kept.push(burst);
                }
            }
            self.bursts = kept;
        }
        particles.settle(now, max_particles, amount, effects);
    }

    /// Make room for the next picture of a world.
    pub(crate) fn fit(&mut self, world: &thrum_core::sim::PublicationIndex) {
        // A clip or a flash outlasts its picture, so its slot is freed with its entity;
        // a slot only this picture dressed is freed at the next picture's start.
        self.poses.dressing.retain(|entity, dressing| {
            dressing.playing.is_none() && dressing.flash.is_none()
                || world.handle(entity.stable()).is_some()
        });
        // A scene can draw as many sprites in a picture as it can hold entities.
        self.sprite_limit = world.page().slot_capacity();
    }

    /// The diagnostic to publish when this picture refused draws for the first
    /// time since a picture that refused none.
    pub(crate) fn limit_diagnostic(&mut self) -> Option<String> {
        if self.dropped_sprites == 0 {
            self.limit_reported = false;
            return None;
        }
        if std::mem::replace(&mut self.limit_reported, true) {
            return None;
        }
        Some(format!(
            "Draw2d::sprite: {} sprites past the scene's limit of {} were not drawn in this picture. Draw fewer sprites, give them shorter lasting times, or increase Game::max_entities(..).",
            self.dropped_sprites, self.sprite_limit
        ))
    }
}

/// How a sprite looks in a picture, as the test screen reports it.
///
/// ```
/// fn faded(look: &thrum::SpriteLook) -> bool { look.alpha < 1.0 }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteLook {
    /// The frame it shows when no clip plays.
    ///
    /// ```
    /// fn frame(look: &thrum::SpriteLook) -> thrum::SpriteAsset { look.asset }
    /// ```
    pub asset: SpriteAsset,
    /// Counterclockwise turn in radians added by the picture, or a drawn sprite's own turn.
    ///
    /// ```
    /// fn turned(look: &thrum::SpriteLook) -> bool { look.turn != 0.0 }
    /// ```
    pub turn: f32,
    /// Width and height multipliers about the pivot.
    ///
    /// ```
    /// fn squashed(look: &thrum::SpriteLook) -> bool { look.scale[0] != look.scale[1] }
    /// ```
    pub scale: [f32; 2],
    /// Mirrored left to right.
    ///
    /// ```
    /// fn left(look: &thrum::SpriteLook) -> bool { look.flip_x }
    /// ```
    pub flip_x: bool,
    /// Mirrored top to bottom.
    ///
    /// ```
    /// fn under(look: &thrum::SpriteLook) -> bool { look.flip_y }
    /// ```
    pub flip_y: bool,
    /// The colour multiplier: the picture's tint, or else the sprite's own, as given.
    ///
    /// ```
    /// fn plain(look: &thrum::SpriteLook) -> bool { look.tint == thrum::Color::WHITE }
    /// ```
    pub tint: Color,
    /// The opacity drawn: the tint's opacity times the alpha the picture set.
    ///
    /// ```
    /// fn hidden(look: &thrum::SpriteLook) -> bool { look.alpha == 0.0 }
    /// ```
    pub alpha: f32,
    /// The sprite layer.
    ///
    /// ```
    /// fn above(look: &thrum::SpriteLook) -> bool { look.layer > 0 }
    /// ```
    pub layer: i32,
    /// Drawn at its own colours in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn bright(look: &thrum::SpriteLook) -> bool { look.unlit }
    /// ```
    pub unlit: bool,
    /// How much of its colour it adds to what is under it, from 0 to 1.
    ///
    /// ```
    /// fn halo(look: &thrum::SpriteLook) -> bool { look.glow > 0.0 }
    /// ```
    pub glow: f32,
}

/// A sprite drawn with no entity in a picture, as the test screen reports it.
///
/// ```
/// fn place(sprite: &thrum::DrawnSprite) -> thrum::Vec2 { sprite.at }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnSprite {
    /// The world place of its pivot.
    ///
    /// ```
    /// fn place(sprite: &thrum::DrawnSprite) -> thrum::Vec2 { sprite.at }
    /// ```
    pub at: Vec2,
    /// How it looks.
    ///
    /// ```
    /// fn layer(sprite: &thrum::DrawnSprite) -> i32 { sprite.look.layer }
    /// ```
    pub look: SpriteLook,
}

impl Drawn {
    pub(crate) fn reading(&self) -> DrawnSprite {
        DrawnSprite {
            at: self.position,
            look: SpriteLook {
                asset: self.asset,
                turn: self.turn,
                scale: self.scale,
                flip_x: self.flip[0],
                flip_y: self.flip[1],
                tint: self.tint,
                alpha: self.tint.alpha() * self.alpha,
                layer: self.layer,
                unlit: self.unlit,
                glow: self.glow,
            },
        }
    }
}

impl Looks {
    /// The look of an entity's world sprite in the last picture.
    pub(crate) fn sprite_look(&self, entity: Entity, sprite: &Sprite) -> SpriteLook {
        let dressing = self.poses.dressing.get(&entity);
        let tint = dressing.and_then(|value| value.tint).unwrap_or(sprite.tint);
        SpriteLook {
            asset: sprite.asset,
            turn: dressing.and_then(|value| value.turn).unwrap_or(0.0),
            scale: dressing.and_then(|value| value.scale).unwrap_or([1.0; 2]),
            flip_x: dressing.is_some_and(|value| value.flip),
            flip_y: dressing.is_some_and(|value| value.flip_y),
            tint,
            alpha: tint.alpha() * dressing.and_then(|value| value.alpha).unwrap_or(1.0),
            layer: sprite.layer,
            unlit: sprite.unlit,
            glow: sprite.glow.float(),
        }
    }
}

pub(crate) mod argument;
