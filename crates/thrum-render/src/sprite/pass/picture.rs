//! Sparse picture-local overrides for retained world rows.

use super::{
    cooked::{FrameTable, Missing},
    packing::{pack, write_rows},
};
use crate::records::SpriteRow as GpuRow;
use crate::sprite::{
    geometry::{FrameInput, SpriteAppearanceChange, SpritePose, SpriteRow},
    picture::SpriteFrameStats,
    world::{SpriteWorld, WorldRow, valid_colour},
};

/// Only these buffers are writable while a picture applies temporary overrides.
pub(super) struct WorldUpload<'a> {
    pub(super) queue: &'a wgpu::Queue,
    pub(super) buffer: &'a wgpu::Buffer,
    pub(super) rows: &'a mut [GpuRow],
    pub(super) capacity: usize,
}

#[derive(Default)]
pub(super) struct PictureRows {
    rows: Vec<Option<PictureRow>>,
    slots: Vec<u32>,
    next: Vec<u32>,
    /// Slots whose packed row changed in this picture, written in runs.
    dirty: Vec<u32>,
    serial: u64,
}

#[derive(Clone, Copy)]
struct PictureRow {
    serial: u64,
    art: Option<WorldArt>,
}

#[derive(Clone, Copy)]
pub(super) struct WorldArt {
    pub(super) input: Result<FrameInput, Missing>,
    row: SpriteRow,
    pose: Option<SpritePose>,
    scale: [f32; 2],
    offset: [f32; 2],
    turn: Option<f32>,
}

impl WorldArt {
    pub(super) fn pack(self, previous: SpritePose) -> Option<GpuRow> {
        let mut gpu = pack(self.input.ok()?, self.row, self.pose.unwrap_or(previous));
        gpu.picture_scale = self.scale;
        gpu.picture_offset = self.offset;
        if let Some(turn) = self.turn {
            // Both endpoints turn together: the interpolated delta is unchanged.
            gpu.rotation = add_turn(gpu.rotation, turn);
        }
        Some(gpu)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "one normalized turn fits in f32 GPU radians"
)]
fn add_turn(rotation: f32, turn: f32) -> f32 {
    ((f64::from(rotation) + f64::from(turn)) % std::f64::consts::TAU) as f32
}

impl PictureRows {
    pub(super) fn world_art(
        &self,
        frames: FrameTable<'_>,
        slot: u32,
        row: &WorldRow,
    ) -> Option<WorldArt> {
        if let Some(Some(picture)) = self.rows.get(slot as usize) {
            return picture.art;
        }
        Some(WorldArt {
            input: frames.resolve(row.current),
            row: row.current,
            pose: None,
            scale: [1.0; 2],
            offset: [0.0; 2],
            turn: None,
        })
    }

