//! Lend only this viewer's drawing cursor to an authored frame callback.
use super::{Blow, MOST_BLOWS, ModelDressing, Screened};
use crate::frame::{EventCursor, FrameArgument, FrameContext, look::Looks};
use crate::{
    Color, Entity, Material, Model, Play, Seconds, ShaderInput, Shown,
    definition::{clip::Playing, material::Shade},
    frame::kick::{Kick, Kicks},
};
use std::cell::RefCell;
impl Shown<'_, Model> {
    /// Dress one entity's model on this screen.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Apple;
    /// fn bob(apples: Query<Entity, With<Apple>>, mut shown: Shown<Model>, frame: Frame) {
    ///     for apple in &apples {
    ///         shown.of(apple).turn_y(frame.seconds());
    ///     }
    /// }
    /// ```
    pub fn of(&mut self, entity: Entity) -> ShownModel<'_> {
        ShownModel {
            slot: self.looks.borrow_mut().poses.models.slot(entity),
            looks: self.looks,
            time: self.time,
        }
    }
}

impl FrameArgument for Shown<'_, Model> {
    type Scratch = ();
    type Item<'a> = Shown<'a, Model>;

    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::of::<Shown<'static, Model>>(
            crate::frame::NeedKind::Deep,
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

/// A model dressed on the current screen for this picture. The world never sees it.
///
/// ```
/// use thrum::prelude::*;
/// fn dress(mut shown: Shown<Model>, entity: Entity) { let _model = shown.of(entity); }
/// ```
pub struct ShownModel<'a> {
    slot: u32,
    looks: &'a RefCell<Looks>,
    time: f32,
}

impl<'a> ShownModel<'a> {
    /// The same model once more.
    pub(in crate::frame) fn again(&self) -> Self {
        let looks: &'a RefCell<Looks> = self.looks;
        ShownModel { looks, ..*self }
    }
}

