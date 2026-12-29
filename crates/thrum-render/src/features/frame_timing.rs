//! Renderer-owned interpretation of the bounded scene timestamp layout.

use crate::capabilities::culling::CullMode;
use crate::features::shadow::layers::cascade_layers;
use crate::graph::CompiledGraph;
use crate::pass_key::{AtmosphereStage, PassKey};
use crate::timing::TimingCategory;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) struct SceneTimingLayout {
    shadows: Shadows,
    cascades: u32,
    outlines: u32,
    clusters: bool,
    transforms: bool,
    sdr_tone: Option<PassKey>,
    aerial: AerialPass,
    star_pass: Option<&'static str>,
    /// Bit `index` of [`CULLING_PASSES`] is set for each camera culling pass
    /// the frame records exactly once. Frustum: one `camera visibility`
    /// compute pass, timed even when the active prefix is empty. Occlusion:
    /// the prepass list, the depth prepass, the pyramid and the final cull.
    culling: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AerialPass {
    Chart,
    ChartBeforeOverlay,
    ViewVolume,
}

/// Which Sun shadow passes a frame records.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shadows {
    Off,
    /// Every admitted caster in every Sun pass.
    Unculled,
    /// The Sun caster cull runs first: timed once and counted in the near
    /// shadow bucket.
    Culled,
}

/// The camera culling passes `mode` records.
const fn culling_passes(mode: CullMode) -> u8 {
    match mode {
        CullMode::Direct => 0,
        CullMode::Frustum => 0b00001,
        CullMode::Occlusion => 0b11110,
    }
}

impl SceneTimingLayout {
    pub(crate) fn new(
        shadows: Shadows,
        cascades: u32,
        outlines: u32,
        clusters: bool,
        transforms: bool,
        aerial: AerialPass,
        culling: CullMode,
    ) -> Self {
        Self {
            shadows,
            cascades,
            outlines,
            clusters,
            transforms,
            sdr_tone: Some(PassKey::Display),
            aerial,
            star_pass: None,
            culling: culling_passes(culling),
        }
    }

    pub(crate) fn for_plan(mut self, plan: &CompiledGraph, stars: bool) -> Self {
        self.star_pass = stars.then_some(PassKey::Stars.constant_name());
        self.sdr_tone = plan
            .pass_bindings()
            .find_map(|(_, pass)| pass.key.filter(|&key| key == PassKey::Display));
        self
    }
}

/// Every camera culling pass name, in any layout.
pub(crate) const CULLING_PASSES: [&str; 5] = [
    crate::visibility::PASS,
    crate::visibility::PREPASS_LIST_PASS,
    PassKey::DepthPrepass.constant_name(),
    crate::visibility::PYRAMID_PASS,
    crate::visibility::FINAL_PASS,
];