    pub(super) fn apply_appearance(
        &mut self,
        frames: FrameTable<'_>,
        world: &SpriteWorld,
        changes: &[SpriteAppearanceChange],
        repack_world: bool,
        mut upload: WorldUpload<'_>,
        stats: &mut SpriteFrameStats,
    ) {
        if changes.is_empty() && self.slots.is_empty() {
            return;
        }
        let serial = self.serial.wrapping_add(1);
        self.serial = serial;
        for change in changes {
            let slot = change.slot as usize;
            let Some(base) = world.appearance_target(change).filter(|_| {
                change.tint.is_none_or(valid_colour)
                    && change.turn.is_none_or(f32::is_finite)
                    && change.flash.is_none_or(valid_colour)
                    && change.pose.is_none_or(|pose| {
                        pose.position.iter().all(|axis| axis.is_finite())
                            && pose.scale.into_iter().all(f32::is_finite)
                            && pose.rotation.is_finite()
                    })
                    && change
                        .scale_multiplier
                        .into_iter()
                        .flatten()
                        .all(f32::is_finite)
                    && change
                        .pivot_offset
                        .into_iter()
                        .flatten()
                        .all(f32::is_finite)
                    && !self
                        .rows
                        .get(slot)
                        .is_some_and(|row| row.is_some_and(|row| row.serial == serial))
            }) else {
                stats.dropped_appearance_changes =
                    stats.dropped_appearance_changes.saturating_add(1);
                continue;
            };
            // Scenes that never style a world row do not allocate override storage.
            if self.rows.is_empty() {
                self.rows.resize(upload.capacity, None);
                self.slots.reserve_exact(upload.capacity);
                self.next.reserve_exact(upload.capacity);
                self.dirty.reserve_exact(upload.capacity);
            }
            let art = (!change.hidden).then(|| {
                let mut row = base.current;
                if let Some(pose) = change.pose {
                    row.position = pose.position;
                    row.scale = pose.scale;
                    row.rotation = pose.rotation;
                }
                if let Some(frame) = change.frame {
                    row.sheet = frame.sheet;
                    row.frame = frame.frame;
                }
                if let Some(tint) = change.tint {
                    row.tint = tint;
                }
                if let Some(flash) = change.flash {
                    row.flash = flash;
                }
                let mut scale = change.scale_multiplier.unwrap_or([1.0; 2]);
                if change.flip_x {
                    scale[0] = -scale[0];
                }
                if change.flip_y {
                    scale[1] = -scale[1];
                }
                WorldArt {
                    input: frames.resolve(row),
                    row,
                    pose: change.pose,
                    scale,
                    offset: change.pivot_offset.unwrap_or([0.0; 2]),
                    turn: change.turn,
                }
            });
            self.rows[slot] = Some(PictureRow { serial, art });
            stats.appearance_changes = stats.appearance_changes.saturating_add(1);
            self.next.push(change.slot);
            if !repack_world {
                self.stage_picture_row(&mut upload, frames, change.slot, base);
            }
        }
        for index in 0..self.slots.len() {
            let slot = self.slots[index];
            let saved = &mut self.rows[slot as usize];
            if saved.is_some_and(|row| row.serial == serial) {
                continue;
            }
            *saved = None;
            if !repack_world && let Some(base) = world.live_row(slot) {
                self.stage_picture_row(&mut upload, frames, slot, base);
            }
        }
        std::mem::swap(&mut self.slots, &mut self.next);
        self.next.clear();
        self.write_picture_rows(&upload, stats);
    }

    /// Write the staged rows as one queue write for each run of adjacent
    /// slots, so a picture that changes N rows costs N row copies and a few
    /// writes, never N writes.
    fn write_picture_rows(&mut self, upload: &WorldUpload<'_>, stats: &mut SpriteFrameStats) {
        let dirty = &mut self.dirty;
        if dirty.is_empty() {
            return;
        }
        dirty.sort_unstable();
        let mut first = dirty[0] as usize;
        let mut end = first + 1;
        for &slot in &dirty[1..] {
            let slot = slot as usize;
            if slot != end {
                stats.world_upload_bytes +=
                    write_rows(upload.queue, upload.buffer, upload.rows, first, end);
                first = slot;
            }
            end = slot + 1;
        }
        stats.world_upload_bytes +=
            write_rows(upload.queue, upload.buffer, upload.rows, first, end);
        stats.world_upload_rows += u32::try_from(dirty.len()).unwrap_or(u32::MAX);
        dirty.clear();
    }

    fn stage_picture_row(
        &mut self,
        upload: &mut WorldUpload<'_>,
        frames: FrameTable<'_>,
        slot: u32,
        base: &WorldRow,
    ) {
        let Some(row) = self
            .world_art(frames, slot, base)
            .and_then(|art| art.pack(base.previous))
        else {
            return;
        };
        let index = slot as usize;
        if bytemuck::bytes_of(&row) != bytemuck::bytes_of(&upload.rows[index]) {
            upload.rows[index] = row;
            self.dirty.push(slot);
        }
    }
}
