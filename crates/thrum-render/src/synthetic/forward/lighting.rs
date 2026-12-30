//! Choose the light inputs for one forward draw. Each target retains the
//! groups that mention its history. The caller supplies scene inputs only
//! when a cache miss requires binding them.

use super::cache::LightKey;
use crate::{
    capabilities::LampShadowMethod,
    error::RenderError,
    synthetic::{
        OffscreenTarget, PreparedSynthetic,
        raytrace::{ambient, soft},
        screen_occlusion, screen_reflection,
    },
};

impl PreparedSynthetic {
    fn light_key<'a>(&'a self, tlas: Option<&'a wgpu::Tlas>) -> LightKey<'a> {
        LightKey {
            tlas,
            exposure: &self.mounted.exposure.samples[0],
            volume: self.probe_volume.as_ref().map(|probes| probes.record()),
        }
    }

    pub(in crate::synthetic) fn uses_shadow_rays(&self) -> bool {
        (self.sun_shadows && !self.surface_uses_cascades())
            || self.shadow_selection.lamps == Some(LampShadowMethod::Traced)
    }

    fn create_ray_light_groups(
        &self,
        tlas: &wgpu::Tlas,
        soft: Option<(&soft::SoftTarget, usize)>,
        ambient: Option<(&ambient::Target, usize)>,
        bounce: Option<screen_occlusion::BounceInputs<'_>>,
        reflections: Option<&screen_reflection::Target>,
    ) -> Result<[wgpu::BindGroup; 2], RenderError> {
        let traced = self.uses_shadow_rays();
        if !traced && ambient.is_none() {
            return Err(RenderError::GraphPassMismatch);
        }
        Ok(self.create_ambient_light_groups(
            traced.then_some(tlas),
            soft,
            ambient.map(|(target, side)| target.light_inputs(side)),
            bounce,
            reflections,
        ))
    }

    fn create_ambient_light_groups(
        &self,
        structure: Option<&wgpu::Tlas>,
        soft: Option<(&soft::SoftTarget, usize)>,
        ambient: Option<(&wgpu::Buffer, &wgpu::TextureView)>,
        bounce: Option<screen_occlusion::BounceInputs<'_>>,
        reflections: Option<&screen_reflection::Target>,
    ) -> [wgpu::BindGroup; 2] {
        super::LightBindings {
            directional: &self.directional_buffer,
            environment_light: &self.environment_light,
            local: &self.local_light_buffer,
            heads: &self.cluster_head_buffer,
            indices: &self.cluster_index_buffer,
            atmosphere: self.mounted.atmosphere.as_ref(),
            cloud: self.cloud.as_ref(),
            weather: self.forward_weather,
            wetness: self.wetness.as_ref(),
            sun_path: self.sun_path.as_ref(),
            aerial: None,
            probes: self.probe_volume.as_deref(),
            reflections,
        }
        .bind(
            self.capabilities.device(),
            &self.surface.light_layout,
            &self.mounted.exposure.samples,
            structure,
            self.lamp_shadows.as_ref(),
            soft,
            ambient,
            bounce,
        )
    }

    pub(in crate::synthetic) fn ray_light_group(
        &self,
        exposure: usize,
        target: &OffscreenTarget,
    ) -> Result<wgpu::BindGroup, RenderError> {
        let reflections = target.screen_reflection.as_ref();
        // Bounce-only screen passes leave the light groups with traced occlusion.
        let screen = target
            .screen_occlusion
            .as_ref()
            .filter(|screen| screen.contact() || target.ambient.is_none());
        if !self.uses_shadow_rays() {
            if let Some(screen) = screen {
                return self.screen_group(screen, None, None, reflections, exposure);
            }
            if let Some(reflections) = reflections
                && target.ambient.is_none()
                && target.soft_sun.is_none()
            {
                return self.reflection_group(reflections, None, exposure);
            }
        }
        if self.ray_structure.is_none()
            && (self.lamp_shadows.is_some() || self.probe_volume.is_some())
        {
            return self.fixed_light_group(None, exposure);
        }
        let structure = self
            .ray_structure
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        structure.with_tlas(|tlas| {
            let soft = target.soft_sun.as_ref();
            if let Some(screen) = screen {
                return self.screen_group(screen, Some(tlas), soft, reflections, exposure);
            }
            let key = self.light_key(Some(tlas));
            let history = 1 - self.mounted.history.write_side();
            if let Some(ambient) = &target.ambient {
                return ambient
                    .lights()
                    .for_history(key, history, exposure, |side| {
                        let bounce = target
                            .screen_occlusion
                            .as_ref()
                            .and_then(|screen| screen.bounce_inputs(side));
                        self.create_ray_light_groups(
                            tlas,
                            soft.map(|soft| (soft, side)),
                            Some((ambient, side)),
                            bounce,
                            reflections,
                        )
                    });
            }
            if let Some(soft) = soft {
                return soft.lights().for_history(key, history, exposure, |side| {
                    self.create_ray_light_groups(tlas, Some((soft, side)), None, None, reflections)
                });
            }
            if let Some(reflections) = reflections {
                return self.reflection_group(reflections, Some(tlas), exposure);
            }
            self.fixed_light_group(Some(tlas), exposure)
        })
    }

    fn screen_group(
        &self,
        screen: &screen_occlusion::Target,
        tlas: Option<&wgpu::Tlas>,
        soft: Option<&soft::SoftTarget>,
        reflections: Option<&screen_reflection::Target>,
        exposure: usize,
    ) -> Result<wgpu::BindGroup, RenderError> {
        screen.lights().for_history(
            self.light_key(tlas),
            1 - self.mounted.history.write_side(),
            exposure,
            |side| {
                Ok(self.create_ambient_light_groups(
                    tlas,
                    soft.map(|soft| (soft, side)),
                    screen.contact_inputs(side),
                    screen.bounce_inputs(side),
                    reflections,
                ))
            },
        )
    }

    fn reflection_group(
        &self,
        reflections: &screen_reflection::Target,
        tlas: Option<&wgpu::Tlas>,
        exposure: usize,
    ) -> Result<wgpu::BindGroup, RenderError> {
        reflections.lights().group(
            self.light_key(tlas),
            || Ok(self.create_ambient_light_groups(tlas, None, None, None, Some(reflections))),
            |groups| &groups[exposure],
        )
    }

    fn fixed_light_group(
        &self,
        tlas: Option<&wgpu::Tlas>,
        side: usize,
    ) -> Result<wgpu::BindGroup, RenderError> {
        self.mounted.still_light_groups.group(
            self.light_key(tlas),
            || match tlas {
                None => Ok(self.create_ambient_light_groups(None, None, None, None, None)),
                Some(tlas) => self.create_ray_light_groups(tlas, None, None, None, None),
            },
            |groups| &groups[side],
        )
    }
}
