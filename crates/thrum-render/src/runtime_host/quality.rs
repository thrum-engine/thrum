//! Map renderer settings and atmosphere observations to the scheduler's
//! quality policy. A 2D world has no 3D effect controls or pending charts.

use super::renderer::PreparedRenderer;
use crate::{
    governor::GivesWay,
    resources::quality::{QualityError, QualityKnob},
    runtime::GovernorFrame,
    synthetic::PreparedSynthetic,
};

impl PreparedRenderer {
    pub(crate) fn supports_render_scale(&self) -> bool {
        self.three_d()
            .is_some_and(PreparedSynthetic::supports_render_scale)
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn ray_history_valid_for_probe(&self) -> (bool, bool, bool) {
        self.three_d().map_or(
            (false, false, false),
            PreparedSynthetic::ray_history_valid_for_probe,
        )
    }

    pub(crate) fn quality_by_part(&self) -> impl Iterator<Item = (GivesWay, QualityKnob)> {
        self.three_d().into_iter().flat_map(|scene| {
            [
                (GivesWay::LampShadows, scene.lamp_quality()),
                (GivesWay::BouncedLight, scene.probe_quality()),
                (GivesWay::Contact, scene.sun_penumbra_quality()),
                (GivesWay::Contact, scene.ambient_occlusion_quality()),
                (GivesWay::Reflections, scene.reflection_quality()),
                (GivesWay::Reflections, scene.hit_radiance_quality()),
                (GivesWay::Air, scene.atmosphere_quality()),
            ]
            .into_iter()
            .flat_map(|(part, knobs)| knobs.iter().map(move |knob| (part, knob.clone())))
        })
    }

    pub(crate) fn stage_quality_knob(
        &mut self,
        name: &str,
        value: u32,
        governed: bool,
    ) -> Option<Result<(), QualityError>> {
        if let Some(scene) = self.three_d_mut()
            && let Some(result) = scene
                .set_part_quality(name, value)
                .or_else(|| scene.set_sun_penumbra_quality(name, value))
                .or_else(|| scene.set_ambient_quality(name, value))
        {
            return Some(result);
        }
        // The governor owns the refresh intervals. Other atmosphere controls stand without it.
        if let Some(scene) = self.three_d_mut()
            && (governed
                || scene
                    .atmosphere_quality()
                    .iter()
                    .any(|knob| knob.name == name && knob.governor_steps.is_none()))
            && let Some(result) = scene.set_atmosphere_quality(name, value)
        {
            return Some(result);
        }
        None
    }

    pub(crate) fn annotate_quality(&self, frame: &mut GovernorFrame) {
        if let Some(scene) = self.three_d() {
            frame.aerial_age = scene.aerial_age();
            frame.chart_update = scene.pending_chart_update();
            self.refresh_chart(frame);
        }
    }

    /// The chart may have changed during encoding. Keep age and update intent
    /// sampled before the first pass, and refresh only the recorded values.
    pub(crate) fn refresh_chart(&self, frame: &mut GovernorFrame) {
        let scene = self.three_d();
        frame.chart_position = scene.and_then(PreparedSynthetic::pending_chart_position);
        frame.chart_change = scene.and_then(PreparedSynthetic::pending_chart_change);
    }

    pub(crate) fn commit_quality(&mut self) {
        if let Some(scene) = self.three_d_mut() {
            scene.commit_part_qualities();
            scene.commit_atmosphere_quality();
            scene.commit_sun_penumbra_quality();
            scene.commit_ambient_quality();
        }
    }
}
