//! Shared WGSL declarations requested by the maker's shader.

use crate::scan::Declared;

/// Smooth noise, for a file that asks for it. It is the engine's, so that a dissolve or a lava flow does
/// not begin with ten lines of it.
pub(super) const NOISE: &str = "
fn thrum_noise_corner(cell: vec3<i32>) -> f32 {
    var v = vec3<u32>(bitcast<vec3<u32>>(cell)) * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    return f32(v.x >> 8u) / 16777215.0;
}
fn thrum_noise(at: vec3<f32>) -> f32 {
    let floor_at = floor(at);
    let cell = vec3<i32>(floor_at);
    let within = at - floor_at;
    let s = within * within * (3.0 - 2.0 * within);
    var rows: array<f32, 4>;
    for (var row = 0; row < 4; row++) {
        let corner = cell + vec3<i32>(0, row & 1, row >> 1u);
        rows[row] = mix(thrum_noise_corner(corner), thrum_noise_corner(corner + vec3<i32>(1, 0, 0)), s.x);
    }
    return mix(mix(rows[0], rows[1], s.y), mix(rows[2], rows[3], s.y), s.z);
}
";

/// Which pixels show a surface that is seen through, for a file that asks. They are others in each picture, so
/// that the pictures laid over one another make a veil of it. `thrum_pixel` is set by each entry.
const VEIL: &str = "
var<private> thrum_pixel: vec2<f32>;
fn thrum_veil(share: f32) -> bool {
    return fract(52.9829189 * fract(dot(thrum_pixel, vec2(0.06711056, 0.00583715)))) < share;
}
";

/// The clocks and the file's own values as each entry of a 3D module sets them, declared after the file.
pub(super) fn private_values(declared: &Declared) -> String {
    let mut text = String::from(
        "\nstruct ThrumClocks { time: f32, scene_time: f32, }\nvar<private> thrum: ThrumClocks;\n",
    );
    if declared.inputs.is_some() {
        text.push_str("var<private> inputs: Inputs;\n");
    }
    if declared.noise {
        text.push_str(NOISE);
    }
    if declared.veil {
        text.push_str(VEIL);
    }
    text
}
