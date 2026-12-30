//! One screen's changes to the models it shows.
use std::{collections::HashMap, hash::BuildHasherDefault};

use crate::{Color, Entity, Num, Rot3, Transform3d, vec3};

use super::{
    dressing::Flash,
    held::{Hand, Hold, Shrink},
    kick::{Kicks, Moved},
};

use crate::{
    Material, ModelClip,
    definition::{
        clip::{PlayedPose, Playing},
        material::Shade,
    },
    ids::hash::IdentityHasher,
};
/// What one screen changes about one entity's model.
#[derive(Clone, Copy)]
pub(crate) struct ModelDressing {
    turn: [f32; 3],
    offset: [f32; 3],
    scale: [f32; 3],
    tint: Option<Color>,
    material: Option<Material>,
    /// The values that its surface shader has in this picture.
    shade: Option<Shade>,
    flash: Option<Flash>,
    hidden: bool,
    own_eyes: bool,
    playing: Option<Screened>,
    /// Where the player holds it in this picture.
    pub(super) hold: Option<Hold>,
    /// How far its kicks have it in this picture, once they are settled.
    kicked: Option<Moved>,
}

/// A clip a frame function plays, on the screen's clock.
#[derive(Clone, Copy)]
struct Screened {
    playing: Playing,
    since: f32,
    /// Whether this picture's frame functions asked for it.
    asked: bool,
}

impl Default for ModelDressing {
    fn default() -> Self {
        Self {
            turn: [0.0; 3],
            offset: [0.0; 3],
            scale: [1.0; 3],
            tint: None,
            material: None,
            shade: None,
            flash: None,
            hidden: false,
            own_eyes: true,
            playing: None,
            hold: None,
            kicked: None,
        }
    }
}

impl ModelDressing {
    /// Whether the picture shows the model somewhere other than where the world puts it.
    pub(crate) fn moves(&self) -> bool {
        self.turned()
            || self.hold.is_some()
            || self.kicked.is_some()
            || self.offset.iter().any(|axis| *axis != 0.0)
            || self.scale.iter().any(|axis| (axis - 1.0).abs() > 0.0)
    }

    fn turned(&self) -> bool {
        self.turn.iter().any(|angle| *angle != 0.0)
    }

    /// Where the picture has a model on what it is attached to: turned, and kicked about its own
    /// origin.
    pub(crate) fn posed(&self, own: crate::Pose3d) -> crate::Pose3d {
        let mut posed = own;
        if self.turned() {
            posed.rotation = own.rotation * Rot3::turned(self.turn);
        }
        if let Some(kicked) = self.kicked {
            let [x, y, z] = kicked.shift().to_array();
            let away = posed.rotation.rotate(vec3(x, y, z)).f32();
            posed.position = std::array::from_fn(|axis| own.position[axis] + away[axis]);
            let [x, y, z, w] = kicked.turn().to_array();
            let turn = Rot3::from_quaternion(vec3(x, y, z), crate::num(w));
            posed.rotation = posed.rotation * turn;
        }
        posed
    }

    /// Where the hand has the model, at its entity's scale, and the field of view it shows through.
    pub(crate) fn held(&self, hand: &Hand, scale: f32) -> Option<(crate::Pose3d, f32)> {
        let hold = self.hold?;
        let mut pose = hand.pose(&hold, self.kicked.unwrap_or_default(), scale);
        if self.turned() {
            pose.rotation = pose.rotation * Rot3::turned(self.turn);
        }
        Some((pose, hold.fov))
    }

    pub(crate) const fn hides(&self) -> bool {
        self.hidden
    }

    pub(crate) const fn own_eyes(&self) -> bool {
        self.own_eyes
    }

    /// Whether a frame function plays a clip on it in this picture.
    pub(crate) fn plays(&self) -> bool {
        self.playing.is_some_and(|screened| screened.asked)
    }

    /// The pose of the clip this screen plays at `time` on its clock.
    pub(crate) fn pose(&self, time: f32) -> Option<PlayedPose> {
        self.playing
            .filter(|screened| screened.asked)
            .map(|screened| screened.playing.pose(f64::from(time - screened.since)))
    }

