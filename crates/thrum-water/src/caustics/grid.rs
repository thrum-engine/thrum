//! Common caustic projection grid, resolution schedule and snapped origin.
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
pub(super) const SIDE: u32 = 512;
pub(super) const RUNGS: u32 = 13;
pub(super) const HALF_RESOLUTION_START: u32 = 7;
pub(super) const QUARTER_RESOLUTION_START: u32 = 9;
pub(super) const BORDER_CELLS: u32 = 16;

pub(super) fn grid_scale(rung: u32, cell_scale: u32) -> u32 {
    let rung_scale =
        u32::from(rung >= HALF_RESOLUTION_START) + u32::from(rung >= QUARTER_RESOLUTION_START);
    rung_scale.max(cell_scale)
}

pub(super) fn window_origin(eye: Vec3, view_proj: Mat4, level: f32, span: f32) -> [f32; 2] {
    // The reverse-Z far point also gives a direction at infinite far (w = 0).
    let far = view_proj.inverse() * Vec4::W;
    let ray = (far.truncate() - eye * far.w).normalize_or_zero();
    // The local wave height and the focused light fade together across
    // the outer eighth (caustic_border). Keep the eye in the full-strength
    // part even when the snap moves the window another step ahead.
    let step = 4.0 * span / 512.0;
    let reach = span * 0.375 - step;
    let hit = if ray.y == 0.0 {
        reach
    } else {
        ((level - eye.y) / ray.y).clamp(0.0, reach)
    };
    // At grazing angles a tiny tilt can move the hit across the whole window.
    // Keep looking ahead at the horizon. Ease back to the hit as the ray rises
    // or falls by one border width over half a window.
    let t = (4.0 * ray.y.abs()).min(1.0);
    let ahead = reach + (hit - reach) * t * t * (3.0 - 2.0 * t);
    let focus = eye + ray * ahead;
    // An integral step of the coarsest grid preserves the nodes of all rungs.
    [focus.x, focus.z].map(|axis| ((axis - span * 0.5) / step).floor() * step)
}

pub(super) fn grid(device: &thrum_render::runtime::PipelineDevice, side: u32) -> wgpu::Buffer {
    let indices: Vec<_> = (0..side)
        .flat_map(|z| {
            (0..side).flat_map(move |x| {
                let origin = z * (side + 1) + x;
                let next = origin + side + 1;
                [origin, origin + 1, next, next, origin + 1, next + 1]
            })
        })
        .collect();
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("water caustic grid"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    })
}
