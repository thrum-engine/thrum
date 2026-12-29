//! Thin translucent closure for leaves, cloth, paper and sails.
//!
//! A thin surface adds a diffuse transmission lobe on its far side (`-n`) while
//! scaling its near-side diffuse term by `1 - transmission`, so the surface never
//! returns more light than it receives and reduces to the metallic-roughness
//! closure at `transmission = 0`. Specular is unchanged.
//!
//! This CPU evaluator checks energy conservation and the ratios measured on the GPU.
//! The matching light operations live in the forward shader modules.

use std::f32::consts::PI;

use glam::Vec3;

/// Receiver offset toward the Sun (in metres) for the far-side Sun visibility
/// query, so a thin card does not shadow its own back while still receiving
/// shadows from another card behind it.
pub const TRANSLUCENT_SUN_OFFSET_M: f32 = 0.02;

/// Minimum perceptual roughness matching `atmosphere/brdf.wgsl`.
const GGX_MIN_ROUGHNESS: f32 = 0.045;

/// Surface parameters evaluated by the thin translucent closure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThinTranslucentSurface {
    /// Linear base colour in [0, 1].
    pub base: [f32; 3],
    /// Metalness in [0, 1].
    pub metalness: f32,
    /// Perceptual roughness in [0, 1].
    pub roughness: f32,
    /// Transmission amount in [0, 1]. Zero reduces to the first closure.
    pub transmission: f32,
    /// Linear transmission colour in [0, 1].
    pub transmission_colour: [f32; 3],
}

impl Default for ThinTranslucentSurface {
    fn default() -> Self {
        Self {
            base: [1.0; 3],
            metalness: 0.0,
            roughness: 0.5,
            transmission: 0.0,
            transmission_colour: [1.0; 3],
        }
    }
}

fn ggx_alpha(roughness: f32) -> f32 {
    let r = roughness.max(GGX_MIN_ROUGHNESS);
    r * r
}

/// Metallic-roughness direct BRDF (the first closure), matching `direct_brdf` in `synthetic.wgsl`.
#[must_use]
pub fn metallic_roughness_direct(
    base: [f32; 3],
    metalness: f32,
    roughness: f32,
    normal: Vec3,
    to_light: Vec3,
    to_view: Vec3,
    irradiance: Vec3,
) -> Vec3 {
    let ci = normal.dot(to_light).clamp(0.0, 1.0);
    let co = normal.dot(to_view).clamp(0.0, 1.0);
    if ci <= 0.0 || co <= 0.0 {
        return Vec3::ZERO;
    }
    let hv = to_light + to_view;
    let h = if hv.length_squared() > 1e-6 {
        hv.normalize()
    } else {
        to_view
    };
    let fresnel_power = (1.0 - to_view.dot(h)).clamp(0.0, 1.0).powi(5);
    let ch = normal.dot(h).clamp(0.0, 1.0);
    let alpha = ggx_alpha(roughness);
    let a2 = alpha * alpha;
    let d_base = (1.0 - ch * ch) + ch * ch * a2;
    let d = a2 / (PI * d_base * d_base);
    let base_v = Vec3::from(base);
    let f0 = Vec3::splat(0.04).lerp(base_v, metalness);
    let fresnel = f0 + (Vec3::ONE - f0) * fresnel_power;
    let cosine_scale = ci.max(co);
    let ci_scaled = ci / cosine_scale;
    let co_scaled = co / cosine_scale;
    let smith_denominator = 2.0
        * (ci_scaled * (a2 + (1.0 - a2) * co * co).sqrt()
            + co_scaled * (a2 + (1.0 - a2) * ci * ci).sqrt());
    let specular_cosine = d * fresnel * ci_scaled / smith_denominator;
    let diffuse = (1.0 - metalness) * (Vec3::ONE - fresnel) * base_v / PI;
    (diffuse * ci + specular_cosine) * irradiance
}

