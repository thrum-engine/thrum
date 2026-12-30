//! Reused instance packing and sparse queue writes for the diagnostic.

use std::ops::Range;

use crate::abi::{self, InstanceRecord};

use crate::error::RenderError;

/// Work enqueued for one instance-table update. Bytes count payload sent to
/// the queue, not driver staging overhead or GPU transfer time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstanceUploadReport {
    /// Rows whose packed ABI bytes changed since the preceding submitted view.
    pub changed_rows: usize,
    /// Malformed presentation rows kept at their previously valid GPU value.
    pub dropped_invalid: usize,
    /// Queue write calls made for this update.
    pub writes: usize,
    /// Payload bytes enqueued, including unchanged rows in a full fallback.
    pub bytes: usize,
}

pub(super) fn storage_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    data: &[u8],
    capacity: u64,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: capacity,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | crate::device::draws::draw_witness_usage(),
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, data);
    buffer
}

const MAX_PARTIAL_WRITES: usize = 64;

/// Past the write budget, coalesce tied gaps only if each saves a write
/// for less than a KiB of extra traffic (five unchanged instance rows).
const SPLIT_TIE_BYTES: usize = 1024;

/// On a saturated, nearly continuous upload, save the queue calls if the
/// remaining holes cost at most 4% extra traffic and average at most 2 KiB per saved write.
const DENSE_BYTES_PER_WRITE: usize = 2048;
const DENSE_OVERHEAD_DIVISOR: usize = 25;

/// How many materials and authored meshes a row can name.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tables {
    pub(super) materials: u32,
    pub(super) meshes: u32,
}

pub(super) struct PackedInstances {
    pub(super) rows: Vec<InstanceRecord>,
    physical_to_slot: Vec<u32>,
    slot_to_physical: Vec<u32>,
    active_count: u32,
    override_base: u32,
    active_overrides: u32,
}

impl PackedInstances {
    pub(super) fn new(
        instances: &[InstanceRecord],
        tables: Tables,
        override_base: Option<u32>,
    ) -> Result<Self, RenderError> {
        let count =
            u32::try_from(instances.len()).map_err(|_| RenderError::InstanceTableCapacity)?;
        let override_base = override_base.unwrap_or(count);
        if override_base > count {
            return Err(RenderError::InstanceTableCapacity);
        }
        let mut physical_to_slot = Vec::with_capacity(instances.len());
        let mut active = [0; 2];
        for (partition, slots) in [0..override_base, override_base..count]
            .into_iter()
            .enumerate()
        {
            for allocated in [true, false] {
                for slot in slots.clone() {
                    let instance = &instances[slot as usize];
                    if instance.is_active() == allocated {
                        if allocated {
                            if instance.canonical() != (partition == 0) {
                                return Err(RenderError::InvalidInstanceIdentity);
                            }
                            active[partition] += 1;
                        }
                        physical_to_slot.push(slot);
                    }
                }
            }
        }
        let [active_count, active_overrides] = active;
        let mut slot_to_physical = vec![0; instances.len()];
        let mut rows = Vec::with_capacity(instances.len());
        for (physical, &slot) in physical_to_slot.iter().enumerate() {
            slot_to_physical[slot as usize] =
                u32::try_from(physical).map_err(|_| RenderError::InstanceTableCapacity)?;
            rows.push(validate_synthetic_instance(
                &instances[slot as usize],
                tables,
                slot,
            )?);
        }
        debug_assert_eq!(physical_to_slot.len(), count as usize);
        Ok(Self {
            rows,
            physical_to_slot,
            slot_to_physical,
            active_count,
            override_base,
            active_overrides,
        })
    }
    pub(super) fn set_cast_widths(&mut self, boxes: Option<&[super::CasterBox]>) {
        set_cast_widths(&mut self.rows, &self.physical_to_slot, boxes);
    }
}

/// Slot order and table size checked before any mesh, shadow or packed row can move.
#[derive(Clone, Copy)]
pub(super) struct InstanceEdits<'a> {
    instances: &'a [InstanceRecord],
    changed_slots: &'a [u32],
}

pub(super) struct InstanceUpload {
    buffer: wgpu::Buffer,
    packed: Vec<InstanceRecord>,
    dirty_physical: Vec<u32>,
    dirty_words: Vec<u64>,
    /// Reused scratch: gaps between dirty rows, then the ranges to write.
    gaps: Vec<u32>,
    runs: Vec<Range<u32>>,
    tables: Tables,
    instance_count: u32,
    physical_to_slot: Vec<u32>,
    slot_to_physical: Vec<u32>,
    active_slots: Vec<bool>,
    active_count: u32,
    override_base: u32,
    active_overrides: u32,
    two_sided: Vec<bool>,
    active_two_sided: usize,
}

