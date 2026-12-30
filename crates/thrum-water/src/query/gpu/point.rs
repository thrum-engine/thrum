//! Packed station record shared by query dispatch and the coarse plan.
use super::super::points::QueryPoint;
use crate::map_gpu::MapGpu;
use bytemuck::{Pod, Zeroable};
use thrum_water_model::Map;

pub(super) const GROUP_WIDTH: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Point {
    pub(super) position: [f32; 2],
    pub(super) radius: f32,
    pub(super) dt: f32,
    pub(super) level_current_bed: [f32; 4],
    pub(super) slope: [f32; 2],
    pub(super) body: u32,
    pub(super) flags: u32,
    pub(super) gains: [f32; 4],
    pub(super) dent: [f32; 4],
    pub(super) surf_stage: [f32; 4],
    pub(super) fine_bounds: [i32; 4],
    pub(super) coarse_grid: [i32; 4],
    pub(super) carry: [f32; 4],
    pub(super) track: [f32; 4],
    pub(super) current_gradient: [f32; 4],
    pub(super) track_gradient: [f32; 4],
}

impl Point {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "query inputs use GPU metres and bounded body indices"
    )]
    pub(super) fn new(point: &QueryPoint, dt: f64, map: &Map, gpu_map: Option<&MapGpu>) -> Self {
        let world = point.position.map(f64::from);
        let mut input = Self {
            position: point.position,
            radius: point.radius,
            dt: dt as f32,
            body: u32::MAX,
            ..Self::zeroed()
        };
        let sample = map.sample(world);
        if let Some(bed) = sample.map_or_else(
            || map.hollow_bed_at(world).or_else(|| map.bed().height(world)),
            |row| row.bed,
        ) {
            input.flags = 1;
            input.level_current_bed[3] = bed as f32;
        }
        if let Some(sample) = sample {
            let row = sample.row;
            input.body = sample.body as u32;
            input.level_current_bed[..3].copy_from_slice(&[
                row.level as f32,
                row.current[0] as f32,
                row.current[1] as f32,
            ]);
            input.slope = map
                .level_slope(sample.body, world)
                .map(|slope| slope as f32);
            input.gains = row.gains.map(|gain| gain as f32);
            if let Some(gpu) = gpu_map {
                let (track, [current_gradient, track_gradient]) =
                    gpu.query_track(sample.body, world, row.current, map, |point| {
                        map.supported_row(sample.body, point).current
                    });
                input.track = track;
                input.current_gradient = current_gradient;
                input.track_gradient = track_gradient;
            }
            input.surf_stage[0] = map.body(sample.body).expect("sampled body").stage.value as f32;
        }
        input
    }
}
