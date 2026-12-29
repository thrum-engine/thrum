//! The scene's material table, and the rows of it that change while it runs.
//!
//! The table is made once, as long as the scene's list. A changed row is a
//! queue write into it, so no pipeline, bind group or scene is made again, and
//! the values ray hits shade with come from the same copy.

use crate::abi::{MATERIAL_BYTES, MaterialRecord, TextureClasses};
use crate::features::rays::DEFAULT_REFLECTION_COLOUR;

use super::{PreparedSynthetic, RenderError, storage_buffer};
use crate::resources::materials::{MaterialChanges, MaterialRows};

/// Grain textures are made on the first laid surface and retained thereafter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Patterns {
    Disabled,
    Available,
    Used,
}

pub(super) struct LiveMaterials {
    buffer: wgpu::Buffer,
    /// What the GPU table holds after the writes queued so far.
    uploaded: Vec<MaterialRecord>,
    changes: MaterialChanges,
    patterns: Patterns,
    classes: TextureClasses,
    /// The shaders were composed with light passing through surfaces.
    translucent: bool,
    view_sheet: bool,
}

impl LiveMaterials {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        materials: &[MaterialRecord],
        classes: TextureClasses,
        laid: bool,
        view_sheet: bool,
    ) -> Result<Box<Self>, RenderError> {
        let mut bytes = Vec::with_capacity(size_of_val(materials));
        let mut patterns = if laid {
            Patterns::Available
        } else {
            Patterns::Disabled
        };
        for material in materials {
            bytes.extend_from_slice(&pack(material, &classes, laid, view_sheet)?);
            if material.flags[0] & MaterialRecord::LAID != 0 {
                patterns = Patterns::Used;
            }
        }
        Ok(Box::new(Self {
            buffer: storage_buffer(
                device,
                queue,
                "synthetic materials",
                &bytes,
                size_of_val(materials) as u64,
            ),
            uploaded: materials.to_vec(),
            changes: MaterialChanges::new(materials.len()),
            patterns,
            translucent: materials.iter().any(transmits),
            classes,
            view_sheet,
        }))
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn needs_grains(&self) -> bool {
        self.patterns == Patterns::Used
    }

    pub(super) fn translucent(&self) -> bool {
        self.translucent
    }

    /// Linear colour a ray hit reflects with, before any image's mean.
    pub(super) fn base_color(&self, material: u32) -> [f32; 3] {
        self.uploaded
            .get(material as usize)
            .map_or(DEFAULT_REFLECTION_COLOUR, |material| {
                let [red, green, blue, _] = material.base_rgba;
                [red, green, blue]
            })
    }

    /// Radiance a ray hit gives off by itself, and whether that is a lamp's light.
    pub(super) fn emission(&self, material: u32) -> ([f32; 3], bool) {
        self.uploaded
            .get(material as usize)
            .map_or(([0.0; 3], false), |material| {
                let [red, green, blue, _] = material.emissive_cutoff;
                let lamp = material.flags[0] & MaterialRecord::LAMP != 0;
                ([red, green, blue], lamp)
            })
    }

    /// Queue the rows that changed, neighbours together. A row this preparation
    /// cannot shade goes back to its last valid value, and is counted.
    fn update(
        &mut self,
        queue: &wgpu::Queue,
        materials: &mut [MaterialRecord],
        recover: bool,
        sample: impl FnOnce(MaterialRows<'_>),
    ) -> Result<usize, RenderError> {
        if materials.len() != self.uploaded.len() {
            return Err(RenderError::MaterialTableCapacity);
        }
        let mut refused = 0;
        let laid = self.patterns != Patterns::Disabled;
        let changed = self
            .changes
            .collect(materials, recover, sample, |row, material| {
                let held = &mut self.uploaded[row];
                if material == held {
                    return false;
                }
                if pack(material, &self.classes, laid, self.view_sheet).is_err()
                    || (transmits(material) && !self.translucent)
                {
                    *material = *held;
                    refused += 1;
                    return false;
                }
                if material.flags[0] & MaterialRecord::LAID != 0 {
                    self.patterns = Patterns::Used;
                }
                *held = *material;
                true
            });
        for run in changed.chunk_by(|row, next| row + 1 == *next) {
            let rows = run[0]..run[0] + run.len();
            queue.write_buffer(
                &self.buffer,
                (rows.start * MATERIAL_BYTES) as u64,
                bytemuck::cast_slice(&self.uploaded[rows]),
            );
        }
        Ok(refused)
    }
}

/// Encode a row this single opaque closure can shade: lamp and weather flags, no images. Where the scene
/// has surfaces made by rule, the fields that then hold their numbers are theirs to check.
pub(super) fn pack(
    material: &MaterialRecord,
    classes: &TextureClasses,
    laid: bool,
    view_sheet: bool,
) -> Result<[u8; MATERIAL_BYTES], RenderError> {
    if material.flags[0] & MaterialRecord::VIEW != 0 {
        let [flags, slot, window, size] = material.flags;
        let sides = [size & 65535, size >> 16];
        if !view_sheet
            || flags != MaterialRecord::VIEW
            || slot as usize >= crate::monitor::MONITOR_SLOTS
            || window > 1
            || !sides
                .into_iter()
                .all(|side| (1..=crate::monitor::MONITOR_SIDE).contains(&side))
            || material.texture_layers != [0; 4]
            || transmits(material)
        {
            return Err(RenderError::UnsupportedSyntheticMaterial);
        }
        return Ok(material.pack(classes)?);
    }
    if laid && super::laid::sound(material) {
        let plain = MaterialRecord {
            texture_layers: [0; 4],
            transmission: MaterialRecord::default().transmission,
            ..*material
        };
        plain.pack(classes)?;
        return Ok(bytemuck::cast(*material));
    }
    let [flags, rest @ ..] = material.flags;
    if flags & !(MaterialRecord::LAMP | MaterialRecord::WEATHER) != 0
        || rest != [0; 3]
        || material.texture_layers != [0; 4]
    {
        return Err(RenderError::UnsupportedSyntheticMaterial);
    }
    Ok(material.pack(classes)?)
}

fn transmits(material: &MaterialRecord) -> bool {
    material.transmission[3] > 0.0
}

impl super::SyntheticScene {
    /// Make room for `spare` more materials while the scene runs. A spare row
    /// is a plain white one until the game samples its own.
    ///
    /// ```
    /// use thrum_render::synthetic::SyntheticScene;
    ///
    /// let mut scene = SyntheticScene::grid(1)?;
    /// let authored = scene.materials.len();
    /// scene.reserve_materials(32);
    /// assert_eq!(scene.materials.len(), authored + 32);
    /// # Ok::<(), thrum_render::error::RenderError>(())
    /// ```
    pub fn reserve_materials(&mut self, spare: usize) {
        self.materials
            .resize(self.materials.len() + spare, MaterialRecord::default());
    }
}

impl PreparedSynthetic {
    /// Upload the material rows that differ from the table on the GPU, and
    /// return how many were refused and put back.
    pub(crate) fn upload_materials(
        &mut self,
        queue: &wgpu::Queue,
        materials: &mut [MaterialRecord],
        recover: bool,
        sample: impl FnOnce(MaterialRows<'_>),
    ) -> Result<usize, RenderError> {
        self.live_materials
            .update(queue, materials, recover, sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_registered_sheet_takes_a_bounded_camera_row() {
        let classes = TextureClasses::defaults(&wgpu::Limits::default()).expect("one layer");
        let valid = [MaterialRecord::VIEW, 7, 1, 512 | (288 << 16)];
        let legal = |flags, sheet| {
            pack(
                &MaterialRecord {
                    flags,
                    ..MaterialRecord::default()
                },
                &classes,
                true,
                sheet,
            )
            .is_ok()
        };
        assert!(legal(valid, true));
        assert!(!legal(valid, false));
        for (field, wrong) in [
            (0, MaterialRecord::VIEW | MaterialRecord::LAID),
            (1, 8),
            (2, 2),
            (3, 512),
            (3, 512 << 16),
            (3, (513 << 16) | 512),
        ] {
            let mut bad = valid;
            bad[field] = wrong;
            assert!(!legal(bad, true));
        }
    }
}
