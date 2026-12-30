pub(crate) use crate::ids::hash::IdentityHasher;

use std::{cell::RefCell, collections::HashMap, hash::BuildHasherDefault, marker::PhantomData};

use crate::{Entity, Seconds, Vec2, ids::location::Made};

use super::{EventCursor, FrameArgument, FrameContext};

pub(crate) use crate::definition::picture::opacity;
pub use crate::definition::picture::{
    ClipAsset, Color, EffectAsset, Shape2d, SoundAsset, Sprite, SpriteAsset, TileAsset, TilesAsset,
};

#[derive(Clone, Copy)]
pub(crate) struct Playing {
    pub(crate) clip: ClipAsset,
    pub(crate) since: f32,
}

/// White laid over a sprite or a model until a time on the screen's clock.
#[derive(Clone, Copy)]
pub(crate) struct Flash {
    until: f32,
    /// How much of it covers what is below: all of it, unless the player wants less.
    pub(crate) strength: f32,
}

impl Flash {
    pub(crate) fn plays(self, time: f32) -> bool {
        self.until > time
    }
}

/// How bright this player wants a flash to be, from none to all of it.
#[derive(Clone, Copy)]
pub(crate) struct Flashes(pub(crate) f32);

impl Default for Flashes {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Flashes {
    pub(super) fn begin(self, time: f32, duration: Seconds) -> Option<Flash> {
        (self.0 > 0.0).then_some(Flash {
            until: time + duration.num().float().max(0.0),
            strength: self.0.min(1.0),
        })
    }
}

#[derive(Default)]
pub(crate) struct Dressing {
    pub(crate) playing: Option<Playing>,
    pub(crate) flash: Option<Flash>,
    pub(crate) scale: Option<[f32; 2]>,
    pub(crate) offset: Option<[f32; 2]>,
    pub(crate) tint: Option<Color>,
    pub(crate) turn: Option<f32>,
    pub(crate) alpha: Option<f32>,
    pub(crate) flip: bool,
    pub(crate) flip_y: bool,
    pub(crate) hidden: bool,
}

impl Dressing {
    /// Nothing dresses the sprite: it shows as the world gives it.
    fn is_plain(&self) -> bool {
        self.playing.is_none()
            && self.flash.is_none()
            && self.scale.is_none()
            && self.offset.is_none()
            && self.tint.is_none()
            && self.turn.is_none()
            && self.alpha.is_none()
            && !self.flip
            && !self.flip_y
            && !self.hidden
    }

    /// Whether what is attached to the entity is shown elsewhere, or not at all, because of it.
    pub(crate) fn carries(&self) -> bool {
        self.offset.is_some() || self.turn.is_some() || self.scale.is_some() || self.hidden
    }

    /// Clear what lasts one picture; a clip and a flash outlast it.
    fn clear_picture(&mut self, time: f32) {
        self.flash = self.flash.filter(|flash| flash.plays(time));
        self.scale = None;
        self.offset = None;
        self.tint = None;
        self.turn = None;
        self.alpha = None;
        self.flip = false;
        self.flip_y = false;
        self.hidden = false;
    }

    /// The picture's colour for a sprite whose world colour is `own`: the picture's
    /// tint where it set one, its opacity multiplied by the picture's alpha.
    #[cfg_attr(
        not(thrum_play),
        expect(dead_code, reason = "the play host draws the shown tint")
    )]
    pub(crate) fn shown_tint(&self, own: Color) -> Option<Color> {
        if self.tint.is_none() && self.alpha.is_none() {
            return None;
        }
        let mut tint = self.tint.unwrap_or(own);
        if let Some(alpha) = self.alpha {
            tint.0[3] = crate::num(tint.alpha() * alpha);
        }
        Some(tint)
    }
}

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

