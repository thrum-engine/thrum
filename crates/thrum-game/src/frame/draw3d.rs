//! What frame functions draw in a 3D picture that is no entity: particles, drawn lights, streaks,
//! ribbons and decals.
//!
//! It is screen state kept in [`Looks`](super::look::Looks), and the world never sees it. A frame function only asks:
//! a [`Spot3d`] has no place until the picture's view and poses are final, so [`Drawings::settle`]
//! finds the places after every frame function has run. The test screen reads the settled lists,
//! and the play host draws them.
use super::{
    light3d::LightLook3d,
    particle::{
        PendingEmit, ScreenParticles,
        deep::{Aim, Burst3d, Scene},
    },
    spot::Spotted,
};
use crate::{Color, EffectAsset, Light3d, Spot3d};
pub(crate) use settling::Settling;
use settling::{Caller, Lasting, Notices};

pub(crate) mod argument;
pub(crate) mod decal;
pub(crate) mod line;
pub(crate) mod roof;
mod settling;
pub(crate) mod trail;
pub(crate) mod writer;

#[cfg(thrum_display)]
#[cfg(not(thrum_flat))]
pub(crate) use decal::MOST as MOST_DECALS;
pub(crate) use decal::Shown as ShownDecal;

pub(crate) use line::{Joint, Ribbon};
/// A stream asked for in this picture of a 3D scene.
struct Emit3d {
    effect: EffectAsset,
    spot: Spot3d,
    toward: Option<[f32; 3]>,
    drift: [f32; 3],
    color: Color,
    scale: f32,
    rate: f32,
    key: u64,
    caller: Caller,
}

/// A light that a frame function drew.
struct DrawnLight3d {
    light: Light3d,
    spot: Spot3d,
    /// Where the last picture had its spot.
    place: Option<Spotted>,
    toward: Option<[f32; 3]>,
    lasting: Lasting,
    caller: Caller,
}

/// A 3D burst of the last picture, returned by [`crate::TestScreen::bursts3d`].
///
/// ```
/// fn place(burst: &thrum::DrawnBurst3d) -> [f32; 3] { burst.at }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DrawnBurst3d {
    /// The effect it threw.
    ///
    /// ```
    /// fn effect(burst: &thrum::DrawnBurst3d) -> thrum::EffectAsset { burst.effect }
    /// ```
    pub effect: EffectAsset,
    /// The place it was thrown from. That of an effect that `follows` is where its spot is now.
    ///
    /// ```
    /// fn low(burst: &thrum::DrawnBurst3d) -> bool { burst.at[1] < 0.1 }
    /// ```
    pub at: [f32; 3],
}

/// All that this screen's frame functions drew in 3D.
#[derive(Default)]
pub(crate) struct Drawings {
    bursts: Vec<(Burst3d, Caller)>,
    emits: Vec<Emit3d>,
    lights: Vec<DrawnLight3d>,
    lines: line::Lines,
    trails: trail::Trails,
    decals: decal::Decals,
    /// The picture's lines, tracers and trails: their joints in one row, and which are whose.
    pub(crate) joints: Vec<Joint>,
    pub(crate) ribbons: Vec<Ribbon>,
    /// The picture's decals, the oldest first.
    pub(crate) shown_decals: Vec<ShownDecal>,
    /// The picture's drawn lights, the strongest first.
    pub(crate) shown_lights: Vec<LightLook3d>,

    notes: Notices,
}

/// The most lights of [`crate::Draw3d::light`] that one picture shows.
pub(crate) const MOST_LIGHTS: usize = 8;

impl Drawings {
    /// Start a picture: what was asked for the last one alone is forgotten.
    pub(crate) fn begin(&mut self) {
        self.bursts.clear();
        self.emits.clear();
    }

    /// Going back in time leaves no mark of what has not happened yet.
    pub(crate) fn rewind(&mut self) {
        self.lines = line::Lines::default();
        self.trails = trail::Trails::default();
        self.decals = decal::Decals::default();
        self.lights.clear();
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        self.lines.renumber(renumbered);
        self.decals.renumber(renumbered);
        self.lights
            .retain_mut(|light| light.spot.renumber(renumbered));
    }

