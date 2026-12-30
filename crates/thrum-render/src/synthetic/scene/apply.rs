//! Map extracted physical world slots into the synthetic GPU instance table.

use crate::abi::{Basis, InstanceRecord, LogicalPartId};
use crate::resources::columns::{RenderColumns, RenderRow};

use super::SyntheticScene;

/// Presentation rows accepted or dropped while updating the GPU source table.
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneApplyReport {
    /// Rows whose current and previous positions differ.
    pub moving: usize,
    /// Rows that cannot be represented by this prepared scene.
    pub dropped_invalid: usize,
}

/// What the scene can draw, checked for every row it takes.
#[derive(Clone, Copy)]
struct Admission {
    materials: usize,
    meshes: usize,
}

/// One row in the scene's own terms.
struct Pose {
    generation: u64,
    material: u64,
    mesh: Option<u32>,
    position: [f32; 3],
    previous: [f32; 3],
    basis: Option<Basis>,
    previous_basis: Option<Basis>,
    normals: Option<Basis>,
    casts_shadow: bool,
}

enum Written {
    Unchanged,
    Changed,
    Refused,
}

impl Pose {
    fn pictured(row: RenderRow, origin: [f64; 3]) -> Option<Self> {
        let position = row.relative_to(origin)?;
        Some(Self {
            generation: row.generation,
            material: row.material,
            mesh: row.mesh,
            position,
            previous: position,
            basis: row.basis,
            previous_basis: None,
            normals: row.normals,
            casts_shadow: row.casts_shadow,
        })
    }

    fn of(frame: &RenderColumns, row: usize, slot: usize) -> Option<Self> {
        let valid = frame.history_valid()[row];
        let position = frame.current()[row];
        Some(Self {
            generation: frame.generation_at_slot(slot)?,
            material: frame.visuals()[row],
            mesh: frame.meshes()[row],
            position,
            previous: if valid {
                frame.previous()[row]
            } else {
                position
            },
            basis: frame.basis()[row],
            previous_basis: frame.previous_basis()[row].filter(|_| valid),
            normals: None,
            casts_shadow: true,
        })
    }

    fn write(&self, instance: &mut InstanceRecord, admission: Admission) -> Written {
        let Some(material) = u32::try_from(self.material)
            .ok()
            .filter(|&material| (material as usize) < admission.materials)
        else {
            return Written::Refused;
        };
        if self
            .mesh
            .is_some_and(|mesh| mesh as usize >= admission.meshes)
            || self
                .basis
                .is_some_and(|basis| basis.iter().flatten().any(|value| !value.is_finite()))
        {
            return Written::Refused;
        }
        // Zero marks an inactive GPU row. A nonzero wrapped token also
        // distinguishes consecutive logical-part generations.
        if self.generation == 0 {
            return Written::Refused;
        }
        let generation = InstanceRecord::motion_token(self.generation);
        let turns = self
            .basis
            .zip(self.previous_basis)
            .filter(|(basis, previous)| basis != previous);
        let plain = self.normals.is_none() && self.casts_shadow == instance.casts_shadow();
        let stands = plain
            && self.basis.is_none_or(|basis| {
                turns.is_none()
                    && !instance.basis_blends()
                    && (0..3).all(|axis| instance.current[axis][..3] == basis[axis])
            });
        if stands
            && instance.current[3][..3] == self.position
            && instance.previous[3][..3] == self.previous
            && instance.material() == material
            && instance.generation() == generation
            && instance.mesh() == self.mesh
        {
            return Written::Unchanged;
        }
        if !stands && self.basis.is_some_and(|basis| !has_volume(basis)) {
            // A row scaled away to nothing draws nothing.
            let hidden = instance.is_active();
            instance.deactivate();
            return if hidden {
                Written::Changed
            } else {
                Written::Unchanged
            };
        }
        instance.current[3][..3].copy_from_slice(&self.position);
        instance.previous[3][..3].copy_from_slice(&self.previous);
        instance.set_material(material);
        instance.set_generation(generation);
        instance.set_mesh(self.mesh);
        match (turns, self.basis) {
            (Some((basis, previous)), _) => instance.blend_basis(previous, basis),
            (None, Some(basis)) if !stands => instance.set_basis(basis),
            _ => {}
        }
        if let Some(normals) = self.normals {
            instance.set_normals(normals);
        }
        instance.set_casts_shadow(self.casts_shadow);
        Written::Changed
    }
}

/// Whether the renderer can shade a basis: its normals stay in range.
fn has_volume(basis: Basis) -> bool {
    let matrix = glam::Mat3::from_cols_array_2d(&basis);
    let normal = matrix.inverse().transpose();
    [normal.x_axis, normal.y_axis, normal.z_axis]
        .iter()
        .all(|column| (1e-12..=1e12).contains(&column.length_squared()))
}

fn slot_id(slot: usize) -> u32 {
    u32::try_from(slot).expect("bounded synthetic scene slots")
}

