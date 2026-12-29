//! The spot a star paints and the bounds used to omit its daylight pass.
use crate::shaders::wgsl;

pub(super) const ANGULAR_SIGMA_DEGREES: f64 = 0.045;
pub(super) const PIXEL_SIGMA: f64 = 0.7;
pub(super) const MAX_CENTRE_NDC: f64 = 2.0;
pub(super) const RADIUS_SIGMAS: f64 = 4.0;
pub(super) const PIXEL_HALF_WIDTH: f64 = 0.5;

const SHADER: &str = concat!(
    wgsl!("atmosphere/geometry.wgsl"),
    "\n",
    wgsl!("synthetic/stars.wgsl")
);

pub(crate) fn shader_source() -> String {
    format!(
        "const ANGULAR_SIGMA_DEGREES: f32 = {ANGULAR_SIGMA_DEGREES:.12};\nconst PIXEL_SIGMA: f32 = {PIXEL_SIGMA:.12};\n\
             const MAX_CENTRE_NDC: f32 = {MAX_CENTRE_NDC:.1};\nconst RADIUS_SIGMAS: f32 = {RADIUS_SIGMAS:.1};\n\
             const PIXEL_HALF_WIDTH: f32 = {PIXEL_HALF_WIDTH:.1};\n{SHADER}",
    )
}
