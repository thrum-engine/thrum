//! The quality controls of the parts of a prepared scene that keep settings of their own.

use super::{
    PreparedSynthetic,
    raytrace::{ambient::Ambient, soft::SoftSun},
};
use crate::resources::quality::{QualityError, QualityKnob, QualitySettings};

impl PreparedSynthetic {
    pub(crate) fn lamp_quality(&self) -> &[QualityKnob] {
        self.lamp_shadows
            .as_ref()
            .map_or(&[], |lamps| lamps.settings.knobs())
    }

    pub(crate) fn probe_quality(&self) -> &[QualityKnob] {
        self.probe_volume
            .as_ref()
            .map_or(&[], |probes| probes.settings.knobs())
    }

    pub(crate) fn reflection_quality(&self) -> &[QualityKnob] {
        self.mounted
            .screen_reflection
            .as_ref()
            .map_or(&[], |reflection| reflection.settings.knobs())
    }

    pub(crate) fn hit_radiance_quality(&self) -> &[QualityKnob] {
        self.hit_radiance
            .as_ref()
            .map_or(&[], |hits| hits.settings.knobs())
    }

    /// The settings of those four. A change of one of them resets no history.
    fn part_settings(&mut self) -> impl Iterator<Item = &mut QualitySettings> {
        [
            self.lamp_shadows.as_mut().map(|lamps| &mut lamps.settings),
            (self.probe_volume.as_mut()).map(|probes| &mut probes.settings),
            (self.mounted.screen_reflection.as_mut()).map(|reflection| &mut reflection.settings),
            self.hit_radiance.as_mut().map(|hits| &mut hits.settings),
        ]
        .into_iter()
        .flatten()
    }

    /// Stage a value for the control of this name, if one of those parts has it.
    pub(crate) fn set_part_quality(
        &mut self,
        name: &str,
        value: u32,
    ) -> Option<Result<(), QualityError>> {
        self.part_settings()
            .find_map(|settings| settings.set_if_known(name, value))
    }

    pub(crate) fn commit_part_qualities(&mut self) {
        for settings in self.part_settings() {
            settings.commit();
        }
    }

    /// Runtime controls for the prepared Sun penumbra.
    #[must_use]
    pub fn sun_penumbra_quality(&self) -> &[QualityKnob] {
        self.mounted.soft_sun.as_ref().map_or(&[], SoftSun::quality)
    }

    pub(crate) fn set_sun_penumbra_quality(
        &mut self,
        name: &str,
        value: u32,
    ) -> Option<Result<(), QualityError>> {
        self.mounted.soft_sun.as_mut()?.set_quality(name, value)
    }

    pub(crate) fn commit_sun_penumbra_quality(&mut self) {
        if let Some(soft) = self.mounted.soft_sun.as_mut() {
            soft.commit_settings();
        }
    }

    /// Update the runtime penumbra control outside a frame host.
    ///
    /// # Errors
    /// Returns an error if soft Sun visibility was not prepared.
    #[cfg(feature = "creation-counters")]
    pub fn set_sun_penumbra_for_probe(&mut self, enabled: bool) -> Result<(), QualityError> {
        self.set_sun_penumbra_quality(SoftSun::PENUMBRA, u32::from(enabled))
            .ok_or(QualityError::NoContribution)??;
        self.commit_sun_penumbra_quality();
        Ok(())
    }

    /// Runtime controls for the prepared ambient visibility effect.
    pub fn ambient_occlusion_quality(&self) -> &[QualityKnob] {
        if let Some(screen) = &self.mounted.screen_occlusion {
            return screen.quality();
        }
        self.mounted.ambient.as_ref().map_or(&[], Ambient::quality)
    }

    pub(crate) fn set_ambient_quality(
        &mut self,
        name: &str,
        value: u32,
    ) -> Option<Result<(), QualityError>> {
        if let Some(screen) = &mut self.mounted.screen_occlusion {
            return screen.set_quality(name, value);
        }
        self.mounted.ambient.as_mut()?.set_quality(name, value)
    }

    pub(crate) fn commit_ambient_quality(&mut self) {
        if let Some(screen) = &mut self.mounted.screen_occlusion {
            screen.commit_settings();
        }
        if let Some(ambient) = &mut self.mounted.ambient {
            ambient.commit_settings();
        }
    }

    /// Apply the runtime ambient extent control to a standalone renderer.
    /// # Errors
    /// Refuses an unprepared effect or extent outside 0 (off), 1 (half), 2 (full).
    #[cfg(feature = "creation-counters")]
    pub fn set_ambient_extent_for_probe(&mut self, extent: u32) -> Result<(), QualityError> {
        self.set_ambient_quality(Ambient::EXTENT, extent)
            .ok_or(QualityError::NoContribution)??;
        self.commit_ambient_quality();
        Ok(())
    }
}