impl InstanceUpload {
    pub(super) fn new(
        buffer: wgpu::Buffer,
        initial: PackedInstances,
        instances: &[InstanceRecord],
        tables: Tables,
        instance_count: u32,
    ) -> Self {
        let count = instance_count as usize;
        let active_slots = instances.iter().map(InstanceRecord::is_active).collect();
        let two_sided: Vec<bool> = instances
            .iter()
            .map(|instance| instance.is_active() && needs_two_sided(instance))
            .collect();
        let active_two_sided = two_sided.iter().filter(|&&value| value).count();
        Self {
            buffer,
            packed: initial.rows,
            dirty_physical: Vec::with_capacity(count * 2),
            dirty_words: vec![0; count.div_ceil(64)],
            gaps: Vec::with_capacity(count / 2),
            runs: Vec::with_capacity(MAX_PARTIAL_WRITES),
            tables,
            instance_count,
            physical_to_slot: initial.physical_to_slot,
            slot_to_physical: initial.slot_to_physical,
            active_slots,
            active_count: initial.active_count,
            override_base: initial.override_base,
            active_overrides: initial.active_overrides,
            two_sided,
            active_two_sided,
        }
    }

    pub(super) fn refresh_cast_widths(
        &mut self,
        queue: &wgpu::Queue,
        boxes: Option<&[super::CasterBox]>,
    ) {
        set_cast_widths(&mut self.packed, &self.physical_to_slot, boxes);
        if !self.packed.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.packed));
        }
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    /// The two compact ranges have a permanent boundary. An index from
    /// either range always addresses an owner of the same kind after churn.
    pub(super) fn draw_ranges(&self) -> impl Iterator<Item = Range<u32>> {
        [
            0..self.active_count,
            self.override_base..self.override_base + self.active_overrides,
        ]
        .into_iter()
        .filter(|range| !range.is_empty())
    }

    /// Camera contributions consume both partitions, with the same logical
    /// identity that motion and picking use after physical compaction.
    pub(super) fn drawn_rows(&self) -> impl Iterator<Item = (u32, &InstanceRecord)> {
        self.draw_ranges().flatten().map(move |physical| {
            let at = physical as usize;
            (self.physical_to_slot[at], &self.packed[at])
        })
    }

    pub(super) fn drawn_count(&self) -> u32 {
        self.active_count + self.active_overrides
    }

    pub(super) fn gap(&self) -> u32 {
        self.override_base - self.active_count
    }

    pub(super) fn visible_part(&self, physical: u32, audience: u8) -> Option<u32> {
        let row = self.packed.get(physical as usize)?;
        (row.audience() & audience != 0).then_some(row.part().slot())
    }

    /// The prefix eligible for shadows, lamps, TLAS and the portable scene tree.
    pub(super) fn active_count(&self) -> u32 {
        self.active_count
    }

    /// Canonical rows in the physical order seen by ray and lamp consumers.
    pub(super) fn active_rows(&self) -> impl Iterator<Item = (u32, &InstanceRecord)> {
        self.physical_to_slot[..self.active_count as usize]
            .iter()
            .copied()
            .zip(&self.packed)
    }

    /// The rows as the device has them, and the one each slot holds.
    pub(super) fn placed_rows(&self) -> (&[InstanceRecord], &[u32]) {
        (&self.packed, &self.slot_to_physical)
    }

    pub(super) fn two_sided_count(&self) -> usize {
        self.active_two_sided
    }

    /// Each logical slot's current physical row.
    pub(super) fn slot_to_physical(&self) -> &[u32] {
        &self.slot_to_physical
    }

    pub(super) fn edits<'a>(
        &self,
        instances: &'a [InstanceRecord],
        changed_slots: &'a [u32],
    ) -> Result<InstanceEdits<'a>, RenderError> {
        if instances.len() != self.instance_count as usize {
            return Err(RenderError::InstanceCountMismatch);
        }
        if changed_slots
            .last()
            .is_some_and(|&last| last >= self.instance_count)
            || changed_slots.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(RenderError::InvalidInstanceUpdate);
        }
        Ok(InstanceEdits {
            instances,
            changed_slots,
        })
    }

    /// The mesh choice and its packed row must agree on which edits are valid.
    pub(super) fn accepted_row(&self, slot: u32, row: &InstanceRecord) -> Option<InstanceRecord> {
        if row.is_active() && row.canonical() != (slot < self.override_base) {
            return None;
        }
        validate_synthetic_instance(row, self.tables, slot).ok()
    }

    pub(super) fn replace(
        &mut self,
        queue: &wgpu::Queue,
        edits: InstanceEdits<'_>,
        boxes: Option<&[super::CasterBox]>,
    ) -> InstanceUploadReport {
        let InstanceEdits {
            instances,
            changed_slots,
        } = edits;
        self.dirty_physical.clear();
        let mut changed_rows = 0;
        let mut dropped_invalid = 0;
        for &slot in changed_slots {
            let index = slot as usize;
            let Some(mut record) = self.accepted_row(slot, &instances[index]) else {
                dropped_invalid += 1;
                continue;
            };
            let old = self.slot_to_physical[index];
            let active = record.is_active();
            set_cast_width(&mut record, super::caster_box(boxes, index).cast_width);
            let physical = if self.active_slots[index] == active {
                if bytemuck::bytes_of(&self.packed[old as usize]) == bytemuck::bytes_of(&record) {
                    continue;
                }
                old
            } else {
                self.active_slots[index] = active;
                self.move_to_boundary(slot, old, active)
            };
            let two_sided = active && needs_two_sided(&record);
            self.active_two_sided -= usize::from(self.two_sided[index]);
            self.active_two_sided += usize::from(two_sided);
            self.two_sided[index] = two_sided;
            self.packed[physical as usize] = record;
            self.dirty_physical.push(physical);
            changed_rows += 1;
        }
        if changed_rows == 0 {
            return InstanceUploadReport {
                changed_rows,
                dropped_invalid,
                writes: 0,
                bytes: 0,
            };
        }
        // Stable all-active scenes preserve logical order. Churn can disorder it.
        order_dirty(&mut self.dirty_physical, &mut self.dirty_words);
        build_runs(&self.dirty_physical, &mut self.gaps, &mut self.runs);
        let mut bytes = 0;
        for run in &self.runs {
            let rows = bytemuck::cast_slice(&self.packed[run.start as usize..run.end as usize]);
            queue.write_buffer(
                &self.buffer,
                u64::from(run.start) * abi::INSTANCE_BYTES as u64,
                rows,
            );
            bytes += rows.len();
        }
        InstanceUploadReport {
            changed_rows,
            dropped_invalid,
            writes: self.runs.len(),
            bytes,
        }
    }

    /// Grow or shrink just the changed row's partition. The caller overwrites
    /// the boundary, so only its displaced owner needs to move.
    fn move_to_boundary(&mut self, slot: u32, old: u32, new_active: bool) -> u32 {
        let (base, active) = if slot < self.override_base {
            (0, &mut self.active_count)
        } else {
            (self.override_base, &mut self.active_overrides)
        };
        let boundary = if new_active {
            let next = base + *active;
            *active += 1;
            next
        } else {
            *active -= 1;
            base + *active
        };
        if old != boundary {
            let from = boundary as usize;
            let to = old as usize;
            let displaced = self.physical_to_slot[from];
            self.packed[to] = self.packed[from];
            self.physical_to_slot.swap(from, to);
            self.slot_to_physical[slot as usize] = boundary;
            self.slot_to_physical[displaced as usize] = old;
            self.dirty_physical.push(old);
        }
        boundary
    }
}

