//! A camera move needs the same scene structure. Keep the mesh handles beside
//! wgpu's list, which already holds the transforms, identities and masks.
//! Changing any entry makes the list unusable until its build is submitted.

#[derive(Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Changed,
    Recorded,
    Submitted,
}

#[derive(Default)]
pub(super) struct Placements {
    meshes: Vec<wgpu::Blas>,
    stage: Stage,
}

/// What changed for a lamp. Motion class bits matter to the Sun alone.
pub(super) enum Change {
    SameCasters,
    Replaced,
    Moved([f32; 12]),
}

impl Placements {
    pub(super) fn begin(&mut self, count: usize, extras: bool) -> bool {
        // Contributions can rebuild their own meshes in place. Never infer
        // their contents from the identities of the handles.
        if self.stage != Stage::Submitted || self.meshes.len() != count || extras {
            self.stage = Stage::Changed;
        }
        self.meshes.truncate(count);
        self.stage == Stage::Submitted
    }

    pub(super) fn place(
        &mut self,
        index: usize,
        entry: &mut Option<wgpu::TlasInstance>,
        mesh: &wgpu::Blas,
        transform: [f32; 12],
        slot: u32,
        mask: u8,
    ) -> Change {
        if let Some(known) = self.meshes.get_mut(index) {
            if *known == *mesh
                && let Some(old) = entry
            {
                let moved = old.transform.map(f32::to_bits) != transform.map(f32::to_bits);
                if !moved && old.custom_data == slot && old.mask == mask {
                    return Change::SameCasters;
                }
                self.stage = Stage::Changed;
                let change = if old.custom_data != slot || (old.mask == 0) != (mask == 0) {
                    Change::Replaced
                } else if moved && mask != 0 {
                    Change::Moved(old.transform)
                } else {
                    Change::SameCasters
                };
                old.transform = transform;
                old.custom_data = slot;
                old.mask = mask;
                return change;
            }
            *known = mesh.clone();
        } else {
            self.meshes.push(mesh.clone());
        }
        self.stage = Stage::Changed;
        *entry = Some(wgpu::TlasInstance::new(mesh, transform, slot, mask));
        Change::Replaced
    }

    /// Finish recording the list. Only a submitted, unchanged list can skip
    /// the build. New mesh data also invalidates a build at the same poses.
    pub(super) fn finish(&mut self, extras: bool, new_meshes: bool) -> bool {
        if self.stage == Stage::Submitted && !new_meshes {
            return false;
        }
        self.stage = if extras {
            Stage::Changed
        } else {
            Stage::Recorded
        };
        true
    }

    pub(super) fn submitted(&mut self) {
        if self.stage == Stage::Recorded {
            self.stage = Stage::Submitted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_submitted_build_without_external_meshes_can_be_kept() {
        let mut list = Placements::default();
        for (extras, new_meshes, submit, build) in [
            (false, false, false, true),
            (false, false, true, true),
            (false, false, false, false),
            (false, false, true, false),
            (false, true, false, true),
            (false, false, true, true),
            (true, false, true, true),
            (true, false, true, true),
            (false, false, true, true),
            (false, false, true, false),
        ] {
            list.begin(0, extras);
            assert_eq!(list.finish(extras, new_meshes), build);
            if submit {
                list.submitted();
            }
        }
    }
}
