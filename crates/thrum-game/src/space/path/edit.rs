//! A rule borrows the path edit along with the writable transform.
//! Stored transforms carry no path bookkeeping.
use super::Edits;
#[cfg(not(thrum_flat))]
use crate::Vec3;
use crate::{Transform2d, Transform3d, Vec2};

impl crate::data::WritableComponent for Transform2d {
    const BUFFERED: bool = true;
    type Edit = Moving2d;
}

impl crate::data::WritableComponent for Transform3d {
    const BUFFERED: bool = true;
    #[cfg(not(thrum_flat))]
    type Edit = Moving3d;
    #[cfg(thrum_flat)]
    type Edit = Self;
}

/// A mutable 2D transform and its movement through this tick. A rule
/// gets one from `Query<&mut Transform2d>` or `Single<&mut Transform2d>`.
/// A character control or helper can take it directly.
///
/// ```
/// use thrum::prelude::*;
/// fn return_home(at: &mut Moving2d) { at.teleport(Vec2::ZERO); }
/// fn home(mut players: Query<&mut Transform2d>) {
///     for at in &mut players { return_home(at); }
/// }
/// ```
pub struct Moving2d {
    pub(crate) value: Transform2d,
    pub(crate) edits: Edits<Vec2>,
}

impl std::ops::Deref for Moving2d {
    type Target = Transform2d;
    fn deref(&self) -> &Self::Target {
        &self.value
    }
}
impl std::ops::DerefMut for Moving2d {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

impl Moving2d {
    /// Copy the current transform without its movement record.
    /// ```
    /// use thrum::prelude::*;
    /// fn remember(at: &Moving2d) -> Transform2d { at.pose() }
    /// ```
    #[must_use]
    pub const fn pose(&self) -> Transform2d {
        self.value
    }

    /// Set all fields at once. Like assigning `position`, this straightens
    /// a path if its endpoint changes. A teleport still cuts the path.
    /// ```
    /// use thrum::prelude::*;
    /// fn place(at: &mut Moving2d) { at.replace(Transform2d::at(5, 6)); }
    /// ```
    pub const fn replace(&mut self, pose: Transform2d) {
        self.value = pose;
    }

    /// Move immediately to a different point. The next picture shows
    /// the entity there without gliding over the way between.
    /// ```
    /// use thrum::prelude::*;
    /// fn portal(at: &mut Moving2d) { at.teleport(vec2(3, 4)); }
    /// ```
    pub fn teleport(&mut self, point: Vec2) {
        self.edits.teleport(&mut self.value, point);
    }

    /// Stand at a move's endpoint and keep its timed path through this tick.
    /// ```
    /// use thrum::prelude::*;
    /// fn step(at: &mut Moving2d, moved: &thrum::Moved2d) { at.follow(moved); }
    /// ```
    pub fn follow(&mut self, moved: &crate::Moved2d) {
        self.edits
            .follow(&mut self.value, &moved.path, moved.position);
    }
}

/// A mutable 3D transform and its movement through this tick. A rule
/// gets one from `Query<&mut Transform3d>` or `Single<&mut Transform3d>`.
/// A character control or helper can take it directly.
///
/// ```
/// use thrum::prelude::*;
/// fn return_home(at: &mut Moving3d) { at.teleport(Vec3::ZERO); }
/// fn home(mut players: Query<&mut Transform3d>) {
///     for at in &mut players { return_home(at); }
/// }
/// ```
#[cfg(not(thrum_flat))]
pub struct Moving3d {
    pub(crate) value: Transform3d,
    pub(crate) edits: Edits<Vec3>,
}

#[cfg(not(thrum_flat))]
impl std::ops::Deref for Moving3d {
    type Target = Transform3d;
    fn deref(&self) -> &Self::Target {
        &self.value
    }
}
#[cfg(not(thrum_flat))]
impl std::ops::DerefMut for Moving3d {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

#[cfg(not(thrum_flat))]
impl Moving3d {
    /// Copy the current transform without its movement record.
    /// ```
    /// use thrum::prelude::*;
    /// fn remember(at: &Moving3d) -> Transform3d { at.pose() }
    /// ```
    #[must_use]
    pub const fn pose(&self) -> Transform3d {
        self.value
    }

    /// Set all fields at once. Like assigning `position`, this straightens
    /// a path if its endpoint changes. A teleport still cuts the path.
    /// ```
    /// use thrum::prelude::*;
    /// fn place(at: &mut Moving3d) { at.replace(Transform3d::at(5, 6, 7)); }
    /// ```
    pub const fn replace(&mut self, pose: Transform3d) {
        self.value = pose;
    }

    /// Move immediately to a different point. The next picture shows
    /// the entity there without gliding over the way between.
    /// ```
    /// use thrum::prelude::*;
    /// fn portal(at: &mut Moving3d) { at.teleport(vec3(3, 4, 5)); }
    /// ```
    pub fn teleport(&mut self, point: Vec3) {
        self.edits.teleport(&mut self.value, point);
    }

    /// Stand at a move's endpoint and keep its timed path through this tick.
    /// ```
    /// use thrum::prelude::*;
    /// fn step(at: &mut Moving3d, moved: &thrum::Moved3d) { at.follow(moved); }
    /// ```
    pub fn follow(&mut self, moved: &crate::Moved3d) {
        self.edits
            .follow(&mut self.value, moved.path(), moved.position);
    }
}