fn needs_two_sided(instance: &InstanceRecord) -> bool {
    determinant(instance) <= DEGENERATE_DETERMINANT
}

/// At or below this, a transform is degenerate (or reflected, if negative).
pub(super) const DEGENERATE_DETERMINANT: f64 = 1e-12;

/// The f64 determinant of the current basis: the one authority for facing.
pub(super) fn determinant(instance: &InstanceRecord) -> f64 {
    let m = &instance.current;
    let (a, b, c) = (
        [f64::from(m[0][0]), f64::from(m[0][1]), f64::from(m[0][2])],
        [f64::from(m[1][0]), f64::from(m[1][1]), f64::from(m[1][2])],
        [f64::from(m[2][0]), f64::from(m[2][1]), f64::from(m[2][2])],
    );
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

/// Keep sparse edits proportional to their footprint. Once edits outnumber
/// the words in the table, mark a bitmap and visit each destination once.
fn order_dirty(dirty: &mut Vec<u32>, words: &mut [u64]) {
    if dirty.windows(2).all(|pair| pair[0] < pair[1]) {
        return;
    }
    if dirty.len() < words.len() || dirty.len() <= MAX_PARTIAL_WRITES {
        dirty.sort_unstable();
        dirty.dedup();
        return;
    }
    for &row in dirty.iter() {
        words[row as usize / 64] |= 1 << (row % 64);
    }
    dirty.clear();
    for (index, word) in words.iter_mut().enumerate() {
        let start = u32::try_from(index).expect("instance indices fit in u32") * 64;
        let mut mask = std::mem::take(word);
        while mask != 0 {
            dirty.push(start + mask.trailing_zeros());
            mask &= mask - 1;
        }
    }
}

/// Cover the dirty rows with at most [`MAX_PARTIAL_WRITES`] writes. A write
/// costs more than the few unchanged rows between two changed ones, so past
/// that many the narrowest gaps are written through and the widest are kept.
fn build_runs(dirty: &[u32], gaps: &mut Vec<u32>, runs: &mut Vec<Range<u32>>) {
    runs.clear();
    let Some((&first, &last)) = dirty.first().zip(dirty.last()) else {
        return;
    };
    gaps.clear();
    gaps.extend(
        dirty
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .filter(|&gap| gap > 1),
    );
    let kept = MAX_PARTIAL_WRITES - 1;
    let (cutoff, mut ties) = if gaps.len() > kept {
        // Reserve a cut for every strictly wider gap. Among equal wide
        // gaps spend the remaining cuts in row order.
        let (widest, cutoff, _) = gaps.select_nth_unstable_by(kept, |a, b| b.cmp(a));
        let extra = (*cutoff as usize - 1).saturating_mul(abi::INSTANCE_BYTES);
        let ties = if extra >= SPLIT_TIE_BYTES {
            widest.iter().filter(|&&gap| gap == *cutoff).count()
        } else {
            0
        };
        (*cutoff, ties)
    } else {
        (1, 0)
    };
    let mut start = first;
    for pair in dirty.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > cutoff || (gap == cutoff && ties > 0) {
            if gap == cutoff {
                ties -= 1;
            }
            runs.push(start..pair[0] + 1);
            start = pair[1];
        }
    }
    runs.push(start..last + 1);
    if gaps.len() > kept && runs.len() == MAX_PARTIAL_WRITES {
        let payload = runs.iter().map(ExactSizeIterator::len).sum::<usize>();
        let extra = (last - first + 1) as usize - payload;
        if extra <= payload / DENSE_OVERHEAD_DIVISOR
            && extra <= kept * DENSE_BYTES_PER_WRITE / abi::INSTANCE_BYTES
        {
            runs.truncate(1);
            runs[0].end = last + 1;
        }
    }
}

