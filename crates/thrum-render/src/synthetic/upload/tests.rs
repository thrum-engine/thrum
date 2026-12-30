use super::{
    MAX_PARTIAL_WRITES, PackedInstances, Tables, build_runs, needs_two_sided,
    validate_synthetic_instance,
};
use crate::{abi, error::RenderError};

impl super::InstanceUpload {
    /// Physical row order and its packed rows, for layout witnesses.
    pub(in crate::synthetic) fn physical_rows(&self) -> (&[u32], &[u8]) {
        (&self.physical_to_slot, bytemuck::cast_slice(&self.packed))
    }
}

impl Tables {
    /// One material and no mesh to choose.
    pub(in crate::synthetic) const ONE: Self = Self {
        materials: 1,
        meshes: 0,
    };
}

#[test]
fn changed_slots_form_bounded_contiguous_writes() {
    let runs = |dirty: &[u32]| {
        let mut runs = Vec::new();
        build_runs(dirty, &mut Vec::new(), &mut runs);
        runs
    };
    assert_eq!(runs(&[]), []);
    assert_eq!(runs(&[0, 1, 2, 8]), [0..3, 8..9]);
    let row = |index: usize| u32::try_from(index).expect("small test row");
    // Up to the limit, only the dirty rows are written.
    let scattered: Vec<_> = (0..MAX_PARTIAL_WRITES)
        .map(|index| row(index * 2))
        .collect();
    let exact = runs(&scattered);
    assert_eq!(exact.len(), MAX_PARTIAL_WRITES);
    assert!(exact.iter().all(|run| run.len() == 1));
    // Past it, near rows share a write and the wide gaps between groups stay.
    let grouped: Vec<_> = (0..200)
        .map(|index| row(index / 20 * 1_000 + index % 20 * 3))
        .collect();
    let shared = runs(&grouped);
    assert_eq!(shared.len(), 10);
    assert_eq!(shared[1], 1_000..1_058);
    // Evenly scattered rows have no wide gap to keep: one write covers them.
    let even: Vec<_> = (0..1_500).map(|index| row(index * 6)).collect();
    let one = runs(&even);
    assert_eq!((one.len(), &one[0]), (1, &(0..8_995)));
}

#[test]
fn packed_rows_put_active_slots_first_without_changing_logical_identity() {
    let mut instances: Vec<_> = (0..4)
        .map(|slot| abi::InstanceRecord::identity(slot, 0))
        .collect();
    instances[1].deactivate();
    instances[3].deactivate();
    let packed = PackedInstances::new(&instances, Tables::ONE, None).unwrap();
    assert_eq!(packed.active_count, 2);
    assert_eq!(packed.physical_to_slot, [0, 2, 1, 3]);
    assert_eq!(packed.slot_to_physical, [0, 2, 1, 3]);
    for (row, &logical) in packed.rows.iter().zip(&packed.physical_to_slot) {
        assert_eq!(
            *row,
            validate_synthetic_instance(&instances[logical as usize], Tables::ONE, logical)
                .unwrap()
        );
    }
}

#[test]
fn reflected_or_degenerate_rows_need_the_two_sided_fallback() {
    let mut instance = abi::InstanceRecord::identity(0, 0);
    assert!(!needs_two_sided(&instance));
    instance.current[0][0] = -1.0;
    assert!(needs_two_sided(&instance));
    instance.current[0][0] = 0.0;
    assert!(needs_two_sided(&instance));
}

#[test]
fn shared_pack_validation_refuses_invalid_updates() {
    let mut instance = abi::InstanceRecord::identity(0, 0);
    assert!(validate_synthetic_instance(&instance, Tables::ONE, 0).is_ok());
    instance.current[3][0] = f32::NAN;
    assert!(matches!(
        validate_synthetic_instance(&instance, Tables::ONE, 0),
        Err(RenderError::InvalidInstanceTransform)
    ));
    instance.current[3][0] = 0.0;
    instance.set_mesh(Some(2));
    assert!(matches!(
        validate_synthetic_instance(&instance, Tables::ONE, 0),
        Err(RenderError::InvalidMeshSlot)
    ));
    let three = Tables {
        meshes: 3,
        ..Tables::ONE
    };
    assert!(validate_synthetic_instance(&instance, three, 0).is_ok());
    instance.set_mesh(None);
    instance.set_material(1);
    assert!(matches!(
        validate_synthetic_instance(&instance, Tables::ONE, 0),
        Err(RenderError::Abi(abi::AbiError::MaterialIndex))
    ));
    let mut duplicate = [
        abi::InstanceRecord::identity(0, 0),
        abi::InstanceRecord::identity(1, 0),
    ];
    duplicate[1].set_logical_slot(0);
    assert!(matches!(
        PackedInstances::new(&duplicate, Tables::ONE, None),
        Err(RenderError::InvalidInstanceIdentity)
    ));
}