/// Match a collected scene batch against the frame's layout. `cleared` lists the
/// Sun shadow passes that drew nothing in this frame and hold no timestamp pair, in
/// recording order; each must stand in for the Sun pass the layout expects at
/// its position, so a missing, duplicated or misplaced pass refuses the batch.
pub(crate) fn validate_pass_timings(
    passes: &[crate::timing::PassTiming],
    cleared: &[Arc<str>],
    presented: bool,
    layout: SceneTimingLayout,
) -> Option<(Option<f64>, Option<f64>)> {
    // The fixed scene sequence, in recording order.
    const REST: [PassKey; 6] = [
        PassKey::HorizonHeights,
        PassKey::Cluster,
        PassKey::Exposure,
        PassKey::Opaque,
        PassKey::History,
        PassKey::Display,
    ];
    let cascades = cascade_layers(layout.cascades, layout.outlines);
    let mut names = cascades
        .clone()
        .map(PassKey::sun_cascade)
        .chain(REST.into_iter().filter(|&key| match key {
            PassKey::HorizonHeights => layout.shadows != Shadows::Off,
            PassKey::Cluster => layout.clusters,
            PassKey::History => layout.transforms,
            PassKey::Display => layout.sdr_tone == Some(key),
            _ => true,
        }))
        .map(PassKey::constant_name)
        .enumerate();
    // The Sun cascades, their outlines and the horizon height layer lead the
    // sequence; only these may run as clears without a pair.
    let sun_passes = cascades.count() + usize::from(layout.shadows != Shadows::Off);
    // Nor do the air's shadow heights change where the map they are read out of did not.
    let is_air = |pass: &Arc<str>| pass.as_ref() == PassKey::AirShadow.constant_name();
    let air_shadow_idle = cleared.iter().any(is_air);
    if air_shadow_idle && layout.shadows == Shadows::Off {
        return None;
    }
    let mut cleared = cleared.iter().filter(|pass| !is_air(pass)).peekable();
    // The caster cull has nothing to list where every Sun map holds what it should.
    let caster_cull_idle = cleared
        .next_if(|pass| pass.as_ref() == crate::visibility::casters::PASS)
        .is_some();
    // `Some(None)` once every expected pass is matched; `None` when a cleared
    // pass is left without an expected Sun pass to replace.
    let mut next_expected = move || {
        for (index, name) in names.by_ref() {
            if index < sun_passes && cleared.next_if(|pass| pass.as_ref() == name).is_some() {
                continue;
            }
            return Some(Some(name));
        }
        cleared.peek().is_none().then_some(None)
    };
    // A scene contribution adds one timed compute pass that the graph may order anywhere before
    // forward; it is reported on its own and the fixed scene sequence is matched without it.
    // The Sun air shadow heights pass, present with shadows under atmosphere lighting, is likewise
    // matched by name and shares the far shadow bucket with the horizon height map.
    // Camera culling passes are opaque-phase work around forward's indirect draws: matched by
    // name, each required exactly once when the slot layout uses them, and counted in forward.
    let culling = layout.culling;
    let expects_volume = layout.aerial == AerialPass::ViewVolume;
    let mut contribution = None;
    let mut air_shadow = air_shadow_idle.then_some(0.0);
    let mut view_volume = false;
    let mut culled = 0_u8;
    let mut stars = None;
    let mut caster_cull = None;
    let mut stage_order = AtmosphereStage::ORDER;
    if layout.aerial == AerialPass::ChartBeforeOverlay {
        // The overlay is traced after the clear charts. Diffuse and reflection
        // wait for it, while the earlier aerial chart still contains clear air.
        let index = |stage| {
            stage_order
                .iter()
                .position(|&entry| entry == stage)
                .expect("atmosphere stage")
        };
        let aerial = index(AtmosphereStage::Aerial);
        let overlay = index(AtmosphereStage::OverlayLighting);
        stage_order[overlay..=aerial].rotate_right(1);
    }
    let mut stages = Some(stage_order.into_iter());
    let mut surface = None;
    for pass in passes {
        if pass.category == TimingCategory::Temporal
            || pass.name.as_ref() == crate::sprite::interface::PASS
        {
            continue;
        }
        if matches!(
            pass.category,
            TimingCategory::Effects | TimingCategory::SecondaryViews
        ) {
            // These are prepared contribution passes. Keep their original names in
            // SceneGpuTimings below; they do not belong to the fixed scene sequence.
        } else if pass.name.as_ref() == PassKey::AirShadow.constant_name() {
            if air_shadow.is_some() || layout.shadows == Shadows::Off || expects_volume {
                return None;
            }
            air_shadow = Some(pass.nanoseconds);
        } else if expects_volume && pass.name.as_ref() == AtmosphereStage::Aerial.name() {
            // The joint volume reads the Sun cascades, so its aerial work is
            // recorded after them instead of among the prefix charts.
            if view_volume {
                return None;
            }
            view_volume = true;
        } else if pass.name.as_ref() == PassKey::Stars.constant_name() {
            if stars.is_some() || layout.star_pass != Some(pass.name.as_ref()) {
                return None;
            }
            stars = Some(pass.nanoseconds);
        } else if let Some(index) = CULLING_PASSES
            .iter()
            .position(|&name| name == pass.name.as_ref())
        {
            let bit = 1 << index;
            if culling & bit == 0 || culled & bit != 0 {
                return None;
            }
            culled |= bit;
        } else if pass.name.as_ref() == crate::visibility::casters::PASS {
            if caster_cull.is_some() || layout.shadows != Shadows::Culled {
                return None;
            }
            caster_cull = Some(pass.nanoseconds);
        } else if pass.name.as_ref() == PassKey::ContributionCompute.constant_name() {
            if contribution.is_some() {
                return None;
            }
            contribution = Some(pass.nanoseconds);
        } else {
            if let Some(stages) = &mut stages
                && stages.any(|stage| stage.name() == pass.name.as_ref())
            {
                continue;
            }
            stages = None;
            match next_expected() {
                Some(Some(expected)) if expected == pass.name.as_ref() => {}
                Some(None)
                    if presented
                        && surface.is_none()
                        && pass.category == TimingCategory::Surface =>
                {
                    surface = Some(pass.nanoseconds);
                }
                _ => return None,
            }
        }
    }
    if culled != culling
        || expects_volume != view_volume
        || (layout.star_pass.is_some() && stars.is_none())
        || (layout.shadows == Shadows::Culled) != (caster_cull.is_some() != caster_cull_idle)
    {
        return None;
    }
    // Every expected pass ran, and every cleared pass replaced one of them.
    (next_expected() == Some(None) && surface.is_some() == presented)
        .then_some((surface, contribution))
}

#[cfg(test)]
pub(crate) mod tests;
