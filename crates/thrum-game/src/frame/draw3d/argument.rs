//! Queue a request in a frame function without access to the active host or its device.
use super::{
    Drawings, DrawnLight3d, Emit3d,
    settling::{Lasting, finite, length},
};
use crate::{
    Color, EffectAsset, Light3d, Seconds, Spot3d,
    frame::{look::Looks, particle::deep::Burst3d},
};
use std::cell::RefCell;
use std::{cell::RefMut, panic::Location};

/// Draws effects, lights, lines and marks that are no entity on this 3D screen: smoke, a muzzle
/// flash, a tracer, a skid mark, a bullet hole.
///
/// All of it is for show, on this screen alone. What everyone must see, or what must push
/// something, is an entity. A place is a [`Vec3`](crate::Vec3), a `[f32; 3]` or a [`Spot3d`].
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Event)] struct Shot { gun: Entity }
/// const SMOKE: EffectAsset = EffectAsset::new("effects/smoke");
/// fn flash(shots: Events<Shot>, mut draw: Draw3d) {
///     for shot in shots.read() { draw.burst(SMOKE, Spot3d::on(shot.gun, [0.0, 0.02, -0.32])); }
/// }
/// ```
pub struct Draw3d<'a> {
    pub(super) looks: &'a RefCell<Looks>,
}

pub(super) fn drawings(looks: &RefCell<Looks>) -> RefMut<'_, Drawings> {
    RefMut::map(looks.borrow_mut(), |looks| {
        looks.drawn3d.get_or_insert_with(Box::default).as_mut()
    })
}

impl<'a> Draw3d<'a> {
    pub(crate) const fn within(looks: &'a RefCell<Looks>) -> Self {
        Self { looks }
    }
}

impl Draw3d<'_> {
    /// Throw the particles of an effect once. They go ahead from a spot on an entity and up from a
    /// plain place, unless [`BurstDraw3d::toward`] says another way.
    ///
    /// An effect with no file under `assets/effects/` shows one soft dot for a moment.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DUST: EffectAsset = EffectAsset::new("effects/dust");
    /// fn land(mut draw: Draw3d) { draw.burst(DUST, vec3(0, 0, -4)).scale(1.5); }
    /// ```
    #[track_caller]
    pub fn burst(&mut self, effect: EffectAsset, at: impl Into<Spot3d>) -> BurstDraw3d<'_> {
        let mut all = drawings(self.looks);
        all.bursts.push((
            Burst3d {
                effect,
                spot: at.into(),
                toward: None,
                drift: [0.0; 3],
                color: Color::WHITE,
                scale: 1.0,
                rate: 1.0,
                lasting: 0.25,
            },
            Location::caller(),
        ));
        BurstDraw3d {
            index: all.bursts.len() - 1,
            looks: self.looks,
        }
    }

    /// Keep a stream of an effect's particles going for as long as this is asked in each picture.
    /// Those alive live out their lives when it is no longer asked.
    ///
    /// Each entity's spot has a stream of its own. Plain places asked from one line of code need a
    /// [`EmitDraw3d::key`] each.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Chimney;
    /// const SMOKE: EffectAsset = EffectAsset::new("effects/smoke");
    /// fn smoke(chimneys: Query<Entity, With<Chimney>>, mut draw: Draw3d) {
    ///     for chimney in &chimneys {
    ///         draw.emit(SMOKE, Spot3d::on(chimney, [0.0, 2.0, 0.0])).toward(Vec3::UP);
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn emit(&mut self, effect: EffectAsset, at: impl Into<Spot3d>) -> EmitDraw3d<'_> {
        let mut all = drawings(self.looks);
        all.emits.push(Emit3d {
            effect,
            spot: at.into(),
            toward: None,
            drift: [0.0; 3],
            color: Color::WHITE,
            scale: 1.0,
            rate: 1.0,
            key: 0,
            caller: Location::caller(),
        });
        EmitDraw3d {
            index: all.emits.len() - 1,
            looks: self.looks,
        }
    }

    /// Draw a light that is no entity, for this picture: a muzzle flash, a spark. It stays on its
    /// spot as that moves. A picture shows eight of them on top of the scene's own lamps, the
    /// strongest first.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn blast(mut draw: Draw3d, at: Vec3) {
    ///     let flash = Light3d::point(Color::rgb(1.0, 0.7, 0.4), 12).lumens(40_000);
    ///     draw.light(flash, at).lasting(seconds(0.05));
    /// }
    /// ```
    #[track_caller]
    pub fn light(&mut self, light: Light3d, at: impl Into<Spot3d>) -> LightDraw3d<'_> {
        let mut all = drawings(self.looks);
        all.lights.push(DrawnLight3d {
            light,
            spot: at.into(),
            place: None,
            toward: None,
            lasting: Lasting::default(),
            caller: Location::caller(),
        });
        LightDraw3d {
            index: all.lights.len() - 1,
            looks: self.looks,
        }
    }
}

