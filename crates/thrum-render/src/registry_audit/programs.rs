//! Expand production program variants for renderer-wide ABI and stage checks.

use crate::{
    capabilities::{LampShadowMethod, SunShadowMethod},
    features::programs::{self, Shader, light_variants},
    lighting::programs as sky,
    render_config::{AtmosphereVariant, CloudVariant, SceneVariant, SunShadows},
    shaders::{display, flat_programs},
};
use std::borrow::Cow;

/// Composed renderer WGSL for ABI reflection tooling.
#[doc(hidden)]
pub fn composed_sources() -> Vec<(&'static str, Cow<'static, str>)> {
    let composed = recipes().into_iter();
    composed.map(|(name, recipe)| (name, recipe())).collect()
}

/// The first of [`composed_sources`] with this name, and none of the others.
///
/// # Panics
/// Fails when no source has the name.
#[doc(hidden)]
pub fn composed_source(wanted: &str) -> Cow<'static, str> {
    let found = recipes().into_iter().find(|(name, _)| *name == wanted);
    found.expect("a composed source of that name").1()
}

type Recipe = Box<dyn FnOnce() -> Cow<'static, str>>;

fn recipes() -> Vec<(&'static str, Recipe)> {
    fn of(shader: Shader) -> Recipe {
        Box::new(move || shader.source())
    }
    fn light(shader: sky::Shader) -> Recipe {
        Box::new(move || shader.source())
    }
    let mut sources: Vec<(&'static str, Recipe)> = programs::passes()
        .map(|(name, shader)| (name, of(shader)))
        .chain(sky::fixed().map(|(name, shader)| (name, light(shader))))
        .chain(programs::products().map(|(name, shader)| (name, of(shader))))
        .collect();
    for (name, shader) in flat_programs() {
        sources.push((name, Box::new(move || shader.source())));
    }
    sources.push((
        "SpriteHook",
        Box::new(|| {
            crate::sprite::SpriteShader::compose(
                "fn shade_sprite(sample: SpriteSample) -> vec4<f32> { return sample.color; }",
            )
            .into()
        }),
    ));
    sources.push((
        "SpriteHookLit",
        Box::new(|| {
            crate::sprite::SpriteShader::compose_lit(
                "fn shade_sprite(sample: SpriteSample) -> vec4<f32> { return sample.color; }",
            )
            .into()
        }),
    ));
    sources.push((
        "AtmosphereOverlayDiffuse",
        light(sky::Shader::AtmosphereOverlayDiffuse(
            false,
            CloudVariant::Absent,
        )),
    ));
    for cloud in [
        CloudVariant::Absent,
        CloudVariant::Sampled,
        CloudVariant::Gpu,
        CloudVariant::SampledGround,
        CloudVariant::GpuGround,
    ] {
        sources.push((
            "AtmosphereOverlayDiffuse",
            light(sky::Shader::AtmosphereOverlayDiffuse(true, cloud)),
        ));
        sources.push(("WorldLightExposure", of(Shader::WorldLightExposure(cloud))));
    }
    for variant in [CloudVariant::SampledGround, CloudVariant::GpuGround] {
        sources.push((
            "GroundBandExposure",
            of(Shader::GroundBandExposure(variant)),
        ));
    }
    for cascades in [false, true] {
        for cloud in [
            CloudVariant::Absent,
            CloudVariant::Sampled,
            CloudVariant::Gpu,
            CloudVariant::SampledGround,
            CloudVariant::GpuGround,
        ] {
            use crate::render_config::DepthGrid;
            for medium in [
                None,
                Some(DepthGrid::Quadratic),
                Some(DepthGrid::Logarithmic),
            ] {
                sources.push((
                    "ViewVolume",
                    light(sky::Shader::ViewVolume(
                        cascades,
                        cloud,
                        medium,
                        crate::atmosphere::gpu::view_volume::NEAR_INTERVALS,
                    )),
                ));
            }
        }
    }
    for atmosphere in [
        AtmosphereVariant::Absent,
        AtmosphereVariant::Clear,
        AtmosphereVariant::Shadowed,
        AtmosphereVariant::ViewVolume(crate::render_config::DepthGrid::Quadratic),
        AtmosphereVariant::ViewVolume(crate::render_config::DepthGrid::Logarithmic),
    ] {
        for cloud in [
            CloudVariant::Absent,
            CloudVariant::Sampled,
            CloudVariant::Gpu,
            CloudVariant::SampledGround,
            CloudVariant::GpuGround,
        ] {
            if !atmosphere.present() && cloud.present() {
                continue;
            }
            for shadows in [SunShadows::Disabled, SunShadows::Enabled] {
                let variant = SceneVariant {
                    lighting: crate::render_config::Lighting::Clear,
                    charts: crate::render_config::ChartBindings::for_ground(cloud.ground()),
                    atmosphere,
                    cloud,
                    wetness: None,
                    sun_path: None,
                    shadows,
                    mapped_sun: crate::render_config::MappedSunFilter::WideGather,
                    sun: SunShadowMethod::Maps,
                    lamps: None,
                    soft_sun: false,
                    occlusion: None,
                    bounce: false,
                    probes: false,
                    translucent: false,
                    reflections: false,
                    laid: false,
                    view_sheet: false,
                    rain: false,
                };
                sources.push(("SecondaryScene", of(Shader::SecondaryScene(variant))));
                for sun in [SunShadowMethod::Maps, SunShadowMethod::Traced] {
                    if sun == SunShadowMethod::Traced && shadows == SunShadows::Disabled {
                        continue;
                    }
                    for lamps in [
                        None,
                        Some(LampShadowMethod::Traced),
                        Some(LampShadowMethod::Drawn),
                    ] {
                        let variant = SceneVariant {
                            sun,
                            lamps,
                            ..variant
                        };
                        for occlusion in [
                            None,
                            Some(crate::capabilities::AmbientOcclusionMethod::ScreenSpace),
                            Some(crate::capabilities::AmbientOcclusionMethod::Traced),
                        ] {
                            let variant = SceneVariant {
                                occlusion,
                                ..variant
                            };
                            sources.push(("Scene", of(Shader::Scene(variant))));
                            sources.push((
                                "Scene bounce",
                                of(Shader::Scene(SceneVariant {
                                    bounce: true,
                                    ..variant
                                })),
                            ));
                            if atmosphere.present() {
                                sources.push((
                                    "Scene probes",
                                    of(Shader::Scene(SceneVariant {
                                        bounce: true,
                                        probes: true,
                                        ..variant
                                    })),
                                ));
                            }
                            if sun == SunShadowMethod::Traced {
                                let soft = SceneVariant {
                                    soft_sun: true,
                                    ..variant
                                };
                                sources.push(("Scene soft Sun", of(Shader::Scene(soft))));
                            }
                        }
                    }
                }
            }
        }
    }
    sources.push((
        "Scene surface light",
        Box::new(|| {
            let forward = Shader::Scene(light_variants()[0]).source();
            crate::synthetic::surfaces::lit_source(&forward, false).into()
        }),
    ));
    sources.push((
        "GradedPicture",
        Box::new(|| display::made(None, true).into()),
    ));
    for variant in light_variants() {
        sources.push(("Scene", of(Shader::Scene(variant))));
        sources.push(("SecondaryScene", of(Shader::SecondaryScene(variant))));
    }
    sources
}