/// The dressings of one screen, one slot per dressed entity.
///
/// A frame function dressing thousands of sprites each picture finds each entity's
/// slot once per `Shown::of` and writes its fields straight into it. Slots outlive
/// the picture that cleared them, so an entity dressed every picture keeps its slot;
/// a slot left plain for a whole picture is freed at the next picture's start.
#[derive(Default)]
pub(crate) struct Dressings {
    index: HashMap<Entity, u32, BuildHasherDefault<IdentityHasher>>,
    slots: Vec<(Entity, Dressing)>,
}

impl Dressings {
    /// The entity's dressing in the current picture, if anything dresses it.
    pub(crate) fn get(&self, entity: &Entity) -> Option<&Dressing> {
        let slot = *self.index.get(entity)?;
        let (_, dressing) = &self.slots[slot as usize];
        (!dressing.is_plain()).then_some(dressing)
    }

    /// The dressed entities, in the order they were first dressed.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &Entity> + '_ {
        self.slots
            .iter()
            .filter(|(_, dressing)| !dressing.is_plain())
            .map(|(entity, _)| entity)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (Entity, &Dressing)> + '_ {
        let dressed = self
            .slots
            .iter()
            .filter(|(_, dressing)| !dressing.is_plain());
        dressed.map(|(entity, dressing)| (*entity, dressing))
    }

    /// The entity's slot, made when it has none.
    fn slot(&mut self, entity: Entity) -> u32 {
        let slots = &mut self.slots;
        *self.index.entry(entity).or_insert_with(|| {
            slots.push((entity, Dressing::default()));
            u32::try_from(slots.len() - 1).expect("a screen dresses fewer than 2^32 sprites")
        })
    }

    fn at(&mut self, slot: u32) -> &mut Dressing {
        &mut self.slots[slot as usize].1
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        renumbered.keys(&mut self.slots);
        self.index.clear();
        for (slot, (entity, _)) in (0..).zip(&self.slots) {
            self.index.insert(*entity, slot);
        }
    }

    /// Keep the slots `keep` accepts.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Entity, &mut Dressing) -> bool) {
        let mut slot = 0;
        while slot < self.slots.len() {
            let (entity, dressing) = &mut self.slots[slot];
            if keep(entity, dressing) {
                slot += 1;
                continue;
            }
            let gone = *entity;
            self.index.remove(&gone);
            self.slots.swap_remove(slot);
            if let Some((moved, _)) = self.slots.get(slot) {
                self.index.insert(
                    *moved,
                    u32::try_from(slot).expect("a screen dresses fewer than 2^32 sprites"),
                );
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Looks {
    pub(crate) dressing: Dressings,
    pub(crate) flashes: Flashes,
    /// What frame functions change about 3D models in the current picture.
    pub(crate) models: super::model::ModelDressings,
    /// The outlines and the numbers of 3D models in the current picture.
    pub(crate) marked: super::outline::MarkedModels,
    /// How much further round its own up axis this screen shows each figure than the rules have
    /// it, in radians, while its body follows a sharp turn.
    pub(crate) turning: HashMap<Entity, f32>,
    /// Where the figures of the last picture had their hands and heads, in the space of the entity
    /// whose body it is, by the entity that has the [`Socket`](crate::Socket).
    pub(crate) sockets: HashMap<Entity, super::standing::Carried>,
    /// How far from where the world has it a thing is drawn that a hand has just taken or let go
    /// of, along the world's axes.
    pub(crate) eased: HashMap<Entity, super::standing::Carried>,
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
        self.models.begin(time);
        self.marked.clear();
        self.shapes.begin(time);
        self.dressing.retain(|_, dressing| {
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
        self.dressing.retain(|entity, dressing| {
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
        let dressing = self.dressing.get(&entity);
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

/// Dress one screen's views of the world's looks.
///
/// ```
/// fn dress(_: thrum::Shown<thrum::Sprite>) {}
/// ```
pub struct Shown<'a, L> {
    pub(super) looks: &'a RefCell<Looks>,
    pub(crate) sounds: &'a RefCell<crate::sound::Speaker>,
    pub(super) time: f32,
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
            slot: self.looks.borrow_mut().dressing.slot(entity),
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
        let dressing = looks.dressing.at(self.slot);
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
        self.looks.borrow_mut().dressing.at(self.slot).tint = Some(tint);
    }

    /// Light the sprite white for a duration on the screen's clock.
    ///
    /// ```
    /// fn hit(sprite: &mut thrum::ShownSprite) { sprite.flash(thrum::seconds(0.3)); }
    /// ```
    pub fn flash(&mut self, duration: Seconds) {
        let looks = &mut *self.looks.borrow_mut();
        looks.dressing.at(self.slot).flash = looks.flashes.begin(self.time, duration);
    }

    /// Multiply both axes about the sprite's pivot for this picture.
    ///
    /// ```
    /// fn stretch(sprite: &mut thrum::ShownSprite) { sprite.scale(2.0); }
    /// ```
    pub fn scale(&mut self, multiplier: f32) {
        self.looks.borrow_mut().dressing.at(self.slot).scale = Some([multiplier; 2]);
    }

    /// Displace the sprite's pivot along the world axes for this picture.
    ///
    /// ```
    /// fn lean(sprite: &mut thrum::ShownSprite) { sprite.offset([0.25, 0.0]); }
    /// ```
    pub fn offset(&mut self, displacement: [f32; 2]) {
        self.looks.borrow_mut().dressing.at(self.slot).offset = Some(displacement);
    }

    /// Reflect the sprite on the X axis for this picture.
    ///
    /// ```
    /// fn left(sprite: &mut thrum::ShownSprite) { sprite.flip_x(true); }
    /// ```
    pub fn flip_x(&mut self, flip: bool) {
        self.looks.borrow_mut().dressing.at(self.slot).flip = flip;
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
        self.looks.borrow_mut().dressing.at(self.slot).turn = Some(radians);
    }

    /// Scale (squash or stretch) the sprite's width and height separately about its pivot,
    /// in the sprite's own axes, for this picture. `scale(s)` is `scale_xy(s, s)`.
    ///
    /// ```
    /// fn land(sprite: &mut thrum::ShownSprite) { sprite.scale_xy(1.2, 0.8); }
    /// ```
    pub fn scale_xy(&mut self, x: f32, y: f32) {
        self.looks.borrow_mut().dressing.at(self.slot).scale = Some([x, y]);
    }

    /// Mirror the sprite top to bottom about its pivot for this picture.
    ///
    /// ```
    /// fn upside_down(sprite: &mut thrum::ShownSprite) { sprite.flip_y(true); }
    /// ```
    pub fn flip_y(&mut self, flip: bool) {
        self.looks.borrow_mut().dressing.at(self.slot).flip_y = flip;
    }

    /// Multiply the sprite's opacity by `alpha`, from 0 (clear) to 1 (unchanged), for this
    /// picture, whatever its tint. A value outside that range is clamped to it.
    ///
    /// ```
    /// fn fade(sprite: &mut thrum::ShownSprite) { sprite.alpha(0.5); }
    /// ```
    pub fn alpha(&mut self, alpha: f32) {
        self.looks.borrow_mut().dressing.at(self.slot).alpha = Some(opacity(alpha));
    }

    /// Hide the sprite for this picture.
    ///
    /// ```
    /// fn hide(sprite: &mut thrum::ShownSprite) { sprite.hide(); }
    /// ```
    pub fn hide(&mut self) {
        self.looks.borrow_mut().dressing.at(self.slot).hidden = true;
    }
}

/// Draw temporary marks and effects in the 2D world.
///
/// ```
/// fn draw(_: thrum::Draw2d) {}
/// ```
pub struct Draw2d<'a> {
    pub(super) looks: &'a RefCell<Looks>,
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