/// A burst just thrown in a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn hit(mut draw: Draw3d, at: Vec3, wall: Vec3) {
///     draw.burst(EffectAsset::new("effects/dust"), at).toward(wall).scale(0.5);
/// }
/// ```
pub struct BurstDraw3d<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the burst is thrown already, and each call only refines it"
)]
impl BurstDraw3d<'_> {
    fn edit(self, change: impl FnOnce(&mut Burst3d)) -> Self {
        change(&mut drawings(self.looks).bursts[self.index].0);
        self
    }

    /// Throw them this way: a wall's normal, for the dust of a hit.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn sparks(burst: thrum::BurstDraw3d, wall: Vec3) { burst.toward(wall); }
    /// ```
    pub fn toward(self, direction: impl Into<[f32; 3]>) -> Self {
        self.edit(|burst| burst.toward = Some(direction.into()))
    }

    /// Let air that moves so many metres a second carry them, as far as the effect's `drag` holds
    /// them to it.
    ///
    /// ```
    /// fn windy(burst: thrum::BurstDraw3d) { burst.drift([1.0, 0.0, 0.2]); }
    /// ```
    pub fn drift(self, wind: impl Into<[f32; 3]>) -> Self {
        self.edit(|burst| burst.drift = finite(wind.into()))
    }

    /// Multiply the effect's colours.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn red_dust(burst: thrum::BurstDraw3d) { burst.color(Color::rgb(0.8, 0.4, 0.3)); }
    /// ```
    pub fn color(self, color: Color) -> Self {
        self.edit(|burst| burst.color = color)
    }

    /// Multiply the size of its particles.
    ///
    /// ```
    /// fn big(burst: thrum::BurstDraw3d) { burst.scale(2.0); }
    /// ```
    pub fn scale(self, scale: f32) -> Self {
        self.edit(|burst| burst.scale = scale)
    }

    /// Multiply the effect's `count`.
    ///
    /// ```
    /// fn heavy(burst: thrum::BurstDraw3d) { burst.rate(3.0); }
    /// ```
    pub fn rate(self, scale: f32) -> Self {
        self.edit(|burst| burst.rate = scale)
    }

    /// How long the soft dot of an effect with no file shows, a quarter of a second unless set. The
    /// `life` of an effect with a file says it for its particles.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn mark(burst: thrum::BurstDraw3d) { burst.lasting(seconds(0.5)); }
    /// ```
    pub fn lasting(self, time: Seconds) -> Self {
        self.edit(|burst| burst.lasting = time.num().float())
    }
}

/// A stream of particles asked for in this picture of a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn steam(mut draw: Draw3d, throttle: Res<Throttle>) {
///     draw.emit(EffectAsset::new("effects/steam"), [0.0, 1.0, 0.0]).rate(throttle.0.f32());
/// }
/// #[derive(Resource, Default)] struct Throttle(Num);
/// ```
pub struct EmitDraw3d<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the stream is asked for already, and each call only refines it"
)]
impl EmitDraw3d<'_> {
    fn edit(self, change: impl FnOnce(&mut Emit3d)) -> Self {
        change(&mut drawings(self.looks).emits[self.index]);
        self
    }

    /// Send them this way.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn up(stream: thrum::EmitDraw3d) { stream.toward(Vec3::UP); }
    /// ```
    pub fn toward(self, direction: impl Into<[f32; 3]>) -> Self {
        self.edit(|emit| emit.toward = Some(direction.into()))
    }

    /// Let air that moves so many metres a second carry them, as far as the effect's `drag` holds
    /// them to it.
    ///
    /// ```
    /// fn windy(stream: thrum::EmitDraw3d) { stream.drift([1.0, 0.0, 0.2]); }
    /// ```
    pub fn drift(self, wind: impl Into<[f32; 3]>) -> Self {
        self.edit(|emit| emit.drift = finite(wind.into()))
    }

    /// Multiply the effect's colours.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn soot(stream: thrum::EmitDraw3d) { stream.color(Color::rgb(0.1, 0.1, 0.1)); }
    /// ```
    pub fn color(self, color: Color) -> Self {
        self.edit(|emit| emit.color = color)
    }

    /// Multiply the size of its particles.
    ///
    /// ```
    /// fn thin(stream: thrum::EmitDraw3d) { stream.scale(0.4); }
    /// ```
    pub fn scale(self, scale: f32) -> Self {
        self.edit(|emit| emit.scale = scale)
    }

    /// Multiply the effect's `rate` in this picture.
    ///
    /// ```
    /// fn idling(stream: thrum::EmitDraw3d) { stream.rate(0.2); }
    /// ```
    pub fn rate(self, scale: f32) -> Self {
        self.edit(|emit| emit.rate = scale)
    }

    /// Tell apart streams asked from one line of code. One on an entity's spot needs none.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn vents(mut draw: Draw3d) {
    ///     for (key, x) in [(0, -2.0), (1, 2.0)] {
    ///         draw.emit(EffectAsset::new("effects/steam"), [x, 0.0, 0.0]).key(key);
    ///     }
    /// }
    /// ```
    pub fn key(self, key: u64) -> Self {
        self.edit(|emit| emit.key = key)
    }
}

/// A light just drawn in a 3D scene.
///
/// ```
/// use thrum::prelude::*;
/// fn torch(mut draw: Draw3d, hand: Entity) {
///     draw.light(Light3d::cone(Color::WHITE, 20, Angle::degrees(35)), Spot3d::on(hand, [0.0; 3]));
/// }
/// ```
pub struct LightDraw3d<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the light is drawn already, and each call only refines it"
)]
impl LightDraw3d<'_> {
    fn edit(self, change: impl FnOnce(&mut DrawnLight3d)) -> Self {
        change(&mut drawings(self.looks).lights[self.index]);
        self
    }

    /// The way a [`Light3d::cone`] shines: ahead of an entity and up from a plain place unless set.
    ///
    /// ```
    /// fn down(light: thrum::LightDraw3d) { light.toward([0.0, -1.0, 0.0]); }
    /// ```
    pub fn toward(self, direction: impl Into<[f32; 3]>) -> Self {
        self.edit(|light| light.toward = Some(direction.into()))
    }

    /// Keep it for this long on the screen's clock. It shows in at least one picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn flash(light: thrum::LightDraw3d) { light.lasting(seconds(0.05)); }
    /// ```
    pub fn lasting(self, time: Seconds) -> Self {
        self.edit(|light| light.lasting.time = Some(length(time)))
    }
}