impl SyntheticScene {
    fn admission(&self) -> Admission {
        Admission {
            materials: self.materials.len(),
            meshes: self.meshes.as_ref().map_or(0, |meshes| meshes.capacity()),
        }
    }

    /// Apply a committed render extraction. Physical slots address the table;
    /// stable identities never serve as GPU array indices. The changed-slot
    /// buffer is reused by the caller for a bounded upload. An extraction
    /// patched from the one applied before it visits only its changed slots.
    /// # Panics
    /// Only if the prepared scene contains more physical slots than a `u32`
    /// index can represent.
    #[inline]
    pub fn apply_render_columns(
        &mut self,
        frame: &RenderColumns,
        changed_slots: &mut Vec<u32>,
    ) -> SceneApplyReport {
        changed_slots.clear();
        let mut report = SceneApplyReport::default();
        // The extraction worker may discard frames. Follow a patch only from
        // the frame last applied to the scene, never its previous extraction.
        let changed = self
            .applied
            .and_then(|applied| frame.changed_since(applied));
        self.applied = Some(frame.stamp());
        let admission = self.admission();
        if let Some(changed) = changed {
            for &slot in changed {
                self.apply_slot(frame, slot as usize, admission, changed_slots, &mut report);
            }
        } else {
            for (slot, instance) in self.instances.iter_mut().enumerate() {
                if instance.is_active() && !frame.contains_slot(slot) {
                    instance.deactivate();
                    changed_slots.push(slot_id(slot));
                }
            }
            for &slot in frame.slots() {
                self.apply_slot(frame, slot as usize, admission, changed_slots, &mut report);
            }
        }
        changed_slots.sort_unstable();
        report
    }

    /// Bring one slot to what the extraction says of it: a row, or nothing. A
    /// row the scene cannot draw hides its slot, so what stood there before is
    /// not taken for it.
    fn apply_slot(
        &mut self,
        frame: &RenderColumns,
        slot: usize,
        admission: Admission,
        changed_slots: &mut Vec<u32>,
        report: &mut SceneApplyReport,
    ) {
        let Some(instance) = self.instances.get_mut(slot) else {
            report.dropped_invalid += usize::from(frame.contains_slot(slot));
            return;
        };
        let Some(pose) = frame
            .row_at_slot(slot)
            .and_then(|row| Pose::of(frame, row, slot))
        else {
            if instance.is_active() {
                instance.deactivate();
                changed_slots.push(slot_id(slot));
            }
            return;
        };
        // The last presentation may have hidden the canonical row from
        // some players. A fresh extraction has no camera policy.
        let revealed = instance.is_active() && instance.audience() != u8::MAX;
        if revealed {
            instance.set_audience(u8::MAX, true);
        }
        match pose.write(instance, admission) {
            Written::Unchanged if !revealed => {}
            Written::Unchanged | Written::Changed => changed_slots.push(slot_id(slot)),
            Written::Refused => {
                report.dropped_invalid += 1;
                if instance.is_active() {
                    instance.deactivate();
                    changed_slots.push(slot_id(slot));
                }
                return;
            }
        }
        report.moving += usize::from((pose.position[0] - pose.previous[0]).abs() > 1e-6);
    }

    /// Place the rows this picture sets itself, over the extraction last
    /// applied. A slot the picture before placed and this one leaves alone goes
    /// back to its extracted row, or is hidden when it has none. Adds every
    /// slot it wrote to `changed_slots`, and returns how many rows it refused.
    pub(crate) fn apply_picture_rows(
        &mut self,
        frame: &RenderColumns,
        changed_slots: &mut Vec<u32>,
        gather: impl FnOnce(&mut PictureRows<'_>),
    ) -> usize {
        let mut pictured = std::mem::take(&mut self.pictured);
        let admission = self.admission();
        let mut report = SceneApplyReport::default();
        for &slot in &pictured {
            self.apply_slot(frame, slot as usize, admission, changed_slots, &mut report);
        }
        let before = pictured.len();
        pictured.clear();
        self.carried.clear();
        let mut rows = PictureRows {
            override_base: self
                .override_base
                .unwrap_or_else(|| slot_id(self.instances.len())),
            admission,
            instances: &mut self.instances,
            origin: frame.origin(),
            changed_slots,
            pictured: &mut pictured,
            carried: &mut self.carried,
            dropped: 0,
        };
        gather(&mut rows);
        let dropped = rows.dropped;
        if before + pictured.len() != 0 {
            changed_slots.sort_unstable();
            changed_slots.dedup();
        }
        self.pictured = pictured;
        dropped
    }
}

/// Rows one picture places for itself, for things that follow the eye or a
/// frame function instead of a tick.
///
/// A placed row stands exactly where it says in this picture and is not
/// interpolated. Its motion vectors run from where the last submitted picture
/// drew the same slot and generation, so a held item that keeps still on the
/// screen reads as still. Place a row in every picture that shows it: a slot
/// left alone goes back to its extracted row, or is hidden when it has none.
/// [Hide](Self::hide) a row to leave a ticked one out of this picture.
pub struct PictureRows<'a> {
    override_base: u32,
    admission: Admission,
    instances: &'a mut [InstanceRecord],
    origin: [f64; 3],
    changed_slots: &'a mut Vec<u32>,
    pictured: &'a mut Vec<u32>,
    carried: &'a mut Vec<u32>,
    dropped: usize,
}