/// Thin translucent direct BRDF (near side and far side), matching `direct_brdf_translucent`
/// in WGSL.
///
/// `normal` is the visible face normal (`dot(normal, to_view) > 0`). Light arriving on the
/// near side (`dot(normal, to_light) > 0`) reflects specular unchanged and diffuse scaled by
/// `1 - transmission`. Light arriving on the far side (`dot(-normal, to_light) > 0`) transmits
/// diffusely scaled by `transmission * (1 - metalness) * (1 - F_far) * transmission_colour * base / pi`.
#[must_use]
pub fn direct_radiance(
    surface: &ThinTranslucentSurface,
    normal: Vec3,
    to_light: Vec3,
    to_view: Vec3,
    irradiance: Vec3,
) -> Vec3 {
    let co = normal.dot(to_view).clamp(0.0, 1.0);
    if co <= 0.0 {
        return Vec3::ZERO;
    }
    let t = surface.transmission.clamp(0.0, 1.0);
    let ci = normal.dot(to_light);
    let base_v = Vec3::from(surface.base);
    if ci > 0.0 {
        let hv = to_light + to_view;
        let h = if hv.length_squared() > 1e-6 {
            hv.normalize()
        } else {
            to_view
        };
        let fresnel_power = (1.0 - to_view.dot(h)).clamp(0.0, 1.0).powi(5);
        let ch = normal.dot(h).clamp(0.0, 1.0);
        let alpha = ggx_alpha(surface.roughness);
        let a2 = alpha * alpha;
        let d_base = (1.0 - ch * ch) + ch * ch * a2;
        let d = a2 / (PI * d_base * d_base);
        let f0 = Vec3::splat(0.04).lerp(base_v, surface.metalness);
        let fresnel = f0 + (Vec3::ONE - f0) * fresnel_power;
        let cosine_scale = ci.max(co);
        let ci_scaled = ci / cosine_scale;
        let co_scaled = co / cosine_scale;
        let smith_denominator = 2.0
            * (ci_scaled * (a2 + (1.0 - a2) * co * co).sqrt()
                + co_scaled * (a2 + (1.0 - a2) * ci * ci).sqrt());
        let specular_cosine = d * fresnel * ci_scaled / smith_denominator;
        let diffuse = (1.0 - t) * (1.0 - surface.metalness) * (Vec3::ONE - fresnel) * base_v / PI;
        return (diffuse * ci + specular_cosine) * irradiance;
    }
    let ci_far = -ci;
    if t <= 0.0 || ci_far <= 0.0 {
        return Vec3::ZERO;
    }
    let f0 = Vec3::splat(0.04).lerp(base_v, surface.metalness);
    let fresnel_far = f0 + (Vec3::ONE - f0) * (1.0 - ci_far).clamp(0.0, 1.0).powi(5);
    let tc = Vec3::from(surface.transmission_colour);
    t * (1.0 - surface.metalness) * (Vec3::ONE - fresnel_far) * tc * base_v / PI
        * ci_far
        * irradiance
}

