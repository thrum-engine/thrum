//! What a contribution tells the Sun's maps about its casters, and what it draws them with.

use crate::features::{
    shadow::{SceneShadowSurface, SecondaryShadowCascade, sun::SunLayerKey},
    surface::SceneSurface,
};

/// One `T` for each way a scene asks for its casters' depth, such as the pipeline that draws them.
/// They differ in depth format and in what becomes of a caster outside the range of the map.
pub struct CasterTargets<T> {
    sun: Option<T>,
    /// Only where the near view under water needs another than the Sun's other maps.
    submerged: Option<T>,
    lamp: Option<T>,
}

impl<T> Default for CasterTargets<T> {
    /// None, for a contribution that casts nothing.
    fn default() -> Self {
        Self {
            sun: None,
            submerged: None,
            lamp: None,
        }
    }
}

impl<T> CasterTargets<T> {
    /// Make what draws casters into every map the scene has, the faces round its lamps included.
    pub fn new(
        surface: &SceneSurface<'_>,
        mut make: impl FnMut(&SceneShadowSurface<'_>) -> T,
    ) -> Self {
        Self {
            lamp: surface.lamp_shadow.as_ref().map(&mut make),
            ..Self::without_lamps(surface, make)
        }
    }

    /// The same for casters that let the light of lamps through.
    pub fn without_lamps(
        surface: &SceneSurface<'_>,
        mut make: impl FnMut(&SceneShadowSurface<'_>) -> T,
    ) -> Self {
        Self {
            sun: surface.shadow.as_ref().map(&mut make),
            submerged: surface.submerged_shadow.as_ref().map(&mut make),
            lamp: None,
        }
    }

    /// The one for a pass, or the Sun's where a contribution is asked for all of its casters at
    /// once.
    #[must_use]
    pub fn get(&self, pass: Option<&SecondaryShadowCascade>) -> Option<&T> {
        match pass {
            Some(pass) if pass.round_a_lamp() => self.lamp.as_ref(),
            Some(pass) if pass.key == SunLayerKey::Refracted => {
                self.submerged.as_ref().or(self.sun.as_ref())
            }
            _ => self.sun.as_ref(),
        }
    }

    /// Whether the scene draws any casters.
    #[must_use]
    pub fn any(&self) -> bool {
        self.iter().next().is_some()
    }

    /// Every one the scene has.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.sun.iter().chain(&self.submerged).chain(&self.lamp)
    }

    /// Every one the scene has, to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let Self {
            sun,
            submerged,
            lamp,
        } = self;
        sun.iter_mut().chain(submerged).chain(lamp)
    }
}
