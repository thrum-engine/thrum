//! Prepare geometry and the dominant heave mode once per mass distribution.
use super::{BodyMotion, Heave, Surface, Vector, WaterError, WaterLoad, along, cross, offset};

/// An outward-wound, closed shell for an externally integrated rigid body.
/// Reuse between bodies with the same geometry, mass and centre of mass.
/// Use [`WaterLoad::add_face`] directly when a single incident plane is
/// insufficient or a body has internal joints.
#[derive(Debug)]
pub struct WaterHull {
    pub(super) faces: Vec<[Vector; 3]>,
    pub(super) mass: f64,
    pub(super) heave: Heave,
    pub(super) radius: f64,
    pub(super) low: f64,
    pub(super) high: f64,
}

impl WaterHull {
    /// Vertices in metres relative to the centre of mass, y up at rest.
    /// Mass in kg. Winding and closure are the caller's responsibility.
    ///
    /// # Errors
    /// Requires a positive mass, finite vertices, positive vertical
    /// extent and positive upward projected area.
    pub fn new(faces: Vec<[[f64; 3]; 3]>, mass: f64) -> Result<Self, WaterError> {
        let vertices = faces.iter().flatten();
        let finite = vertices
            .clone()
            .flatten()
            .copied()
            .chain([mass])
            .all(f64::is_finite);
        let low = vertices.clone().map(|x| x[1]).fold(f64::INFINITY, f64::min);
        let high = vertices.map(|x| x[1]).fold(f64::NEG_INFINITY, f64::max);
        if !finite || mass <= 0. || high <= low || !(high - low).is_normal() {
            return Err(WaterError::new("solid", "invalid shell or mass"));
        }
        let heave = Heave::for_shell(&faces, mass, low, high);
        let area: f64 = faces
            .iter()
            .map(|&[a, b, c]| 0.5 * cross(offset(b, a), offset(c, a))[1].max(0.))
            .sum();
        let radius = (area / std::f64::consts::PI).sqrt();
        if !radius.is_normal() {
            return Err(WaterError::new("solid", "expected positive projected area"));
        }
        Ok(Self {
            faces,
            mass,
            heave,
            radius,
            low,
            high,
        })
    }

    /// Radius of a disk of the same horizontal projected area at rest.
    #[must_use]
    pub fn radius(&self) -> f64 {
        self.radius
    }

    /// Load about the centre of mass. `axes` are the three body unit axes
    /// in world coordinates. `at` is the world x/z of the surface sample.
    /// Apply both force and torque for this step, with gravity separately.
    /// The free-heave approximation uses the upright waterplane and acts
    /// through the mass centre. Face pressures follow the current pose.
    #[must_use]
    pub fn load(
        &self,
        motion: BodyMotion,
        axes: [[f64; 3]; 3],
        at: [f64; 2],
        surface: &Surface,
    ) -> WaterLoad {
        let mut load = WaterLoad::default();
        if surface.wet {
            let [u, v, w] = axes;
            for &face in &self.faces {
                let triangle =
                    face.map(|[x, y, z]| along(along(along(motion.centre, u, x), v, y), w, z));
                load.add_face(motion, triangle, at, surface);
            }
            self.heave.react(
                &mut load,
                self.mass,
                motion.velocity[1] - surface.sample.velocity[1],
            );
        }
        load
    }
}