    /// The material this picture shows for a model made of `own`.
    pub(crate) fn material(&self, own: Material) -> Material {
        let shown = self.material.unwrap_or(own);
        let mut shown = self.tint.map_or(shown, |tint| shown.tinted(tint));
        if let Some(shade) = self.shade {
            shown.cover.shade = Some(shade.over(shown.cover.shade));
        }
        match self.flash {
            Some(flash) if flash.strength >= 1.0 => Material::glowing(Color::WHITE),
            Some(flash) => {
                let by = crate::num(flash.strength);
                let mut lit = shown.glow(shown.glow.max(by));
                let whiten = |color: &mut Color| {
                    for channel in &mut color.0[..3] {
                        *channel += (Num::ONE - *channel) * by;
                    }
                };
                whiten(&mut lit.color);
                if let Some(laid) = lit.cover.laid_mut() {
                    whiten(&mut laid.second);
                }
                lit
            }
            None => shown,
        }
    }

    /// Move a model that is already turned along the world's axes, and size it on its own.
    pub(crate) fn lay_on(&self, position: &mut [f32; 3], scale: &mut [f32; 3]) {
        for (axis, offset) in position.iter_mut().zip(self.offset) {
            *axis += offset;
        }
        for (axis, factor) in scale.iter_mut().zip(self.scale) {
            *axis *= factor;
        }
    }
}

/// A blow that a figure took on this screen.
#[derive(Clone, Copy)]
pub(crate) struct Blow {
    /// The way it pushed in the world, in metres a second.
    pub(crate) push: [f32; 3],
    /// How long before this picture it was, in seconds.
    pub(crate) since: f32,
    /// When the first picture showed it, on the screen's clock.
    start: Option<f64>,
}

/// A blow is forgotten after this many seconds, and a figure shows no more than the last few.
const BLOW_SECONDS: f32 = 1.5;
const MOST_BLOWS: usize = 4;

/// One picture's model dressings, a slot for each entity it names.
#[derive(Default)]
pub(crate) struct ModelDressings {
    index: HashMap<Entity, u32, BuildHasherDefault<IdentityHasher>>,
    slots: Vec<(Entity, ModelDressing)>,
    /// The kicks that are not over, which outlive their pictures.
    kicks: Vec<(Entity, Kicks)>,
    /// The blows that figures still show.
    blows: Vec<(Entity, Blow)>,
    /// The eye and hand of this picture, once its view is final.
    hand: Option<Hand>,
}

impl ModelDressings {
    /// Start a picture: everything but a flash that is still playing is as the world has it. A
    /// clip is kept for one more picture, for a frame function that asks for it again.
    pub(crate) fn begin(&mut self, time: f32) {
        self.hand = None;
        self.index.clear();
        self.slots.retain_mut(|(_, dressing)| {
            let flash = dressing.flash.filter(|flash| flash.plays(time));
            let playing = dressing.playing.filter(|screened| screened.asked);
            *dressing = ModelDressing {
                flash,
                playing: playing.map(|screened| Screened {
                    asked: false,
                    ..screened
                }),
                ..ModelDressing::default()
            };
            flash.is_some() || playing.is_some()
        });
        for (slot, (entity, _)) in (0..).zip(&self.slots) {
            self.index.insert(*entity, slot);
        }
    }

    /// The picture's view is final: put what is held in front of it and settle every kick.
    pub(crate) fn settle(&mut self, hand: Hand, clock: f64) {
        self.hand = Some(hand);
        let mut kicks = std::mem::take(&mut self.kicks);
        kicks.retain_mut(|(entity, kicks)| {
            let kicked = kicks.settle(clock);
            if kicked.is_some() {
                let slot = self.slot(*entity);
                self.slots[slot as usize].1.kicked = kicked;
            }
            kicked.is_some()
        });
        self.kicks = kicks;
        self.blows.retain_mut(|(_, blow)| {
            let start = *blow.start.get_or_insert(clock);
            #[expect(clippy::cast_possible_truncation, reason = "a blow is seconds old")]
            let since = (clock - start).max(0.0) as f32;
            blow.since = since;
            since < BLOW_SECONDS
        });
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        renumbered.keys(&mut self.kicks);
        renumbered.keys(&mut self.blows);
        renumbered.keys(&mut self.slots);
        self.index.clear();
        for (slot, (entity, _)) in (0..).zip(&self.slots) {
            self.index.insert(*entity, slot);
        }
    }

