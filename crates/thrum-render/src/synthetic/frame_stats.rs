//! Choose the scene passes this submission records. The timing report only retains values.

use super::{OffscreenTarget, PreparedSynthetic};
use crate::{
    features::frame_timing::{AerialPass, SceneTimingLayout, Shadows},
    pass_key::PassKey,
};
use std::sync::Arc;

impl OffscreenTarget {
    pub(crate) fn timing_layout(
        &self,
        layout: SceneTimingLayout,
        readback: bool,
    ) -> SceneTimingLayout {
        layout.for_plan(self.graph(readback).plan(), self.draw_stars)
    }

    pub(crate) fn timing_metadata_capacity(&self) -> usize {
        self.graph(false)
            .plan()
            .pass_order
            .len()
            .max(self.graph(true).plan().pass_order.len())
            .max(self.effects.names().len())
    }

    pub(crate) fn skippable_pass_names(
        &self,
        readback: bool,
    ) -> impl Iterator<Item = Arc<str>> + '_ {
        self.effects.names().iter().cloned().chain(
            self.graph(readback)
                .plan()
                .pass_bindings()
                .filter(|(_, pass)| {
                    matches!(
                        pass.key,
                        Some(
                            PassKey::Atmosphere(_) | PassKey::LampCasters | PassKey::ProbeVolume(_)
                        )
                    )
                })
                .map(|(_, pass)| Arc::clone(&pass.name)),
        )
    }
    pub(crate) fn untimed_pass_names(
        &self,
        readback: bool,
        presented: bool,
    ) -> impl Iterator<Item = Arc<str>> + '_ {
        let plan = self.graph(readback).plan();
        let executed = if presented {
            usize::MAX
        } else {
            plan.pre_acquire_passes.unwrap_or(usize::MAX)
        };
        plan.pass_bindings()
            .take(executed)
            .filter(|(_, pass)| {
                matches!(
                    pass.kind,
                    Some(
                        crate::graph::PassKind::Copy
                            | crate::graph::PassKind::Native
                            | crate::graph::PassKind::AccelerationBuild
                    )
                )
            })
            .map(|(_, pass)| Arc::clone(&pass.name))
    }
}

impl PreparedSynthetic {
    pub(crate) fn timing_layout(&self) -> SceneTimingLayout {
        let shadows = match (self.shadowed(), self.caster_culling.is_some()) {
            (false, _) => Shadows::Off,
            (true, false) => Shadows::Unculled,
            (true, true) => Shadows::Culled,
        };
        let aerial = match &self.mounted.atmosphere {
            Some(air) if air.view_volume.is_some() => AerialPass::ViewVolume,
            Some(air) if air.has_overlay() => AerialPass::ChartBeforeOverlay,
            _ => AerialPass::Chart,
        };
        SceneTimingLayout::new(
            shadows,
            self.shadow_cascade_count(),
            self.shadow_outline_count(),
            self.gpu_clustered(),
            self.active_instance_count() != 0,
            aerial,
            self.camera_culling(),
        )
    }
}
