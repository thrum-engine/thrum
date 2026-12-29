//! Receiver-side Sun caster admission before fitting the shadow maps.

use super::bounds::ShadowBounds;

/// The camera's finite receiver frustum extruded toward the Sun. Built without
/// caster depth so it can select contributors before the cascades are fitted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunCasterVolume {
    planes: [glam::Vec4; 18],
}

impl SunCasterVolume {
    /// Construct a receiver volume from a finite-far view-projection matrix and a direction toward
    /// the Sun.
    #[must_use]
    pub fn from_projection(view: [[f32; 4]; 4], toward_sun: [f32; 3]) -> Self {
        Self::new(
            glam::Mat4::from_cols_array_2d(&view),
            glam::Vec3::from_array(toward_sun),
        )
    }

    pub(crate) fn new(view: glam::Mat4, sun: glam::Vec3) -> Self {
        use glam::{Vec3, Vec4};
        let inverse = view.inverse();
        let corners: [Vec3; 8] = std::array::from_fn(|i| {
            let x = if i & 1 == 0 { -1.0 } else { 1.0 };
            let y = if i & 2 == 0 { -1.0 } else { 1.0 };
            let z = if i & 4 == 0 { 0.0 } else { 1.0 };
            let point = inverse * Vec4::new(x, y, z, 1.0);
            point.truncate() / point.w
        });
        let mut planes = [Vec4::ZERO; 18];
        if !sun.is_finite() || corners.iter().any(|point| !point.is_finite()) {
            return Self { planes };
        }
        let [x, y, z, w] = std::array::from_fn(|row| view.row(row));
        for (out, face) in planes
            .iter_mut()
            .zip([w + x, w - x, w + y, w - y, z, w - z])
        {
            let length = face.truncate().length();
            if length > 0.0 && face.truncate().dot(sun) >= 0.0 {
                *out = face / length;
            }
        }
        let mut next = 6;
        // The remaining supporting planes contain one silhouette edge and
        // the light direction. Fit their extent against all eight corners,
        // including the nearly parallel or degenerate edge cases.
        for axis in [1, 2, 4] {
            for i in 0..8 {
                if i & axis != 0 {
                    continue;
                }
                let edge = (corners[i | axis] - corners[i]).normalize_or_zero();
                let normal = edge.cross(sun).normalize_or_zero();
                let depth = corners.map(|point| normal.dot(point));
                let low = depth.into_iter().fold(f32::INFINITY, f32::min);
                let high = depth.into_iter().fold(f32::NEG_INFINITY, f32::max);
                // Both support planes are valid. One plane per edge fits the
                // fixed store, with the opposite silhouette edge supplying its twin.
                planes[next] = if (depth[i] - low) <= (high - depth[i]) {
                    normal.extend(-low)
                } else {
                    (-normal).extend(high)
                };
                next += 1;
            }
        }
        Self { planes }
    }

    /// Keep a caster if its bounds can send a shadow toward a visible receiver.
    #[must_use]
    pub fn overlaps(&self, bounds: ShadowBounds) -> bool {
        // A swept frustum includes the rounding of its extruded silhouette edges.
        bounds.overlaps_planes(&self.planes, 32.0)
    }

    // A plane that can cut the refracted extrusion is no longer a valid
    // rejection plane. The individual layer footprints still cull later.
    pub(crate) fn include_direction(mut self, direction: glam::Vec3) -> Self {
        for plane in &mut self.planes {
            if plane.truncate().dot(direction) < 0.0 {
                *plane = glam::Vec4::ZERO;
            }
        }
        self
    }
}

/// Identity shared by upload and the corresponding Sun draw within a recording.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SunLayerKey {
    /// One top-down map shared by every view.
    Height,
    /// Nearby casters seen along the main view's refracted Sun path.
    Refracted,
    /// What stands near the main view's eye, seen along the falling rain. A contribution draws only
    /// what stands still in the level: nobody who walks leaves a dry place behind.
    Rain,
    /// Zero-based cascade and outline sample. A single sample has index zero.
    Cascade {
        /// Stable secondary slot, or None for the main camera.
        slot: Option<usize>,
        /// Cascade in increasing order of reach.
        cascade: usize,
        /// Sample within this cascade.
        sample: usize,
    },
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::contribution::SecondaryShadowCascade;

    #[test]
    fn sun_extrusion_keeps_oblique_behind_camera_casters_and_rejects_misses() {
        let camera = Vec3::new(0.0, 0.0, 4.0);
        let view = glam::camera::rh::proj::directx::perspective(0.7, 1.0, 0.1, 25.0)
            * glam::camera::rh::view::look_at_mat4(camera, Vec3::ZERO, Vec3::Y);
        let bounds = |centre: Vec3| {
            ShadowBounds::new(
                (centre - Vec3::splat(0.1)).into(),
                (centre + Vec3::splat(0.1)).into(),
            )
            .expect("finite box")
        };
        for sun in [Vec3::new(0.1, 0.8, 0.6), Vec3::new(-0.2, 0.9, 0.7)] {
            let sun = sun.normalize();
            let footprint = SunCasterVolume::new(view, sun);
            let lateral = sun.cross(Vec3::Z).normalize();
            for receiver in [Vec3::ZERO, Vec3::new(0.5, 0.2, -4.0)] {
                for range in [0.0, 9.0, 300.0] {
                    let caster = receiver + range * sun;
                    assert!(footprint.overlaps(bounds(caster)), "reachable {caster:?}");
                    for sign in [-1.0, 1.0] {
                        assert!(!footprint.overlaps(bounds(caster + 60.0 * sign * lateral)));
                    }
                }
            }
        }
    }

    #[test]
    fn sun_map_for_one_picture_leaves_out_only_shadows_the_camera_cannot_see() {
        let view = glam::camera::rh::proj::directx::perspective(0.7, 1.0, 0.1, 25.0)
            * glam::camera::rh::view::look_at_mat4(Vec3::Z * 4.0, Vec3::ZERO, Vec3::Y);
        let above = glam::camera::rh::view::look_at_mat4(Vec3::Y * 50.0, Vec3::ZERO, Vec3::Z);
        let map =
            glam::camera::rh::proj::directx::orthographic(-40.0, 40.0, -40.0, 40.0, 0.0, 99.0);
        let kept = SecondaryShadowCascade::for_layer(
            map * above,
            SunLayerKey::Cascade {
                slot: None,
                cascade: 3,
                sample: 0,
            },
        );
        let passing = kept.seen_by(&SunCasterVolume::new(view, Vec3::Y));
        let leaf = |at: Vec3| ShadowBounds::new((at - 0.1).into(), (at + 0.1).into()).unwrap();
        // A crown over the view, one over the camera's shoulder, and one off the map.
        let over = leaf(Vec3::new(0.0, 20.0, 0.0));
        assert!(kept.overlaps(over) && passing.overlaps(over));
        let behind = leaf(Vec3::new(0.0, 20.0, 15.0));
        assert!(kept.overlaps(behind) && !passing.overlaps(behind));
        let away = leaf(Vec3::new(60.0, 20.0, 0.0));
        assert!(!kept.overlaps(away) && !passing.overlaps(away));
    }
}
