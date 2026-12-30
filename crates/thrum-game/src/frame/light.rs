//! Light and darkness in a 2D scene. Each kind of light state keeps one owner:
//!
//! - [`Light2d`] is world state: a component a rule lights, moves and puts out, saved and in
//!   the digest.
//! - A scene's [`Lighting2d`] declares it lit. `Screen<Lighting2d>` is this screen's ambient
//!   colour, which lasts until a frame function sets it again or the scene is entered again.
//! - A dressing (`Shown<Light2d>`) and a light drawn with no entity (`Draw2d::light`) are this
//!   screen's, for one picture or the lasting time the draw names.
//!
//! After the frame functions run, the SDK gathers the picture's lights at the poses the
//! picture shows (`ScreenLights::gather`). The test screen reads them, and the play host hands
//! them to the renderer through the picture callback as that picture's ambient colour and
//! lights. Nothing here writes a component, a resource or the tick page.

use std::{
    collections::{BTreeSet, HashMap},
    hash::BuildHasherDefault,
};

use thrum_core::{Handle, sim::PublicationPage};

use crate::Color;
use crate::ids::hash::IdentityHasher;
use crate::{
    Entity, Light2d, Lighting2d, Num, Vec2, ids::location::Made, run::members::PublishedMembers,
};

/// A frame function's dressing of one entity's light, for one picture.
#[derive(Clone, Copy, Default)]
pub(crate) struct LightDressing {
    strength: Option<f32>,
    radius: Option<f32>,
    hidden: bool,
}

/// A light a frame function drew with no entity.
#[derive(Clone)]
pub(crate) struct DrawnLight {
    light: Light2d,
    at: Vec2,
    turn: f32,
    /// `None` lasts the picture it was drawn for.
    duration: Option<f32>,
    visible_since: Option<f32>,
    made: Made,
}

/// One light of a picture, as the test screen reports it and as the renderer draws it.
///
/// ```
/// fn bright(light: &thrum::LightLook) -> bool { light.strength > 1.0 }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightLook {
    /// The entity whose [`Light2d`] this is, or `None` for a light drawn with no entity.
    ///
    /// ```
    /// fn drawn(light: &thrum::LightLook) -> bool { light.entity.is_none() }
    /// ```
    pub entity: Option<Entity>,
    /// The world place of its centre, at the pose this picture shows.
    ///
    /// ```
    /// fn place(light: &thrum::LightLook) -> [f32; 2] { light.at }
    /// ```
    pub at: [f32; 2],
    /// Its colour as given, before its strength.
    ///
    /// ```
    /// fn white(light: &thrum::LightLook) -> bool { light.color == thrum::Color::WHITE }
    /// ```
    pub color: Color,
    /// What its colour is multiplied by: the light's own strength, or this picture's.
    ///
    /// ```
    /// fn dimmed(light: &thrum::LightLook) -> bool { light.strength < 1.0 }
    /// ```
    pub strength: f32,
    /// The world distance at which it reaches nothing.
    ///
    /// ```
    /// fn reach(light: &thrum::LightLook) -> f32 { light.radius }
    /// ```
    pub radius: f32,
    /// The world distance within which it has its full colour, never more than its radius.
    ///
    /// ```
    /// fn pool(light: &thrum::LightLook) -> f32 { light.inner }
    /// ```
    pub inner: f32,
    /// A cone's direction and angle, or `None` for a round light.
    ///
    /// ```
    /// fn beam(light: &thrum::LightLook) -> bool { light.cone.is_some() }
    /// ```
    pub cone: Option<LightCone>,
}

/// The spread of a cone light in a picture.
///
/// ```
/// fn wide(cone: thrum::LightCone) -> bool { cone.angle > 1.0 }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightCone {
    /// Counterclockwise angle of its axis from the world's X axis, in radians.
    ///
    /// ```
    /// fn bearing(cone: thrum::LightCone) -> f32 { cone.direction }
    /// ```
    pub direction: f32,
    /// The whole angle between its sides, in radians.
    ///
    /// ```
    /// fn spread(cone: thrum::LightCone) -> f32 { cone.angle }
    /// ```
    pub angle: f32,
}

impl LightLook {
    fn of(light: &Light2d, entity: Option<Entity>, at: [f32; 2], turn: f32) -> Self {
        let radius = light.radius.float();
        Self {
            entity,
            at,
            color: light.color,
            strength: light.strength.float(),
            radius,
            inner: light.inner.float().min(radius),
            cone: light.cone.map(|angle| LightCone {
                direction: turn,
                angle: angle.turns_f32().rem_euclid(1.0) * std::f32::consts::TAU,
            }),
        }
    }

    /// The renderer's scene-linear colour: the colour times the strength.
    #[cfg_attr(
        not(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only the play host draws lights")
    )]
    pub(crate) fn linear(&self) -> [f32; 3] {
        let [r, g, b, _] = self.color.0.map(Num::float);
        [r, g, b].map(|channel| channel * self.strength)
    }
}