/// Thin translucent indirect diffuse contribution (near side at `n` and far side at `-n`),
/// matching the WGSL indirect evaluation.
#[must_use]
pub fn indirect_diffuse_radiance(
    surface: &ThinTranslucentSurface,
    ao: f32,
    ess: Vec3,
    near_irradiance: Vec3,
    far_irradiance: Vec3,
) -> Vec3 {
    let t = surface.transmission.clamp(0.0, 1.0);
    let base_v = Vec3::from(surface.base);
    let tc = Vec3::from(surface.transmission_colour);
    let scale = ao * (1.0 - surface.metalness) * base_v * (Vec3::ONE - ess) / PI;
    let near = (1.0 - t) * scale * near_irradiance;
    let far = if t > 0.0 {
        t * tc * scale * far_irradiance
    } else {
        Vec3::ZERO
    };
    near + far
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numerically integrate the hemispherical-directional reflectance (near side) plus
    /// transmittance (far side) for light arriving from `to_light` (unit incident flux).
    /// Returns `(total_returned, diffuse_plus_transmitted)`.
    fn returned_energy(surface: &ThinTranslucentSurface, theta_i: f32) -> (Vec3, Vec3) {
        let n = Vec3::Y;
        let to_light_near = Vec3::new(theta_i.sin(), theta_i.cos(), 0.0).normalize();
        // Same light arriving from the far side when observed from `+n`:
        let to_light_far = Vec3::new(theta_i.sin(), -theta_i.cos(), 0.0).normalize();
        // Incident irradiance E such that incident flux per unit area E * cos(theta_i) = 1.
        let irradiance = Vec3::splat(1.0 / theta_i.cos());

        let n_theta = 48_usize;
        let n_phi = 32_usize;
        let d_theta = (0.5 * PI) / (n_theta as f32);
        let d_phi = (2.0 * PI) / (n_phi as f32);

        let mut near_sum = Vec3::ZERO;
        let mut far_sum = Vec3::ZERO;
        let mut near_diffuse_sum = Vec3::ZERO;
        let specular_only = ThinTranslucentSurface {
            base: [0.0; 3],
            ..*surface
        };
        for it in 0..n_theta {
            let theta_o = (it as f32 + 0.5) * d_theta;
            let cos_o = theta_o.cos();
            let sin_o = theta_o.sin();
            let solid = sin_o * d_theta * d_phi;
            for ip in 0..n_phi {
                let phi = (ip as f32 + 0.5) * d_phi;
                let to_view = Vec3::new(sin_o * phi.cos(), cos_o, sin_o * phi.sin());
                // Outgoing flux per unit area: L_o * cos_o * d_omega
                let near = direct_radiance(surface, n, to_light_near, to_view, irradiance);
                let spec = direct_radiance(&specular_only, n, to_light_near, to_view, irradiance);
                near_sum += near * (cos_o * solid);
                near_diffuse_sum += (near - spec).max(Vec3::ZERO) * (cos_o * solid);
                far_sum += direct_radiance(surface, n, to_light_far, to_view, irradiance)
                    * (cos_o * solid);
            }
        }
        (near_sum + far_sum, near_diffuse_sum + far_sum)
    }

    #[test]
    fn translucent_closure_conserves_light_over_parameter_sweep() {
        let transmissions = [0.0, 0.25, 0.5, 0.75, 1.0];
        let colours = [[1.0, 1.0, 1.0], [0.45, 0.9, 0.2], [0.95, 0.35, 0.15]];
        let roughnesses = [0.05, 0.25, 0.5, 0.85, 1.0];
        let metalnesses = [0.0, 0.5, 1.0];
        let angles_deg = [5.0_f32, 25.0, 45.0, 65.0, 82.0];

        for &roughness in &roughnesses {
            for &metalness in &metalnesses {
                let first_closure = ThinTranslucentSurface {
                    base: [1.0, 1.0, 1.0],
                    metalness,
                    roughness,
                    transmission: 0.0,
                    transmission_colour: [1.0, 1.0, 1.0],
                };
                for &deg in &angles_deg {
                    let (first_total, _) = returned_energy(&first_closure, deg.to_radians());
                    for &transmission in &transmissions {
                        for &transmission_colour in &colours {
                            let surface = ThinTranslucentSurface {
                                base: [1.0, 1.0, 1.0],
                                metalness,
                                roughness,
                                transmission,
                                transmission_colour,
                            };
                            let (total, diffuse_both_sides) =
                                returned_energy(&surface, deg.to_radians());
                            for c in 0..3 {
                                // Diffuse reflectance + diffuse transmittance never exceeds 1.
                                assert!(
                                    diffuse_both_sides[c] >= 0.0
                                        && diffuse_both_sides[c] <= 1.0 + 1e-3,
                                    "diffuse conservation violated: t={transmission}, tc={transmission_colour:?}, \
                                     r={roughness}, m={metalness}, deg={deg}, diffuse={diffuse_both_sides:?}"
                                );
                                // Adding transmission never exceeds the first closure's energy.
                                assert!(
                                    total[c] >= 0.0 && total[c] <= first_total[c] + 1e-3,
                                    "total exceeded first closure: t={transmission}, tc={transmission_colour:?}, \
                                     r={roughness}, m={metalness}, deg={deg}, total={total:?}, first={first_total:?}"
                                );
                                // Pure transmission + specular conserves light <= 1.
                                if (transmission - 1.0).abs() < 1e-6 {
                                    assert!(
                                        total[c] <= 1.0 + 2e-2,
                                        "pure transmission conservation violated: tc={transmission_colour:?}, \
                                         r={roughness}, m={metalness}, deg={deg}, total={total:?}"
                                    );
                                }
                            }
                        }
                    }
                }
                // White furnace indirect conservation: E_near = E_far = pi, L_env = 1.
                for &transmission in &transmissions {
                    for &transmission_colour in &colours {
                        let surface = ThinTranslucentSurface {
                            base: [1.0, 1.0, 1.0],
                            metalness,
                            roughness,
                            transmission,
                            transmission_colour,
                        };
                        for ess_val in [0.04_f32, 0.25, 0.6, 0.95] {
                            let ess = Vec3::splat(ess_val);
                            let diffuse = indirect_diffuse_radiance(
                                &surface,
                                1.0,
                                ess,
                                Vec3::splat(PI),
                                Vec3::splat(PI),
                            );
                            let total = diffuse + ess;
                            for c in 0..3 {
                                assert!(
                                    total[c] >= 0.0 && total[c] <= 1.0 + 1e-6,
                                    "indirect conservation violated: t={transmission}, tc={transmission_colour:?}, \
                                     m={metalness}, ess={ess_val}, total={total:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn translucent_closure_reduces_to_metallic_roughness_at_zero_transmission() {
        let n = Vec3::Y;
        let bases = [[0.8, 0.2, 0.1], [0.3, 0.7, 0.25], [1.0, 1.0, 1.0]];
        let roughnesses = [0.05, 0.4, 0.95];
        let metalnesses = [0.0, 0.4, 1.0];
        let views = [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.5, 0.8, 0.3).normalize(),
            Vec3::new(-0.7, 0.2, 0.6).normalize(),
        ];
        let lights = [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.4, 0.7, -0.5).normalize(),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(-0.3, -0.8, 0.4).normalize(),
        ];
        let irr = Vec3::new(12.0, 10.5, 8.2);

        for &base in &bases {
            for &roughness in &roughnesses {
                for &metalness in &metalnesses {
                    let surface = ThinTranslucentSurface {
                        base,
                        metalness,
                        roughness,
                        transmission: 0.0,
                        transmission_colour: [0.6, 0.9, 0.3],
                    };
                    for &v in &views {
                        for &l in &lights {
                            let first =
                                metallic_roughness_direct(base, metalness, roughness, n, l, v, irr);
                            let second = direct_radiance(&surface, n, l, v, irr);
                            assert!(
                                (first - second).abs().max_element() <= 1e-6,
                                "zero transmission diverged: first={first:?}, second={second:?}"
                            );
                        }
                    }
                    let ess = Vec3::new(0.1, 0.12, 0.15);
                    let near_irr = Vec3::new(5.0, 6.0, 7.0);
                    let far_irr = Vec3::new(15.0, 12.0, 9.0);
                    let expected =
                        0.8 * (1.0 - metalness) * Vec3::from(base) * (Vec3::ONE - ess) * near_irr
                            / PI;
                    let actual = indirect_diffuse_radiance(&surface, 0.8, ess, near_irr, far_irr);
                    assert!((expected - actual).abs().max_element() <= 1e-6);
                }
            }
        }
    }

    #[test]
    fn translucent_closure_far_side_scales_with_transmission_and_colour() {
        let n = Vec3::Y;
        let v = Vec3::new(0.2, 0.95, 0.1).normalize();
        let l = Vec3::new(-0.3, -0.9, 0.2).normalize();
        let irr = Vec3::new(10.0, 9.0, 8.0);
        let base = [0.4, 0.8, 0.25];
        let tc = [0.9, 0.7, 0.3];

        let unit = ThinTranslucentSurface {
            base: [1.0; 3],
            metalness: 0.0,
            roughness: 0.6,
            transmission: 1.0,
            transmission_colour: [1.0; 3],
        };
        let unit_direct = direct_radiance(&unit, n, l, v, irr);
        assert!(unit_direct.min_element() > 0.0);

        for t in [0.1_f32, 0.25, 0.5, 0.85, 1.0] {
            let s = ThinTranslucentSurface {
                base,
                metalness: 0.0,
                roughness: 0.6,
                transmission: t,
                transmission_colour: tc,
            };
            let direct = direct_radiance(&s, n, l, v, irr);
            let expected = unit_direct * t * Vec3::from(tc) * Vec3::from(base);
            assert!(
                (direct - expected).abs().max_element() <= 1e-5,
                "direct far side mismatch at t={t}: got {direct:?}, expected {expected:?}"
            );

            let far_irr = Vec3::new(4.0, 5.0, 6.0);
            let ess = Vec3::splat(0.08);
            let indirect = indirect_diffuse_radiance(&s, 1.0, ess, Vec3::ZERO, far_irr);
            let expected_ind =
                t * Vec3::from(tc) * Vec3::from(base) * (Vec3::ONE - ess) * far_irr / PI;
            assert!(
                (indirect - expected_ind).abs().max_element() <= 1e-6,
                "indirect far side mismatch at t={t}: got {indirect:?}, expected {expected_ind:?}"
            );
        }
    }

    #[test]
    fn translucent_closure_wgsl_composes_and_validates_across_variants() {
        use crate::atmosphere::overlay::Lighting;
        use crate::capabilities::{AmbientOcclusionMethod, SunShadowMethod};
        use crate::shaders::{AtmosphereVariant, CloudVariant, SceneVariant};
        use crate::{
            render_config::{MappedSunFilter, SunShadows},
            synthetic::scene_source::fixtures::main_source,
        };

        let cases = [
            (
                AtmosphereVariant::Absent,
                Lighting::Clear,
                SunShadows::Disabled,
                None,
                false,
                false,
                false,
            ),
            (
                AtmosphereVariant::Clear,
                Lighting::Clear,
                SunShadows::Enabled,
                None,
                false,
                false,
                false,
            ),
            (
                AtmosphereVariant::Clear,
                Lighting::Clear,
                SunShadows::Enabled,
                Some(AmbientOcclusionMethod::ScreenSpace),
                true,
                false,
                false,
            ),
            (
                AtmosphereVariant::Clear,
                Lighting::Clear,
                SunShadows::Enabled,
                Some(AmbientOcclusionMethod::ScreenSpace),
                true,
                true,
                false,
            ),
            (
                AtmosphereVariant::Clear,
                Lighting::OverlayAndHaze,
                SunShadows::Enabled,
                Some(AmbientOcclusionMethod::Traced),
                false,
                true,
                true,
            ),
        ];

        for (atmosphere, lighting, shadows, occlusion, bounce, probes, lamps) in cases {
            let base = SceneVariant {
                lighting,
                atmosphere,
                cloud: CloudVariant::Absent,
                charts: crate::atmosphere::overlay::ChartBindings::Uniform,
                wetness: None,
                sun_path: None,
                shadows,
                mapped_sun: MappedSunFilter::WideGather,
                sun: SunShadowMethod::Maps,
                lamps: lamps.then_some(crate::capabilities::LampShadowMethod::Traced),
                soft_sun: false,
                occlusion,
                bounce,
                probes,
                translucent: false,
                reflections: false,
                laid: false,
                view_sheet: false,
                rain: false,
            };
            let off_source = main_source(base);
            assert!(
                !off_source.contains("direct_brdf_translucent"),
                "translucent=false must compose no closure text"
            );

            let on_source = main_source(SceneVariant {
                translucent: true,
                ..base
            });
            assert!(on_source.contains("fn direct_brdf_translucent("));
            assert_eq!(
                crate::render_config::SceneShaderConfig::for_draw(base, false)
                    .with_transmission(true)
                    .with_transmission(true)
                    .source(),
                on_source,
                "a second request must reuse the same closure"
            );
            assert_eq!(
                on_source.contains("dot(n,l) <= 0.0 && transmission.w <= 0.0"),
                lamps,
                "a lamp behind a leaf shines through it, so its map is asked there too"
            );
            // Preserves external signatures for water shaders.
            assert!(on_source.contains(
                "fn opaque_radiance(input: VertexOutput, surface_base: vec3<f32>, metalness: f32, roughness: f32,"
            ));
            assert!(
                on_source.contains(
                    "fn indirect_radiance(base: vec3<f32>, metalness: f32, roughness: f32,"
                )
            );

            let module = wgpu::naga::front::wgsl::parse_str(&on_source)
                .unwrap_or_else(|err| panic!("parse failed: {}", err.emit_to_string(&on_source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|err| panic!("validation failed: {err:?}"));
        }
    }

    #[test]
    fn rain_and_translucent_share_cached_sun_irradiance() {
        use crate::atmosphere::overlay::Lighting;
        use crate::capabilities::{AmbientOcclusionMethod, SunShadowMethod};
        use crate::shaders::{AtmosphereVariant, CloudVariant, SceneVariant};
        use crate::{
            render_config::{MappedSunFilter, SunShadows},
            synthetic::scene_source::fixtures::main_source,
        };

        for cloud in [CloudVariant::Absent, CloudVariant::Gpu] {
            let base = SceneVariant {
                lighting: Lighting::Clear,
                atmosphere: AtmosphereVariant::Clear,
                cloud,
                charts: crate::atmosphere::overlay::ChartBindings::Uniform,
                wetness: None,
                sun_path: None,
                shadows: SunShadows::Enabled,
                mapped_sun: MappedSunFilter::WideGather,
                sun: SunShadowMethod::Maps,
                lamps: None,
                soft_sun: false,
                occlusion: Some(AmbientOcclusionMethod::ScreenSpace),
                bounce: false,
                probes: false,
                translucent: false,
                reflections: false,
                laid: false,
                view_sheet: false,
                rain: true,
            };
            let opaque_rain = main_source(base);
            let post_translucent = crate::render_config::SceneShaderConfig::for_draw(base, false)
                .with_transmission(true)
                .source();
            let built_translucent = main_source(SceneVariant {
                translucent: true,
                ..base
            });
            for source in [&opaque_rain, &post_translucent, &built_translucent] {
                assert_eq!(
                    source
                        .matches(
                            "let cached_sun_irradiance = sun_irradiance(input.world_position);"
                        )
                        .count(),
                    1,
                    "rain forward shaders must cache sun_irradiance once"
                );
                assert_eq!(
                    source.matches("sun_irradiance(at)").count(),
                    0,
                    "weather_extra_light must reuse cached sun_irradiance rather than re-reading the LUT"
                );
                let module = wgpu::naga::front::wgsl::parse_str(source)
                    .unwrap_or_else(|err| panic!("parse failed: {}", err.emit_to_string(source)));
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap_or_else(|err| panic!("validation failed: {err:?}"));
            }
        }
    }
}
