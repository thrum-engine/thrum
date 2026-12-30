//! A named camera mounted to a world entity.
use crate::{Num, Seconds, Vec3};
#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
use {crate::Entity, glam::Vec3 as Point};

/// A camera in the world. The entity's transform places and turns it.
/// Publish its column with [`Game::component`](crate::Game::component) when
/// no rule reads the camera. A screen uses [`Material::monitor`](crate::Material::monitor).
///
/// ```
/// use thrum::prelude::*;
/// const GATE: ViewName = ViewName::new("gate");
/// fn guard_room(mut entities: Entities) {
///     let camera = View3d::new(GATE).toward(vec3(0, -4, -10)).fov(70).every(seconds(0.1));
///     entities.spawn((Transform3d::at(0, 4, -20), camera));
///     let screen = Model::cuboid(0.8, 0.45, 0.03).material(Material::monitor(GATE).glow(0.4));
///     entities.spawn((Transform3d::at(2, 1.4, 0), screen));
/// }
/// let _game = Game::new("Guard room").component::<View3d>().scene(|scene: &mut Scene| {
///     scene.camera(Camera3d::default());
///     scene.on_enter(guard_room);
/// });
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::View3d", "frame::camera3d")]
pub struct View3d {
    name: crate::ViewName,
    direction: Vec3,
    degrees: Num,
    extent: [u16; 2],
    interval: Seconds,
    flip: bool,
}

impl View3d {
    /// A 512 by 288 camera pointing forward, updated at most 30 times a second.
    ///
    /// ```
    /// let _camera = thrum::View3d::new(thrum::ViewName::new("stairs"));
    /// ```
    #[must_use]
    pub fn new(name: crate::ViewName) -> Self {
        Self {
            name,
            direction: -Vec3::Z,
            degrees: Num::from(60),
            extent: [512, 288],
            interval: Seconds::lit(1.0 / 30.0),
            flip: false,
        }
    }

    /// Set the local direction. Zero leaves the current direction alone.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _rear = View3d::new(ViewName::new("behind")).toward(Vec3::Z);
    /// ```
    #[must_use]
    pub fn toward(mut self, direction: Vec3) -> Self {
        if direction != Vec3::ZERO {
            self.direction = direction;
        }
        self
    }

    /// Set the vertical field of view, in degrees from one to 175.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _scope = View3d::new(ViewName::new("scope")).fov(20);
    /// ```
    #[must_use]
    pub fn fov(mut self, degrees: impl Into<Num>) -> Self {
        self.degrees = degrees.into().clamp(1, 175);
        self
    }

    /// Choose a resolution in pixels, up to 512 on each axis.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _gate = View3d::new(ViewName::new("gate")).size(256,144);
    /// ```
    #[must_use]
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.extent = [width, height].map(|v| u16::try_from(v).unwrap_or(512).clamp(1, 512));
        self
    }

    /// Limit updates to one per interval. Zero requests each visible picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _live = View3d::new(ViewName::new("door")).every(Seconds::ZERO);
    /// ```
    #[must_use]
    pub const fn every(mut self, interval: Seconds) -> Self {
        self.interval = interval;
        self
    }

    /// Reverse left and right when showing this view.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _back = View3d::new(ViewName::new("rear")).mirrored();
    /// ```
    #[must_use]
    pub const fn mirrored(mut self) -> Self {
        self.flip = true;
        self
    }
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl View3d {
    pub(crate) fn channel(self) -> crate::ViewName {
        self.name
    }

    /// Apply a dressed pose once, after choosing the viewer who owns the mount.
    pub(crate) fn mount(
        self,
        entity: Entity,
        seat: u8,
        eye: [f32; 3],
        turn: crate::Rot3,
    ) -> thrum_render::monitor::Monitor {
        let forward = Point::from_array(turn.rotate(self.direction.normalized_or_zero()).f32())
            .normalize_or_zero();
        let mut up = Point::from_array(turn.rotate(Vec3::Y).f32());
        if forward.dot(up).abs() > 0.999 {
            up = Point::from_array(turn.forward().f32());
        }
        thrum_render::monitor::Monitor {
            camera: entity.0,
            seat,
            eye,
            forward: forward.to_array(),
            up: up.to_array(),
            fov: self.degrees.float().to_radians(),
            extent: self.extent.map(u32::from),
            interval: self.interval.duration(),
            visible: false,
            mirrored: self.flip,
        }
    }
}