/// The lights of one screen: what frame functions dressed and drew, and the picture's lights
/// gathered from them and the world.
#[derive(Default)]
pub(crate) struct ScreenLights {
    dressing: HashMap<Entity, LightDressing, BuildHasherDefault<IdentityHasher>>,
    drawn: Vec<DrawnLight>,
    /// The picture's ambient colour, or `None` when the scene is not lit.
    pub(crate) ambient: Option<Color>,
    /// The picture's lights, in their drawing order: entities' lights, then drawn ones.
    pub(crate) lights: Vec<LightLook>,
    /// Which line of the game drew each of those that no entity has: the last of them.
    pub(crate) made: Vec<Made>,
    limit: usize,
    dropped: u32,
    limit_reported: bool,
    index: PublishedMembers<Light2d>,
    /// The scenes already named as holding a light they do not draw.
    unlit_reported: BTreeSet<usize>,
}

impl ScreenLights {
    /// The entities whose light a frame function dressed in this picture.
    pub(crate) fn dressed(&self) -> impl Iterator<Item = Entity> + '_ {
        self.dressing.keys().copied()
    }

    pub(crate) fn submitted(&mut self, now: f32) {
        for light in &mut self.drawn {
            light.visible_since.get_or_insert(now);
        }
    }

    pub(crate) fn begin(&mut self, time: f32) {
        self.dressing.clear();
        self.drawn.retain(|light| {
            light.duration.is_some_and(|duration| {
                light
                    .visible_since
                    .is_none_or(|since| since + duration > time)
            })
        });
    }
}

/// What gathering a picture's lights needs from the screen and the world.
pub(crate) struct LightScene<'a> {
    /// This viewer's camera after frame functions and shake.
    pub(crate) bounds: [[f32; 2]; 2],
    /// The scene's index, for its one diagnostic when it is not lit.
    pub(crate) scene: usize,
    pub(crate) label: &'a str,
    /// The scene's declaration, `None` when it is not lit.
    pub(crate) declared: Option<Lighting2d>,
    /// This screen's ambient colour.
    pub(crate) ambient: Color,
    pub(crate) page: &'a PublicationPage,
    /// Where this picture shows an entity, or `None` when it has no place or is hidden with what
    /// it is attached to.
    pub(crate) pose: &'a dyn Fn(Handle, Entity) -> Option<crate::Pose2d>,
}

impl ScreenLights {
    /// Gather this picture's ambient colour and lights. Returns the diagnostics to publish.
    pub(crate) fn gather(&mut self, scene: &LightScene<'_>, diagnostics: &mut Vec<String>) {
        self.lights.clear();
        self.made.clear();
        let column = self.index.update(scene.page);
        let Some(declared) = scene.declared else {
            self.ambient = None;
            self.dropped = 0;
            if !self.index.slots().is_empty() && self.unlit_reported.insert(scene.scene) {
                diagnostics.push(format!(
                    "Light2d: the scene {} is not lit, so its lights draw nothing. Declare it lit with scene.lighting(Lighting2d::ambient(..)).",
                    scene.label
                ));
            }
            return;
        };
        self.ambient = Some(scene.ambient);
        self.limit = declared.lights as usize;
        // Count only lamps reaching this pane. A far room cannot spend
        // its neighbour's budget. Use the final dressed radius.
        let [centre, half] = scene.bounds;
        let reaches = |look: &LightLook| {
            (0..2).all(|axis| {
                (f64::from(look.at[axis]) - f64::from(centre[axis])).abs() - f64::from(look.radius)
                    < f64::from(half[axis])
            })
        };
        let mut dropped = 0_u32;
        let page = scene.page;
        for &slot in self.index.slots() {
            let Some(handle) = page.handle(slot) else {
                continue;
            };
            let Some(entity) = page.stable_id(slot).map(|id| Entity(id.0)) else {
                continue;
            };
            let Some(light) = column.current(handle) else {
                continue;
            };
            let dressing = self.dressing.get(&entity).copied().unwrap_or_default();
            if dressing.hidden {
                continue;
            }
            let Some(pose) = (scene.pose)(handle, entity) else {
                continue;
            };
            let mut look = LightLook::of(&light.0, Some(entity), pose.position, pose.turn);
            if let Some(strength) = dressing.strength {
                look.strength = strength;
            }
            if let Some(radius) = dressing.radius {
                look.radius = radius;
                look.inner = look.inner.min(radius);
            }
            if !reaches(&look) {
                continue;
            }
            if self.lights.len() >= self.limit {
                dropped = dropped.saturating_add(1);
                continue;
            }
            self.lights.push(look);
        }
        for drawn in &self.drawn {
            let at = [drawn.at.x.float(), drawn.at.y.float()];
            let look = LightLook::of(&drawn.light, None, at, drawn.turn);
            if !reaches(&look) {
                continue;
            }
            if self.lights.len() >= self.limit {
                dropped = dropped.saturating_add(1);
                continue;
            }
            self.lights.push(look);
            self.made.push(drawn.made);
        }
        self.dropped = dropped;
        if dropped == 0 {
            self.limit_reported = false;
        } else if !std::mem::replace(&mut self.limit_reported, true) {
            diagnostics.push(format!(
                "Light2d: {dropped} lights past the scene {}'s count of {} were not drawn in this picture. Show fewer lights, or raise the count with Lighting2d::lights(..).",
                scene.label, self.limit
            ));
        }
    }
}

pub(crate) mod argument;
