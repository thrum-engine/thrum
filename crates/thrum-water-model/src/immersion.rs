//! Water pressure on a moving, outward-wound triangle surface.
//! The caller owns the solid and its integration. There is no contact cache.
mod displacement;
use displacement::Flux;
pub use displacement::SweptVolume;
mod entry;
use crate::{GRAVITY, Surface, WATER_DENSITY};
pub use entry::{EntryEnd, EntryLoad, EntryPoint, TranslatingSolid, WaterEntry, WaterHull};
use std::array::from_fn;

type Vector = [f64; 3];

/// Rigid velocity field for the current force evaluation, in world axes.
#[derive(Clone, Copy, Debug, Default)]
pub struct BodyMotion {
    /// World point about which torque is wanted, in metres.
    pub centre: [f64; 3],
    /// World velocity of that point, in metres per second.
    pub velocity: [f64; 3],
    /// Angular velocity, in radians per second.
    pub angular: [f64; 3],
}

/// Pressure integrated over wet faces of one body. Sum the faces about
/// the same centre. Hydrostatic pressure is included only in the total
/// force and torque, never in the power available for spray.
#[derive(Clone, Copy, Debug, Default)]
pub struct WaterLoad {
    /// Force on the solid, in newtons.
    pub force: [f64; 3],
    /// Moment on the solid about the supplied centre, in newton metres.
    pub torque: [f64; 3],
    /// Part of the force due to motion through the water, in newtons.
    pub dynamic: [f64; 3],
    /// Relative mechanical energy lost to water per second, in watts.
    pub dissipation: f64,
    /// Submerged area in square metres.
    pub wet_area: f64,
    // Closing a clipped shell with a horizontal plane gives minus the
    // signed vertical area of the wet faces. The underside moment is
    // also used for the free heave approximation.
    waterplane: f64,
    vertical_area: f64,
    moving: Pressure,
    vertical: Pressure,
    flow: [Flux; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Pressure {
    weight: f64,
    mean: [f64; 3],
    spread: [f64; 3],
}

impl Pressure {
    // Centred moments keep small footprints precise far from the origin.
    fn add(&mut self, place: Vector, weight: f64) {
        if weight > 0. {
            let delta = offset(place, self.mean);
            let [x, _, z] = delta;
            let share = weight / (self.weight + weight);
            self.mean = along(self.mean, delta, share);
            self.spread = along(self.spread, [x * x, x * z, z * z], self.weight * share);
            self.weight += weight;
        }
    }

    fn covariance(&self) -> Vector {
        if self.weight > 0. {
            self.spread.map(|v| v / self.weight)
        } else {
            [0.; 3]
        }
    }
}

fn offset(a: Vector, b: Vector) -> Vector {
    from_fn(|i| a[i] - b[i])
}

fn along(a: Vector, b: Vector, factor: f64) -> Vector {
    from_fn(|i| a[i] + b[i] * factor)
}

fn cross([x, y, z]: Vector, [u, v, w]: Vector) -> Vector {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[derive(Clone, Copy)]
struct Corner {
    arm: Vector,
    head: f64,
}

impl Corner {
    fn edge(self, other: Self) -> Self {
        let t = self.head / (self.head - other.head);
        Self {
            arm: along(self.arm, offset(other.arm, self.arm), t),
            head: 0.,
        }
    }
}

impl WaterLoad {
    /// Location of the resultant moving load, weighted by the magnitude
    /// of dynamic pressure. Opposing forces may give a non-zero torque.
    #[must_use]
    pub fn pressure_centre(&self) -> Option<[f64; 3]> {
        (self.moving.weight > 0.).then_some(self.moving.mean)
    }

    /// Horizontal covariance of the moving pressure in square metres,
    /// ordered xx, xz, zz. Zero when no momentum is being exchanged.
    #[must_use]
    pub fn pressure_spread(&self) -> [f64; 3] {
        self.moving.covariance()
    }

    /// Add the wet portion of a triangle in world metres. Supply the
    /// water at world x/z `at` and use the same motion for adjoining faces.
    /// The answer's slope clips the triangle and its velocity sets the
    /// relative flow. A dry answer or zero-area face contributes nothing.
    /// Use a closed outward mesh for buoyancy. An open face only feels
    /// pressure on its outward side. Subdivide across changes of water body,
    /// depth or velocity which a single local tangent cannot represent.
    pub fn add_face(
        &mut self,
        motion: BodyMotion,
        points: [[f64; 3]; 3],
        at: [f64; 2],
        surface: &Surface,
    ) {
        self.load_face(motion, points, at, surface);
    }

    fn load_face(
        &mut self,
        motion: BodyMotion,
        points: [Vector; 3],
        at: [f64; 2],
        surface: &Surface,
    ) -> Option<[Corner; 2]> {
        if !surface.wet {
            return None;
        }
        let water = surface.sample;
        let [a, b, c] = points.map(|p| Corner {
            arm: offset(p, motion.centre),
            head: (water.height - p[1])
                + (p[0] - at[0]) * water.slope[0]
                + (p[2] - at[1]) * water.slope[1],
        });
        if a.head <= 0. && b.head <= 0. && c.head <= 0. {
            return None;
        }
        let area = cross(offset(b.arm, a.arm), offset(c.arm, a.arm));
        let twice = dot(area, area).sqrt();
        if !twice.is_normal() {
            return None;
        }
        let normal = area.map(|x| x / twice);
        let relative = offset(motion.velocity, water.velocity);
        let mut integrate = |tri| self.triangle(motion, normal, relative, tri);
        // Keep winding by rotating to the single wet or dry corner.
        let wet = [a.head > 0., b.head > 0., c.head > 0.];
        if wet == [true; 3] {
            integrate([a, b, c]);
            return None;
        }
        let [tip, p, q] = if wet[0] == wet[1] {
            [c, a, b]
        } else if wet[1] == wet[2] {
            [a, b, c]
        } else {
            [b, c, a]
        };
        let l = tip.edge(p);
        let r = tip.edge(q);
        if tip.head > 0. {
            integrate([tip, l, r]);
        } else {
            integrate([l, p, q]);
            integrate([l, q, r]);
        }
        Some([l, r])
    }

    fn triangle(
        &mut self,
        motion: BodyMotion,
        normal: Vector,
        relative: Vector,
        [a, b, c]: [Corner; 3],
    ) {
        let area = 0.5 * dot(normal, cross(offset(b.arm, a.arm), offset(c.arm, a.arm)));
        if area <= 0. {
            return;
        }
        self.wet_area += area;
        self.waterplane -= area * normal[1];
        self.vertical_area += area * normal[1].min(0.).powi(2);
        // The symmetric three-point rule integrates linear hydrostatic
        // pressure and its quadratic first moment exactly. It also sees
        // rotation about a stationary centroid.
        let sum: Vector = from_fn(|i| a.arm[i] + b.arm[i] + c.arm[i]);
        let head = a.head + b.head + c.head;
        for corner in [a, b, c] {
            let arm: Vector = from_fn(|i| sum[i] / 6. + corner.arm[i] / 2.);
            let depth = head / 6. + corner.head / 2.;
            let velocity = along(relative, cross(motion.angular, arm), 1.);
            let speed = dot(velocity, normal);
            if speed != 0. {
                // Outward area times relative normal velocity (Yuksel,
                // House and Keyser, Wave Particles, equation 12).
                self.flow[usize::from(speed < 0.)].add(
                    along(motion.centre, arm, 1.),
                    depth,
                    speed * area / 3.,
                );
            }
            let approach = speed.max(0.);
            let static_head = GRAVITY * depth;
            let share = WATER_DENSITY * area / 3.;
            let mut load = share * static_head;
            if approach > 0. {
                // A free edge can throw a sheet and develop planing lift.
                // At depth blend towards the normal momentum flux alone.
                // This head ratio approximates the transition to deep flow.
                let front = 0.5 * approach * dot(velocity, velocity).sqrt();
                let submerged = 0.5 * approach * approach;
                let ventilated = front / (front + static_head).max(f64::MIN_POSITIVE);
                let pressure = share * (submerged + (front - submerged) * ventilated);
                self.dynamic = along(self.dynamic, normal, -pressure);
                self.dissipation += pressure * approach;
                self.moving.add(along(motion.centre, arm, 1.), pressure);
                load += pressure;
            }
            // The footprint of a vertical reaction follows the pressure
            // on the supporting faces. Drag on a vertical wall cannot
            // move the whole weight of a floating shell onto its bow.
            self.vertical
                .add(along(motion.centre, arm, 1.), load * normal[1].abs());
            self.force = along(self.force, normal, -load);
            self.torque = along(self.torque, cross(arm, normal), -load);
        }
    }
}

#[cfg(test)]
mod tests;