impl ShownModel<'_> {
    pub(in crate::frame) fn dress(&mut self, change: impl FnOnce(&mut ModelDressing)) {
        change(&mut self.looks.borrow_mut().poses.models.slots[self.slot as usize].1);
    }

    /// Kick this model alone, in its own axes or in the eye's while it is held. It settles by
    /// itself and adds up with the model's other kicks, of which the last 16 are kept.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn recoil(gun: &mut thrum::ShownModel) { gun.kick(Kick::back(0.05).up(4.0)); }
    /// ```
    pub fn kick(&mut self, kick: Kick) {
        let models = &mut self.looks.borrow_mut().poses.models;
        let entity = models.slots[self.slot as usize].0;
        let known = models.kicks.iter().position(|(owner, _)| *owner == entity);
        let at = known.unwrap_or_else(|| {
            models.kicks.push((entity, Kicks::default()));
            models.kicks.len() - 1
        });
        models.kicks[at].1.kick(&kick);
    }

    /// Bend a [`Figure`](crate::Figure)'s back as a blow does, and let it swing upright again over
    /// what else it does. `push` is the way the blow went, in metres a second along the world's
    /// axes: 2 is a slap and 6 a club. It moves the picture alone. What a blow does to the figure's
    /// place, its walk or its health is a rule's.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Event)] struct Struck { who: Entity, push: Vec3 }
    /// fn hurt(blows: Events<Struck>, mut shown: Shown<Model>) {
    ///     for blow in blows.read() { shown.of(blow.who).flinch(blow.push); }
    /// }
    /// ```
    pub fn flinch(&mut self, push: impl Into<[f32; 3]>) {
        let push = push.into().map(|axis| finite(axis, 0.0));
        let models = &mut self.looks.borrow_mut().poses.models;
        let entity = models.slots[self.slot as usize].0;
        let own = |(who, _): &(Entity, Blow)| *who == entity;
        let first = models.blows.iter().position(own);
        if models.blows.iter().filter(|blow| own(blow)).count() == MOST_BLOWS
            && let Some(first) = first
        {
            models.blows.remove(first);
        }
        let blow = Blow {
            push,
            since: 0.0,
            start: None,
        };
        models.blows.push((entity, blow));
    }

    /// Turn the model about its own upward axis by an angle in radians, anticlockwise seen from
    /// above, on top of the entity's own rotation. The entity still glides between ticks.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn spin(coin: &mut thrum::ShownModel, frame: Frame) { coin.turn_y(frame.seconds() * 3.0); }
    /// ```
    pub fn turn_y(&mut self, radians: f32) {
        self.dress(|dressing| dressing.turn[1] = finite(radians, 0.0));
    }

    /// Tip the model about its own sideways axis by an angle in radians: its front lifts for a
    /// positive angle. It comes after `turn_y`.
    ///
    /// ```
    /// fn nod(head: &mut thrum::ShownModel) { head.turn_x(-0.2); }
    /// ```
    pub fn turn_x(&mut self, radians: f32) {
        self.dress(|dressing| dressing.turn[0] = finite(radians, 0.0));
    }

    /// Lean the model about its own front-to-back axis by an angle in radians: it leans to its
    /// left for a positive angle. It comes after `turn_y` and `turn_x`.
    ///
    /// ```
    /// fn bank(ship: &mut thrum::ShownModel) { ship.turn_z(0.4); }
    /// ```
    pub fn turn_z(&mut self, radians: f32) {
        self.dress(|dressing| dressing.turn[2] = finite(radians, 0.0));
    }

    /// Move the model along the world's axes, in metres.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn bob(apple: &mut thrum::ShownModel, frame: Frame) {
    ///     apple.offset([0.0, 0.1 * frame.seconds().sin(), 0.0]);
    /// }
    /// ```
    pub fn offset(&mut self, displacement: [f32; 3]) {
        self.dress(|dressing| dressing.offset = displacement.map(|axis| finite(axis, 0.0)));
    }

    /// Multiply the model's size about its transform. What is attached to the entity grows with it.
    ///
    /// ```
    /// fn grow(apple: &mut thrum::ShownModel) { apple.scale(1.5); }
    /// ```
    pub fn scale(&mut self, multiplier: f32) {
        self.scale_xyz(multiplier, multiplier, multiplier);
    }

    /// Multiply the model's width, height and depth separately about its transform, to squash or
    /// stretch it. `scale(s)` is `scale_xyz(s, s, s)`. A part attached to the entity stretches the
    /// same way: one that stands at a slant gets longer or shorter along its own sides and is not
    /// skewed.
    ///
    /// ```
    /// fn land(hero: &mut thrum::ShownModel) { hero.scale_xyz(1.2, 0.7, 1.2); }
    /// ```
    pub fn scale_xyz(&mut self, x: f32, y: f32, z: f32) {
        self.dress(|dressing| dressing.scale = [x, y, z].map(|axis| finite(axis, 1.0)));
    }

    /// Show the model in another material, or a matte colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn mark(goal: &mut thrum::ShownModel) { goal.material(Material::glowing(Color::GOLD)); }
    /// ```
    pub fn material(&mut self, material: impl Into<Material>) {
        let material = material.into();
        self.dress(|dressing| dressing.material = Some(material));
    }

    /// Give one `f32` field of the surface shader that the model wears a value of its own in this picture,
    /// as [`Material::with`](crate::Material::with) does. A model that wears another shader, or none, wears
    /// the field's.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub mod dissolve { pub const GONE: thrum::ShaderInput<f32> = thrum::__derive::shader_input("dissolve", "gone"); } }
    /// #[derive(Component)] struct Leaving;
    /// fn leave(leaving: Query<(Entity, &Leaving)>, mut shown: Shown<Model>, frame: Frame) {
    ///     for (entity, _) in &leaving {
    ///         shown.of(entity).set(art::dissolve::GONE, frame.in_scene().sin().abs());
    ///     }
    /// }
    /// ```
    pub fn set(&mut self, input: ShaderInput<f32>, value: f32) {
        let value = Shade::of(input, crate::num(finite(value, 0.0)));
        self.dress(|dressing| dressing.shade = Some(value.over(dressing.shade)));
    }

    /// Multiply the material's colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn chill(hero: &mut thrum::ShownModel) { hero.tint(Color::hex(0x9fc4ff)); }
    /// ```
    pub fn tint(&mut self, tint: Color) {
        self.dress(|dressing| dressing.tint = Some(tint));
    }

    /// Light the model white for a duration on the screen's clock.
    ///
    /// ```
    /// fn hit(hero: &mut thrum::ShownModel) { hero.flash(thrum::seconds(0.1)); }
    /// ```
    pub fn flash(&mut self, duration: Seconds) {
        let flash = self.looks.borrow().flashes.begin(self.time, duration);
        self.dress(|dressing| dressing.flash = flash);
    }

    /// Play a clip on this screen in place of the one the world plays, blending out of the clip
    /// the last picture's frame function asked for. Ask in every picture: a clip that plays
    /// already goes on, and one no longer asked for gives way to the world's.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const WAVE: ModelClip = ModelClip::new("clerk", "Wave", 1.2);
    /// #[derive(Component)] struct Clerk;
    /// fn greet(clerks: Query<Entity, With<Clerk>>, mut shown: Shown<Model>) {
    ///     for clerk in &clerks {
    ///         shown.of(clerk).play(WAVE);
    ///     }
    /// }
    /// ```
    pub fn play(&mut self, play: impl Into<Play>) {
        let time = self.time;
        self.dress(|dressing| {
            let old = dressing
                .playing
                .map(|old| (old.playing, f64::from((time - old.since).max(0.0))));
            dressing.playing = match Playing::next(old, play.into()) {
                Some(playing) => Some(Screened {
                    playing,
                    since: time,
                    asked: true,
                }),
                None => dressing.playing.map(|old| Screened { asked: true, ..old }),
            };
        });
    }

    /// Hide a body from this player's camera for this picture. The body
    /// still casts a shadow and appears to the other players and mirrors.
    /// Use this in a first-person camera's frame function.
    ///
    /// ```
    /// fn first_person(body: &mut thrum::ShownModel) { body.hide_from_own_eyes(); }
    /// ```
    pub fn hide_from_own_eyes(&mut self) {
        self.dress(|dressing| dressing.own_eyes = false);
    }

    /// Leave the model out of this picture, with its shadow.
    ///
    /// ```
    /// fn first_person(me: &mut thrum::ShownModel) { me.hide(); }
    /// ```
    pub fn hide(&mut self) {
        self.dress(|dressing| dressing.hidden = true);
    }
}

fn finite(value: f32, otherwise: f32) -> f32 {
    if value.is_finite() { value } else { otherwise }
}
