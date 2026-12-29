//! Apply a selected look to the scene and each of its views.

use super::{SyntheticScene, SyntheticView};
use crate::{
    capabilities::CameraChainSelection, error::RenderError, look::Look,
    render_config::Reconstruction,
};

impl Look {
    /// Ask `scene` for this look's features before it is prepared, once its local lights are in
    /// place.
    ///
    /// # Errors
    /// Refuses camera effects whose stage the look does not name.
    pub fn request(&self, scene: &mut SyntheticScene) -> Result<(), RenderError> {
        CameraChainSelection::resolve(self.camera_chain).validate_effects(self.camera_effects)?;
        scene.ambient_occlusion = self.ambient_occlusion;
        scene.global_illumination = self.global_illumination;
        scene.reflections = self.reflections;
        // A scene with no local light has nothing to shade.
        scene.lamp_shadows = self.lamp_shadows && !scene.local_lights.is_empty();
        scene.camera_chain = self.camera_chain;
        scene.view = scene.view.with_camera_effects(self.camera_effects)?;
        Ok(())
    }

    /// Give a frame's view this look's display curve, camera effects and sample position. Set the
    /// view's exposure first: the look also says how its meter reads.
    /// `reconstruction` is what [`Sampling::reconstruction`](crate::look::Sampling::reconstruction) chose when the scene was prepared.
    ///
    /// # Errors
    /// Refuses camera effects outside their range.
    pub fn dress(
        &self,
        view: &SyntheticView,
        reconstruction: Reconstruction,
        extent: [u32; 2],
    ) -> Result<SyntheticView, RenderError> {
        let view = view
            .with_sdr_tone_map(self.tone_map)
            .with_sun_facing_meter(self.meters_sun_facing)
            .with_camera_effects(self.camera_effects)?;
        Ok(match reconstruction {
            Reconstruction::MetalFx => view
                .with_temporal_inputs(true)
                .with_metalfx()
                .with_jitter_sequence(0, extent),
            Reconstruction::Taau => view
                .with_temporal_inputs(true)
                .with_reconstruction(true)
                .with_jitter_sequence(0, extent),
            Reconstruction::Off | Reconstruction::Reference => view,
        })
    }
}