// Two padded normal components carry the renderer-owned world and mesh widths.
fn set_cast_widths(rows: &mut [InstanceRecord], slots: &[u32], boxes: Option<&[super::CasterBox]>) {
    for (row, &slot) in rows.iter_mut().zip(slots) {
        set_cast_width(row, super::caster_box(boxes, slot as usize).cast_width);
    }
}

fn set_cast_width(row: &mut InstanceRecord, local: f32) {
    if row.casts_shadow() {
        row.normal[0][3] = super::CasterBox::world_cast_width(local, row);
    }
    row.normal[1][3] = local;
}

fn validate_synthetic_instance(
    instance: &InstanceRecord,
    tables: Tables,
    logical_slot: u32,
) -> Result<InstanceRecord, RenderError> {
    if instance.part() != abi::LogicalPartId::new(logical_slot) {
        return Err(RenderError::InvalidInstanceIdentity);
    }
    if instance.mesh().is_some_and(|mesh| mesh >= tables.meshes) {
        return Err(RenderError::InvalidMeshSlot);
    }
    // The bounded cube evaluator needs finite nondegenerate normal axes.
    // General affine/singular-transform policy belongs to cooked geometry.
    // Written out, as every instance of a scene comes through here.
    let axis = |[x, y, z, _]: [f32; 4]| {
        let [x, y, z] = [f64::from(x), f64::from(y), f64::from(z)];
        (1e-12..=1e12).contains(&(x * x + y * y + z * z))
    };
    let bounded = |[x, y, z, w]: [f32; 4]| {
        x.abs() <= 1e6 && y.abs() <= 1e6 && z.abs() <= 1e6 && w.abs() <= 1e6
    };
    let [a, b, c] = instance.normal;
    let [right, up, forward, origin] = instance.current;
    if !(axis(a) && axis(b) && axis(c))
        || !(bounded(right) && bounded(up) && bounded(forward) && bounded(origin))
        || right[3] != 0.0
        || up[3] != 0.0
        || forward[3] != 0.0
        || origin[3].to_bits() != 1.0_f32.to_bits()
    {
        return Err(RenderError::InvalidInstanceTransform);
    }
    instance.validate(tables.materials)?;
    Ok(*instance)
}

#[cfg(test)]
mod tests;
