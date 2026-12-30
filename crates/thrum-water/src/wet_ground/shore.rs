//! Sea and basin shore rows packed into the existing wetness field.
//! Heights are static. Only body rows and connectivity need tick uploads.

use crate::map_gpu::BODY_LIMIT;
use thrum_water_model::{BodyKind, Map};

/// The map lattice's position in the wetness atlas.
#[derive(Clone, Debug)]
pub(super) struct ShoreLayout {
    dynamic: usize,
    cells: usize,
    revision: Option<u64>,
    wave_heights: [f32; 4],
}

const BODY_ROWS: usize = 1 + BODY_LIMIT;

impl ShoreLayout {
    pub(super) fn new(dynamic: usize, map: &Map, wave_heights: [f32; 4]) -> Self {
        Self {
            dynamic,
            cells: map.bed().heights().len(),
            wave_heights,
            revision: None,
        }
    }
    pub(super) fn dynamic(&self) -> usize {
        self.dynamic
    }

    pub(super) fn row_count(&self) -> usize {
        BODY_ROWS + self.cells.div_ceil(4)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "shore rows store GPU metres and admitted atlas addresses"
    )]
    pub(super) fn write(&mut self, rows: &mut [[f32; 4]], map: &Map, margins: &[f64]) -> bool {
        let (origin, spacing, size) = map.bed().lattice();
        let bodies = (0..BODY_LIMIT).map_while(|id| map.body(id));
        let count = bodies.clone().count();
        if self.cells != map.bed().heights().len()
            || rows[4].map(f32::to_bits)
                != [
                    origin[0] as f32,
                    origin[1] as f32,
                    spacing as f32,
                    size[0] as f32,
                ]
                .map(f32::to_bits)
            || rows[5][0].to_bits() != (size[1] as f32).to_bits()
            || margins.len() < count
            || margins[..count]
                .iter()
                .any(|&margin| !margin.is_finite() || margin < 0.0)
            || !supports_shore_map(map)
        {
            return false;
        }
        let profile = map.profile();
        let heights = self.wave_heights;
        let start = self.dynamic;
        let mut highest_wet_edge = f32::NEG_INFINITY;
        let (records, masks) = rows.split_at_mut(start + BODY_ROWS);
        records[start + 1..].fill([0.0; 4]);
        let changed = self.revision != Some(map.spatial_revision());
        let masks = &mut masks[..self.cells.div_ceil(4)];
        if changed {
            masks.fill([0.0; 4]);
        }
        for (id, (body, &margin)) in bodies.zip(margins).enumerate() {
            let kind = match body.kind {
                BodyKind::Sea => 1.0,
                BodyKind::Basin { .. } => 2.0,
                _ => continue,
            };
            let significant_height = body
                .gains
                .iter()
                .zip(heights)
                .map(|(&gain, height)| (gain * f64::from(height)).powi(2))
                .sum::<f64>()
                .sqrt();
            let swash = (profile.swash_ratio * significant_height).min(profile.margin_height);
            let row = [
                (body.level + body.stage.value) as f32,
                swash as f32,
                margin as f32,
                kind,
            ];
            records[start + 1 + id] = row;
            highest_wet_edge = highest_wet_edge.max(row[0] + row[1] + row[2]);
            if changed {
                let bit = f32::from(1_u16 << id);
                for (pack, origins) in masks.iter_mut().zip(map.support_origins(id).chunks(4)) {
                    for (mask, origin) in pack.iter_mut().zip(origins) {
                        if origin.is_some() {
                            *mask += bit;
                        }
                    }
                }
            }
        }
        records[start] = [
            count as f32,
            profile.margin_height as f32,
            (start + BODY_ROWS) as f32,
            highest_wet_edge,
        ];
        self.revision = Some(map.spatial_revision());
        true
    }
}

pub(super) fn supports_shore_map(map: &Map) -> bool {
    map.body(BODY_LIMIT).is_none()
        && map.flow_bands().is_none()
        && (0..BODY_LIMIT)
            .map_while(|id| map.body(id))
            .all(|body| !matches!(body.kind, BodyKind::Chart(_)))
}
