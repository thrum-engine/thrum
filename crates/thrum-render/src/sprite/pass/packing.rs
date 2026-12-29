//! Pack the same row format for retained, immediate and interface sprites.
use crate::records::SpriteRow as GpuRow;
use crate::sprite::geometry::{FrameInput, SpritePose, SpriteRow};

pub(super) fn write_rows(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    rows: &[GpuRow],
    first: usize,
    end: usize,
) -> usize {
    let bytes = bytemuck::cast_slice(&rows[first..end]);
    if !bytes.is_empty() {
        queue.write_buffer(buffer, (first * size_of::<GpuRow>()) as u64, bytes);
    }
    bytes.len()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "split f64 supplies two f32 components at the GPU boundary"
)]
pub(super) fn split([x, y]: [f64; 2]) -> [f32; 4] {
    let high = [x as f32, y as f32];
    [
        high[0],
        high[1],
        (x - f64::from(high[0])) as f32,
        (y - f64::from(high[1])) as f32,
    ]
}

pub(super) fn pack(input: FrameInput, row: SpriteRow, previous: SpritePose) -> GpuRow {
    let units = input.density;
    let [x, y] = row.scale.map(|scale| scale / units);
    let [old_x, old_y] = previous.scale.map(|scale| scale / units);
    let (rotation, delta) = angles(previous.rotation, row.rotation);
    GpuRow {
        current: split(row.position),
        previous: split(previous.position),
        scales: [old_x, old_y, x, y],
        rotation,
        rotation_delta: delta,
        frame: input.index,
        sheet: row.sheet,
        tint: row.tint,
        flash: row.flash,
        additive: row.additive,
        unlit: row.unlit,
        trim_from_pivot: input.offset,
        picture_scale: [1.0; 2],
        picture_offset: [0.0; 2],
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "one normalized turn fits in f32 GPU radians"
)]
fn angles(previous: f32, current: f32) -> (f32, f32) {
    let turn = std::f64::consts::TAU;
    let half = std::f64::consts::PI;
    let previous = f64::from(previous) % turn;
    let current = f64::from(current) % turn;
    let delta = (current - previous + half).rem_euclid(turn) - half;
    (previous as f32, delta as f32)
}
