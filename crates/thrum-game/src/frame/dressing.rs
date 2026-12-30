//! One screen’s sprite dressing. The pose calculation reads it without a
//! borrow of the frame callback or of the particle and light lists.
use crate::{ClipAsset, Color, Entity, Seconds, ids::hash::IdentityHasher};
use std::{collections::HashMap, hash::BuildHasherDefault};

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
    pub(super) fn is_plain(&self) -> bool {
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
    pub(super) fn clear_picture(&mut self, time: f32) {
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
    pub(super) fn slot(&mut self, entity: Entity) -> u32 {
        let slots = &mut self.slots;
        *self.index.entry(entity).or_insert_with(|| {
            slots.push((entity, Dressing::default()));
            u32::try_from(slots.len() - 1).expect("a screen dresses fewer than 2^32 sprites")
        })
    }

    pub(super) fn at(&mut self, slot: u32) -> &mut Dressing {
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