impl PictureRows<'_> {
    /// Place one row in this picture, over whatever the tick put in its slot.
    /// Returns whether the scene can draw it; a refused row leaves the slot as it
    /// was and is counted among the frame's dropped rows.
    ///
    /// ```
    /// use thrum_render::{extract::RenderRow, synthetic::PictureRows};
    ///
    /// /// A lantern in the player's hand, called from `SceneSource::sample_rows`.
    /// fn hold_lantern(rows: &mut PictureRows<'_>, eye: [f64; 3]) {
    ///     let hand = [eye[0] + 0.3, eye[1] - 0.25, eye[2] - 0.6];
    ///     rows.place(RenderRow::new(40, 1, 7, hand, 2).with_mesh(3));
    /// }
    /// ```
    pub fn place(&mut self, row: RenderRow) -> bool {
        let placed = if row.slot < self.override_base
            && let Some(instance) = self.instances.get_mut(row.slot as usize)
            && let Some(pose) = Pose::pictured(row, self.origin)
            && !matches!(pose.write(instance, self.admission), Written::Refused)
        {
            instance.set_audience(u8::MAX, true);
            true
        } else {
            false
        };
        if placed {
            self.changed_slots.push(row.slot);
            self.pictured.push(row.slot);
        } else {
            self.dropped += 1;
        }
        placed
    }

    /// Dress one logical part for a group of eyes. The ordinary row
    /// stays in the shadow and ray partition. A zero audience hides a
    /// part from cameras without erasing its shadow. Each override names
    /// different eyes and its own address after the override boundary.
    /// A refusal leaves the whole part unchanged.
    pub fn dress(
        &mut self,
        part: LogicalPartId,
        audience: u8,
        overrides: &[(u8, RenderRow)],
    ) -> bool {
        // Hide and one-eye dressing dominate local play. Reserve scratch
        // for eight independent poses only on the multi-override path.
        let result = if overrides.len() <= 1 {
            self.try_dress::<1>(part.slot(), audience, overrides)
        } else {
            self.try_dress::<8>(part.slot(), audience, overrides)
        };
        if result.is_none() {
            self.dropped += 1;
            return false;
        }
        true
    }

    fn try_dress<const N: usize>(
        &mut self,
        slot: u32,
        mut mask: u8,
        overrides: &[(u8, RenderRow)],
    ) -> Option<()> {
        if slot >= self.override_base || overrides.len() > N {
            return None;
        }
        let mut canonical = *self.instances.get(slot as usize)?;
        if !canonical.is_active() {
            return None;
        }
        let mut staged = [None; N];
        for (i, &(eyes, row)) in overrides.iter().enumerate() {
            if eyes == 0
                || mask & eyes != eyes
                || row.slot < self.override_base
                || overrides[..i]
                    .iter()
                    .any(|(_, other)| other.slot == row.slot)
            {
                return None;
            }
            mask &= !eyes;
            let pose = Pose::pictured(row, self.origin)?;
            let mut instance = *self.instances.get(row.slot as usize)?;
            if matches!(pose.write(&mut instance, self.admission), Written::Refused)
                || !instance.is_active()
            {
                return None;
            }
            instance.set_audience(eyes, false);
            staged[i] = Some(instance);
        }
        if mask == 0
            && let Some(first) = staged[0]
        {
            // The first eye supplies a pose, never the owner's motion history.
            let mut caster = first;
            caster.set_logical_slot(slot);
            caster.set_generation(canonical.generation());
            caster.set_casts_shadow(canonical.casts_shadow());
            canonical = caster;
        }
        canonical.set_audience(mask, true);
        for instance in std::iter::once(canonical).chain(staged.into_iter().flatten()) {
            let slot = instance.logical_slot();
            self.instances[slot as usize] = instance;
            self.changed_slots.push(slot);
            self.pictured.push(slot);
        }
        Some(())
    }

    /// Say that what one slot draws in this picture is somebody who carries a lamp, or is worn or held by
    /// them, whether the tick or the picture placed it. The lamp they stand round
    /// ([`Carrier`](crate::lighting::lamps::Carrier)) shines through it.
    pub fn of_carrier(&mut self, slot: u32) {
        self.carried.push(slot);
    }

    /// Draw nothing for one slot in this picture, whatever the tick put there.
    pub fn hide(&mut self, slot: u32) {
        if let Some(instance) = self.instances.get_mut(slot as usize) {
            instance.deactivate();
            self.changed_slots.push(slot);
            self.pictured.push(slot);
        }
    }
}

#[cfg(test)]
mod tests;