#[test]
fn part_identity_and_audience_share_unchanged_instance_stride() {
    let mut row = abi::InstanceRecord::identity(79, 2);
    assert_eq!(size_of_val(&row), 192);
    assert!(row.canonical());
    assert_eq!(row.audience(), u8::MAX);
    for canonical in [true, false] {
        for mask in 0..=u8::MAX {
            row.set_audience(mask, canonical);
            row.set_generation(0x80_0000);
            assert_eq!(row.canonical(), canonical);
            assert_eq!(row.audience(), mask);
            assert_eq!(row.generation(), 1);
            assert_eq!(row.part().slot(), 79);
            assert_eq!(row.ids[3] >> 31, u32::from(canonical));
            assert_eq!((row.ids[3] >> 23) & 255, u32::from(mask));
        }
    }
    row.deactivate();
    assert_eq!(row.ids[3], 0);
    row.set_generation(0x7f_ffff);
    assert_eq!(row.ids[3], u32::MAX);
}

#[test]
fn equally_wide_gaps_only_bridge_enough_rows_to_fit_the_write_budget() {
    let dirty: Vec<u32> = (0..=64).map(|i| i * 128).collect();
    let mut runs = Vec::new();
    build_runs(&dirty, &mut Vec::new(), &mut runs);
    let bytes = runs
        .iter()
        .map(|run| run.len() * abi::INSTANCE_BYTES)
        .sum::<usize>();
    assert_eq!((runs.len(), bytes), (64, 36_864));
    assert!(
        dirty
            .iter()
            .all(|row| runs.iter().any(|run| run.contains(row)))
    );
}

#[test]
fn spend_cuts_on_wide_ties_only_after_reserving_wider_gaps() {
    for (stride, writes, bridged) in [(6, 2, 64), (7, 64, 2), (128, 64, 2)] {
        let mut dirty: Vec<u32> = (0..=64).map(|i| i * stride).collect();
        dirty.push(10_000);
        let mut runs = Vec::new();
        build_runs(&dirty, &mut Vec::new(), &mut runs);
        assert_eq!(runs.last(), Some(&(10_000..10_001)));
        assert_eq!(runs.len(), writes);
        let rows: usize = runs.iter().map(ExactSizeIterator::len).sum();
        assert_eq!(rows, dirty.len() + bridged * (stride as usize - 1));
    }
}

#[test]
fn dirty_destinations_match_sorted_unique_addresses_on_every_reuse() {
    // All four boundaries and the short final word can be revisited by a
    // displaced row. Sparse and already ordered edits share the same scratch.
    let mut words = [0; 5];
    for mut dirty in [
        (0..257).rev().chain(0..257).collect::<Vec<_>>(),
        vec![256, 64, 64, 0],
        vec![0, 63, 64, 128, 255, 256],
        (0..200).map(|i| (i * 181) % 257).collect(),
        vec![],
        vec![192; 257],
    ] {
        let mut expected = dirty.clone();
        expected.sort_unstable();
        expected.dedup();
        super::order_dirty(&mut dirty, &mut words);
        assert_eq!(dirty, expected);
        assert_eq!(words, [0; 5]);
    }
    let mut sparse: Vec<_> = (0..80).rev().map(|i| i * 127).collect();
    super::order_dirty(&mut sparse, &mut [0; 160]);
    assert!(sparse.into_iter().eq((0..80).map(|i| i * 127)));
}

#[test]
fn coalesce_dense_ranges_only_under_both_byte_caps_and_over_the_write_limit() {
    for (groups, width, gap, writes) in [
        // Each candidate cut spans ten untouched rows. The first upload
        // barely exceeds the four-percent ceiling, the next fits.
        (65, 240, 10, 64),
        (65, 245, 10, 1),
        // Eleven rows per saved write cost over two KiB even at high density.
        (65, 320, 11, 64),
        // An upload that already fits the write budget stays exact.
        (64, 320, 10, 64),
    ] {
        let mut dirty = Vec::new();
        for group in 0..groups {
            let start = group * (width + gap);
            dirty.extend(start..start + width);
        }
        let mut runs = Vec::new();
        build_runs(&dirty, &mut Vec::new(), &mut runs);
        assert_eq!(runs.len(), writes, "{groups} × {width}, gap {gap}");
        let written = runs.iter().map(ExactSizeIterator::len).sum::<usize>();
        let bridged = if writes == 1 { groups - 1 } else { groups - 64 };
        assert_eq!(written, dirty.len() + (bridged * gap) as usize);
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs.last().unwrap().end, groups * (width + gap) - gap);
    }
}
