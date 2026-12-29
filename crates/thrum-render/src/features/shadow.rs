//! Caster admission for one Sun layer or lamp face.
pub(crate) mod bounds;
pub(crate) mod changes;
pub(crate) mod layers;
pub(crate) mod sun;
use bounds::ShadowBounds;
use sun::{SunCasterVolume, SunLayerKey};

/// Pipeline inputs for the scene's depth-only Sun cascades.
#[derive(Clone, Copy)]
pub struct SceneShadowSurface<'a> {
    /// Group 0 contains the cascade's column-major world-to-clip matrix at binding 0.
    pub view_layout: &'a wgpu::BindGroupLayout,
    /// Reverse-Z depth format with the `Greater` comparison.
    pub depth_format: wgpu::TextureFormat,
    /// Give it to [`wgpu::PrimitiveState::unclipped_depth`]. A cascade measures depth only near
    /// its receivers, and a caster farther toward the Sun is held at the near end. A pipeline
    /// that cuts it there instead loses its shadow.
    pub unclipped_depth: bool,
}

/// The fitted light volume of one main or secondary Sun pass.
#[derive(Clone, Copy)]
pub struct SecondaryShadowCascade {
    /// Identity of the matching layer at upload.
    pub key: SunLayerKey,
    planes: [glam::Vec4; 6],
    /// A face of the cube round a lamp, which has the key of the Sun's nearest cascade.
    lamp: Option<LampFace>,
    /// What can shade something the camera sees, for a map that no later picture reads.
    seen: Option<SunCasterVolume>,
}

impl SecondaryShadowCascade {
    pub(crate) fn new(matrix: glam::Mat4) -> Self {
        Self {
            key: SunLayerKey::Height,
            planes: bounds::clip_planes(matrix),
            lamp: None,
            seen: None,
        }
    }

    pub(crate) fn for_layer(matrix: glam::Mat4, key: SunLayerKey) -> Self {
        let mut layer = Self {
            key,
            ..Self::new(matrix)
        };
        // A caster above the range of a Sun map is held at its near end and still casts. Only the
        // near view under water stops there.
        if key != SunLayerKey::Refracted {
            layer.planes[5] = glam::Vec4::ZERO;
        }
        layer
    }

    /// The part of an orthographic volume between two corners of its clip space.
    pub(crate) fn within(mut self, [left, bottom, right, top]: [f32; 4]) -> Self {
        for (plane, inward) in self.planes.iter_mut().zip([left, -right, bottom, -top]) {
            plane.w -= 1.0 + inward;
        }
        self
    }

    /// Leave out the casters whose shadow the camera cannot see.
    pub(crate) fn seen_by(mut self, receivers: &SunCasterVolume) -> Self {
        self.seen = Some(*receivers);
        self
    }

    /// One face of the cube round a lamp that reaches `reach` metres.
    pub(crate) fn for_lamp(matrix: glam::Mat4, reach: f32, lamp: LampFace) -> Self {
        let mut face = Self {
            key: SunLayerKey::Cascade {
                slot: None,
                cascade: 0,
                sample: 0,
            },
            lamp: Some(lamp),
            ..Self::new(matrix)
        };
        // The projection has no far plane, and a lamp lights nothing past its reach.
        let ahead = matrix.row(3);
        face.planes[4] = glam::Vec4::new(-ahead.x, -ahead.y, -ahead.z, reach - ahead.w);
        face
    }

    /// Whether it is a face of the cube round a lamp, and no part of the Sun's shadows.
    #[must_use]
    pub fn round_a_lamp(&self) -> bool {
        self.lamp.is_some()
    }

    /// Whether the scene's rays shade this lamp already, so that only what is offered to no ray is
    /// to be drawn here ([`FeatureShadows::casters_beyond_rays`](crate::contribution::FeatureShadows::casters_beyond_rays)).
    #[must_use]
    pub fn beyond_rays(&self) -> bool {
        self.lamp.is_some_and(|lamp| lamp.beyond_rays)
    }

    /// Whether a part of somebody who carries a lamp, standing at `foot`, belongs to this lamp's carrier, whom
    /// the lamp shines through. Ask it only of what is carried, for a house may have its origin anywhere.
    #[must_use]
    pub fn carried_by(&self, foot: [f32; 3]) -> bool {
        self.lamp
            .and_then(|lamp| lamp.carrier)
            .is_some_and(|(lamp, carrier)| carrier.holds(lamp, foot))
    }

    /// World width of the cascade's narrower lateral clip axis. Meaningful for the orthographic
    /// fitted Sun layers, where a caster's size against this width sets its texel footprint.
    #[must_use]
    pub fn lateral_width_m(&self) -> f32 {
        let width = |plane: glam::Vec4| 2.0 / plane.truncate().length().max(f32::MIN_POSITIVE);
        width(self.planes[0]).min(width(self.planes[2]))
    }

    /// Conservatively test world bounds against the cascade's clip volume.
    /// Casters outside the camera frustum can still overlap this volume.
    #[must_use]
    pub fn overlaps(&self, bounds: ShadowBounds) -> bool {
        bounds.overlaps_planes(&self.planes, 16.0)
            && self.seen.is_none_or(|seen| seen.overlaps(bounds))
    }
}

/// What a face of the cube round a lamp is drawn for.
#[derive(Clone, Copy, Default)]
pub(crate) struct LampFace {
    pub(crate) beyond_rays: bool,
    /// Where the lamp is and whoever carries it.
    pub(crate) carrier: Option<([f32; 3], crate::lighting::lamps::Carrier)>,
}

/// The lamps whose shadow maps this frame makes, each a place and a reach, so that a contribution
/// prepares what shades them though neither the camera nor the Sun sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampsReached {
    lamps: [[f32; 4]; crate::lighting::lamps::MAPS],
    count: usize,
}

impl Default for LampsReached {
    fn default() -> Self {
        Self {
            lamps: [[0.0; 4]; crate::lighting::lamps::MAPS],
            count: 0,
        }
    }
}

impl LampsReached {
    pub(crate) fn new(lamps: impl Iterator<Item = [f32; 4]>) -> Self {
        let mut all = Self::default();
        for (place, lamp) in all.lamps.iter_mut().zip(lamps) {
            *place = lamp;
            all.count += 1;
        }
        all
    }

    /// Whether any of them reaches a box.
    #[must_use]
    pub fn reach(&self, bounds: ShadowBounds) -> bool {
        self.lamps[..self.count]
            .iter()
            .any(|&lamp| bounds.within_reach(lamp))
    }
}

#[cfg(test)]
mod cascade_tests {
    use super::SecondaryShadowCascade;

    #[test]
    fn lateral_width_reads_the_narrower_orthographic_axis() {
        // Orthographic light: lateral half-widths 40 m and 15 m, turned off the world axes.
        let scale = glam::Mat4::from_scale(glam::Vec3::new(1.0 / 40.0, 1.0 / 15.0, 1.0 / 500.0));
        let turn =
            glam::Mat4::from_quat(glam::Quat::from_euler(glam::EulerRot::XYZ, 1.1, 0.4, 0.2));
        let light = scale * turn * glam::Mat4::from_translation(glam::Vec3::new(3.0, -90.0, 7.0));
        let width = SecondaryShadowCascade::new(light).lateral_width_m();
        assert!((width - 30.0).abs() < 1e-3, "{width}");
    }
}
