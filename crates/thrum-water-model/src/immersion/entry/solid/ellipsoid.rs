use super::super::{PI, Vector, WaterError, cross, dot};
use super::TranslatingSolid;
use std::array::from_fn;

fn unit(a: Vector) -> Option<Vector> {
    let d = dot(a, a).sqrt();
    d.is_normal().then(|| a.map(|v| v / d))
}

impl TranslatingSolid {
    /// A closed approximation to an ellipsoid. Supply a right-handed
    /// triple of world half-axes in metres. The two polar vertices
    /// touch the exact top and bottom even when tilted. The mass in kg
    /// is independent of the number of latitude bands.
    ///
    /// # Errors
    /// Requires finite independent axes, 3 to 64 bands and valid
    /// initial conditions as for [`Self::new`].
    pub fn ellipsoid(
        axes: [[f64; 3]; 3],
        bands: u16,
        mass: f64,
        centre: [f64; 3],
        velocity: [f64; 3],
    ) -> Result<Self, WaterError> {
        let [a, b, c] = axes;
        let err = || {
            WaterError::new(
                "ellipsoid",
                "expected 3 to 64 bands and a right-handed basis",
            )
        };
        if !(3..=64).contains(&bands) || dot(a, cross(b, c)) <= 0. {
            return Err(err());
        }
        // Rotate the sampling sphere so that a pole maximizes world y
        // after the linear map. This leaves the actual ellipsoid alone.
        let up = unit([a[1], b[1], c[1]]).ok_or_else(err)?;
        let east = unit(cross(
            up,
            if up[2].abs() < 0.8 {
                [0., 0., 1.]
            } else {
                [1., 0., 0.]
            },
        ))
        .ok_or_else(err)?;
        let north = cross(east, up);
        let sectors = bands * 2;
        let point = |i: u16, j: u16| {
            let (s, k) = if i == 0 {
                (-1., 0.)
            } else if i == bands {
                (1., 0.)
            } else {
                (PI * (f64::from(i) / f64::from(bands) - 0.5)).sin_cos()
            };
            let (z, x) = (PI * f64::from(j % sectors) / f64::from(bands)).sin_cos();
            let [u, v, w]: Vector = from_fn(|m| s * up[m] + k * (x * east[m] + z * north[m]));
            from_fn(|m| a[m] * u + b[m] * v + c[m] * w)
        };
        let mut faces = Vec::with_capacity(usize::from((bands - 1) * 2 * sectors));
        for i in 0..bands {
            for j in 0..sectors {
                let (p, q, r, t) = (
                    point(i, j),
                    point(i + 1, j),
                    point(i, j + 1),
                    point(i + 1, j + 1),
                );
                if i > 0 {
                    faces.push([p, q, r]);
                }
                if i + 1 < bands {
                    faces.push([r, q, t]);
                }
            }
        }
        Self::new(faces, mass, centre, velocity)
    }
}
