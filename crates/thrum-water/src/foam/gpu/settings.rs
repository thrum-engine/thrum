//! Uniform fields shared by foam transport and impact admission.
use crate::column::{COMPONENT_LIMIT, Component};
use crate::foam::{Contact, HULL_LIMIT};
use bytemuck::{Pod, Zeroable};
// Each moving body or impact owns one workgroup. These banks are
// independent of the scrolling windows that carry the foam field.
pub(super) const IMPACT_LIMIT: usize = 16;
pub(super) const FAN_COUNT: u32 = 64;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct HullRecord {
    location_axis: [f32; 4],
    extent_rate: [f32; 4],
    velocity: [f32; 4],
    section: [f32; 4],
}

impl From<&Contact> for HullRecord {
    fn from(contact: &Contact) -> Self {
        let hull = contact.hull;
        let (depth, [fx, fz]) = contact
            .propeller
            .map_or((0.0, [0.0; 2]), |p| (p.depth, p.thrust));
        let [x, z] = hull.place;
        let [dx, dz] = hull.forward;
        let [length, width] = hull.extent;
        Self {
            location_axis: [x, z, dx, dz],
            extent_rate: [length, width, hull.drag_power, depth],
            velocity: [hull.velocity[0], hull.velocity[1], fx, fz],
            section: contact
                .waterline
                .and_then(|w| w.parameters(hull.extent))
                .unwrap_or([-1., 0., 0., 0.]),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Settings {
    pub(super) origins: [[i32; 4]; 4],
    pub(super) banks: [u32; 4],
    pub(super) time_wind: [f32; 4],
    pub(super) camera: [f32; 4],
    pub(super) jacobian_variance: [f32; 4],
    pub(super) long_bounds: [f32; 4],
    pub(super) hulls: [HullRecord; HULL_LIMIT],
    pub(super) components: [Component; COMPONENT_LIMIT],
    pub(super) strikes: [[f32; 4]; IMPACT_LIMIT],
    pub(super) release: [[f32; 4]; IMPACT_LIMIT],
    pub(super) tracks: [[f32; 4]; IMPACT_LIMIT],
    // Fixed footer read by the submitted-frame browser probe.
    pub(super) window: [u32; 4],
    pub(super) hold: [f32; 4],
}

impl Settings {
    // Impacts are released only on a live Step. The first estimate can
    // use their travel records without enlarging the uniform on every draw.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "inputs are GPU metres and seconds"
    )]
    pub(super) fn underway(&mut self, map: &thrum_water_model::Map) -> bool {
        const {
            assert!(HULL_LIMIT <= IMPACT_LIMIT);
        }
        let mut active = false;
        for (hull, course) in self.hulls[..self.banks[2] as usize]
            .iter()
            .zip(&mut self.tracks)
        {
            let [_, _, work, depth] = hull.extent_rate;
            if work <= 0. || (depth <= 0. && hull.section[0] < 0.) {
                continue;
            }
            let [x, z, ..] = hull.location_axis;
            let [vx, vz, ..] = hull.velocity;
            if let Some(path) = crate::interaction::course::estimate(
                map,
                [x, z].map(f64::from),
                [vx, vz].map(f64::from),
            ) {
                let [u, v] = path.current;
                *course = [u as f32, v as f32, path.seconds as f32, path.body as f32];
                active = true;
            }
        }
        active
    }
}
