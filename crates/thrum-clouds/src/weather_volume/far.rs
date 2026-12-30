//! Air-frame bins and packed density for distant heaped clouds.
use super::{
    cell_shapes::CellShapes,
    geometry,
    keys::Keys,
    layout::{FAR_HEADER_WORDS, VIEW_FIXED_WORDS},
    profiles::profile_mips,
};
use crate::{Error, RowStamp, weather::rows::resolve_type};
use thrum_cloud_model::{Field, Profile, Type};

#[cfg(test)]
mod tests;

const GRID: u32 = 112;
const BIN_METRES: f64 = 4096.0;
const CENTRE_INCREMENT: f64 = 16_384.0;

pub(super) struct Far {
    origin: [f64; 2],
    stamps: Option<[RowStamp; 2]>,
    offsets: [u32; 2],
    words: Vec<geometry::Word>,
    capacity: usize,
    apron: f64,
}

impl Far {
    pub(super) fn new(capacity: usize, apron: f64) -> Self {
        Self {
            origin: [0.0; 2],
            stamps: None,
            offsets: [0; 2],
            words: Vec::new(),
            capacity,
            apron,
        }
    }

    pub(super) fn upload(
        &mut self,
        queue: &wgpu::Queue,
        buffer: &wgpu::Buffer,
        field: &Field,
        model: Profile,
        keys: &Keys,
        air: [f64; 2],
    ) -> Result<u64, Error> {
        let origin = air.map(|axis| {
            (axis / CENTRE_INCREMENT).floor() * CENTRE_INCREMENT - f64::from(GRID / 2) * BIN_METRES
        });
        let stamps = keys.published();
        if self.stamps.is_some_and(|old| {
            old.into_iter().zip(stamps).all(|(a, b)| same_weather(a, b))
                && crate::weather::rows::same_origin(self.origin, origin)
        }) {
            return Ok(0);
        }

        self.stamps = None;
        self.words.clear();
        self.words.push([0; 4]);
        let region = geometry::Region {
            pitch: model.pitch,
            spacing: BIN_METRES,
            size: [GRID; 2],
            origin,
            bin_width: BIN_METRES,
            sampled_centres: false,
            height_origin: 0.0,
            apron: self.apron,
        };
        let mut offsets = [0; 2];
        for (slot, stamp) in stamps.into_iter().enumerate() {
            offsets[slot] = if slot == 1 && same_weather(stamps[0], stamp) {
                offsets[0]
            } else {
                // Plumes have no spheres to keep.
                let shapes = &mut CellShapes::default();
                geometry::append(
                    &mut self.words,
                    self.capacity,
                    field,
                    shapes,
                    &region,
                    stamp,
                )?
                .offset
            };
        }
        let mip_offset = u32::try_from(self.words.len())
            .map_err(|_| Error::DeviceLimit("far cloud profile offset"))?;
        let packed = profile_mips();
        let mip_words = &packed.words;
        if mip_words.len() > self.capacity - self.words.len() {
            return Err(Error::DeviceLimit("far cloud density profiles"));
        }
        self.words.extend_from_slice(mip_words);
        self.words[0][0] = mip_offset;
        self.words[0][1] = mip_offset + packed.occupancy;
        queue.write_buffer(
            buffer,
            (VIEW_FIXED_WORDS * size_of::<geometry::Word>()) as u64,
            bytemuck::cast_slice(&self.words),
        );
        self.origin = origin;
        self.offsets = offsets;
        self.stamps = Some(stamps);
        Ok(size_of_val(self.words.as_slice()) as u64)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "local metres and material uniforms"
    )]
    pub(super) fn header(
        &self,
        anchor: [f64; 2],
        types: &[Type],
        newer: f64,
    ) -> [geometry::Word; FAR_HEADER_WORDS] {
        let Some(stamps) = self.stamps else {
            return [[0; 4]; FAR_HEADER_WORDS];
        };
        let [a, b] = stamps.map(|stamp| resolve_type(types, stamp.parameters.kind));
        let [older, last] = stamps.map(|stamp| stamp.time);
        let lift = crate::noise::plume_lift(older + (last - older) * newer);
        // Column windows can have older stamps than the heaped keys.
        // A mixed type's base and depth interpolate within these bounds.
        // The small pad includes f32 packing of each column's height sum.
        let deck_bottom = types.iter().map(|t| t.base).fold(f64::INFINITY, f64::min) - 1.0;
        let deck_top = types
            .iter()
            .map(|t| t.base + t.depth[0])
            .fold(f64::NEG_INFINITY, f64::max)
            + 1.0;
        [
            [GRID, self.offsets[0], self.offsets[1], 0],
            [
                (self.origin[0] - anchor[0]) as f32,
                (self.origin[1] - anchor[1]) as f32,
                BIN_METRES as f32,
                self.apron as f32,
            ]
            .map(f32::to_bits),
            [a.base as f32, b.base as f32, 0.0, lift].map(f32::to_bits),
            [
                a.deck as f32,
                b.deck as f32,
                deck_bottom as f32,
                deck_top as f32,
            ]
            .map(f32::to_bits),
        ]
    }
}

fn same_weather(a: RowStamp, b: RowStamp) -> bool {
    a.time.to_bits() == b.time.to_bits()
        && a.parameters == b.parameters
        && a.procedural_share.to_bits() == b.procedural_share.to_bits()
}