    /// The blows that a figure still shows.
    pub(crate) fn blows(&self, entity: Entity) -> impl Iterator<Item = Blow> + '_ {
        let own = self.blows.iter().filter(move |(who, _)| *who == entity);
        own.map(|(_, blow)| *blow)
    }

    /// Forget every kick and blow: the world went back to before them.
    pub(crate) fn still(&mut self) {
        self.kicks.clear();
        self.blows.clear();
    }

    /// The near plane that still shows everything held from a view of this height, if anything is.
    pub(crate) fn near(&self, view: super::camera3d::View) -> Option<f32> {
        self.slots
            .iter()
            .filter(|(_, dressing)| !dressing.hidden)
            .filter_map(|(_, dressing)| Some(Shrink::new(view, dressing.hold?.fov).near()))
            .min_by(f32::total_cmp)
    }

    /// The entities the player holds in this picture.
    pub(crate) fn held(&self) -> impl Iterator<Item = Entity> + '_ {
        let held = self
            .slots
            .iter()
            .filter(|(_, dressing)| dressing.hold.is_some());
        held.map(|(entity, _)| *entity)
    }

    /// The eye and hand of this picture, once its view is final.
    pub(crate) const fn hand(&self) -> Option<&Hand> {
        self.hand.as_ref()
    }

    pub(crate) fn get(&self, entity: Entity) -> Option<&ModelDressing> {
        let slot = *self.index.get(&entity)?;
        Some(&self.slots[slot as usize].1)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (Entity, &ModelDressing)> + '_ {
        self.slots
            .iter()
            .map(|(entity, dressing)| (*entity, dressing))
    }

    fn slot(&mut self, entity: Entity) -> u32 {
        let slots = &mut self.slots;
        *self.index.entry(entity).or_insert_with(|| {
            slots.push((entity, ModelDressing::default()));
            u32::try_from(slots.len() - 1).expect("a screen dresses fewer than 2^32 models")
        })
    }
}

pub(crate) mod argument;

/// How an entity's model looked in one picture, as `TestScreen::model_look` reads it.
///
/// ```
/// use thrum::prelude::*;
/// let mut game = Game::new("Orchard")
///     .scene(|scene: &mut Scene| scene.camera(Camera3d::default()))
///     .test()
///     .unwrap();
/// let apple = game
///     .spawn((Transform3d::ORIGIN, Model::sphere(0.1).material(Color::RED)))
///     .unwrap();
/// game.screen().picture(true).unwrap();
/// let look = game.screen().model_look(apple).unwrap();
/// assert_eq!(look.material, Material::matte(Color::RED));
/// assert!(!look.hidden);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ModelLook {
    /// The material the picture shows.
    ///
    /// ```
    /// fn material(look: thrum::ModelLook) -> thrum::Material { look.material }
    /// ```
    pub material: Material,
    /// The scale on the model's own axes, the entity's own scale and its parents' included.
    ///
    /// ```
    /// fn squashed(look: thrum::ModelLook) -> bool { look.scale[1] < 1.0 }
    /// ```
    pub scale: [f32; 3],
    /// Whether a frame function hid the model, or something it is attached to.
    ///
    /// ```
    /// fn hidden(look: thrum::ModelLook) -> bool { look.hidden }
    /// ```
    pub hidden: bool,
    /// The clip an asset's model plays and the seconds into it, or `None` at rest.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const RUN: ModelClip = ModelClip::new("fox", "Run", 0.8);
    /// fn runs(look: thrum::ModelLook) -> bool { look.clip.is_some_and(|(clip, _)| clip == RUN) }
    /// ```
    pub clip: Option<(ModelClip, f32)>,
}

impl ModelDressings {
    pub(crate) fn look(
        &self,
        entity: Entity,
        material: Material,
        at: Transform3d,
        pose: Option<PlayedPose>,
    ) -> ModelLook {
        let dressing = self.get(entity).copied().unwrap_or_default();
        ModelLook {
            material: dressing.material(material),
            scale: dressing.scale.map(|axis| axis * at.scale.float()),
            hidden: dressing.hidden || !dressing.own_eyes(),
            clip: pose.map(|pose| (pose.to.0, pose.to.1)),
        }
    }
}