    /// The lines for the maker of the game, each once.
    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes.messages)
    }

    fn settle(&mut self, particles: &mut ScreenParticles, picture: &Settling<'_>) {
        self.settle_particles(particles, picture);
        self.settle_lights(picture);
        self.joints.clear();
        self.ribbons.clear();
        let mut strokes = line::Strokes {
            joints: &mut self.joints,
            ribbons: &mut self.ribbons,
        };
        self.lines.settle(picture, &mut strokes, &mut self.notes);
        self.trails.draw(picture, &mut strokes, &mut self.notes);
        self.decals
            .settle(picture, &mut self.shown_decals, &mut self.notes);
        if let Some(sight) = picture.sight {
            let joints = &self.joints;
            self.ribbons.retain(|ribbon| ribbon.shows(joints, &sight));
            self.shown_decals.retain(|ShownDecal { drawn, .. }| {
                let across = drawn.size * picture.shapes.across(drawn.sprite.id);
                sight.sees(drawn.at, across * 0.5)
            });
        }
    }

    fn settle_particles(&mut self, particles: &mut ScreenParticles, picture: &Settling<'_>) {
        let place = |spot| picture.place(spot);
        let scene = Scene {
            now: picture.now,
            dt: picture.dt,
            most: picture.most_particles,
            amount: picture.amount,
            effects: picture.effects,
            place: &place,
            sight: picture.sight,
            shapes: picture.shapes,
            #[cfg(not(thrum_flat))]
            roofs: picture.roofs.as_ref(),
        };
        for (burst, caller) in std::mem::take(&mut self.bursts) {
            match picture.place(burst.spot) {
                Some(place) => particles.burst3d(&burst, place, caller.into(), &scene),
                None => self.notes.lost("burst", burst.spot, caller),
            }
        }
        for emit in std::mem::take(&mut self.emits) {
            let Some(place) = picture.place(emit.spot) else {
                self.notes.lost("emit", emit.spot, emit.caller);
                continue;
            };
            particles.pending_emits.push(PendingEmit {
                effect: emit.effect,
                at: place.at,
                caller: emit.caller,
                key: emit.key,
                color: emit.color,
                scale: emit.scale,
                direction: None,
                rate: emit.rate,
                deep: Some(Aim {
                    of: emit.spot.of(picture.showing),
                    spot: emit.spot,
                    place,
                    toward: emit.toward,
                    drift: emit.drift,
                    made: emit.caller.into(),
                }),
            });
        }
        particles.settle3d(&scene);
    }

    fn settle_lights(&mut self, picture: &Settling<'_>) {
        self.shown_lights.clear();
        let mut lights = std::mem::take(&mut self.lights);
        lights.retain_mut(|light| {
            if !light.lasting.shows(picture.now) {
                return false;
            }
            light.place = picture.place(light.spot).or(light.place);
            let Some(place) = light.place else {
                self.notes.lost("light", light.spot, light.caller);
                return false;
            };
            let toward = Aim {
                of: None,
                spot: light.spot,
                place,
                toward: light.toward,
                drift: [0.0; 3],
                made: light.caller.into(),
            }
            .axis();
            let at = place
                .held
                .map_or(place.at, |held| held.shrink.lamp(held.at));
            let shown = LightLook3d::drawn(&light.light, at, toward).map(|look| LightLook3d {
                made: light.caller.into(),
                ..look
            });
            self.shown_lights.extend(shown);
            true
        });
        self.lights = lights;
        // Keep the lights that matter most where the picture is taken from.
        let matters = |light: &LightLook3d| light.matters(picture.eye);
        self.shown_lights
            .sort_by(|a, b| matters(b).total_cmp(&matters(a)));
        self.shown_lights.truncate(MOST_LIGHTS);
    }
}
