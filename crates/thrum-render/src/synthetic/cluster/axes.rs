//! A perspective lamp covers a box of cells. Mark its columns, rows and depth slices
//! separately. The lamps in a cell are exactly the intersection of its three sets.

use super::{
    CAPACITY, ClusterHead, ClusterTable, Projection, RenderError, SyntheticPointLight,
    SyntheticView, X, Y, Z, Zeroable, bounds, bytes_of, pack_light,
};

const BITS: usize = u64::BITS as usize;

impl ClusterTable {
    pub(super) fn uses_axes(&self, view: &SyntheticView) -> bool {
        self.max_lights <= CAPACITY && matches!(view.projection(), Projection::Perspective { .. })
    }

    pub(super) fn projected(
        &mut self,
        lights: &[SyntheticPointLight],
        view: &SyntheticView,
    ) -> Result<(), RenderError> {
        if lights.len() <= BITS {
            self.intersections::<1>(lights, view)
        } else {
            self.intersections::<{ CAPACITY.div_ceil(BITS) }>(lights, view)
        }
    }

    fn intersections<const WORDS: usize>(
        &mut self,
        lights: &[SyntheticPointLight],
        view: &SyntheticView,
    ) -> Result<(), RenderError> {
        let mut columns = [[0_u64; WORDS]; X];
        let mut rows = [[0_u64; WORDS]; Y];
        let mut slices = [[0_u64; WORDS]; Z];
        for (index, &light) in lights.iter().enumerate() {
            pack_light(light, &mut self.lights);
            if !light.is_lit() {
                continue;
            }
            let Some((lo, hi)) = bounds(light, view) else {
                continue;
            };
            for axis in [
                &mut columns[lo[0]..=hi[0]],
                &mut rows[lo[1]..=hi[1]],
                &mut slices[lo[2]..=hi[2]],
            ] {
                for set in axis {
                    set[index / BITS] |= 1 << (index % BITS);
                }
            }
        }
        // Neighbours often read the very same list, especially near the eye.
        // Give them the same offset. Low bits first preserves the order of addition.
        let mut previous = [0; WORDS];
        let mut head = ClusterHead::zeroed();
        for slice in &slices {
            for row in &rows {
                let along = intersection(row, slice);
                for column in &columns {
                    let set = intersection(column, &along);
                    if set != previous {
                        previous = set;
                        head.offset = u32::try_from(self.indices.len() / size_of::<u32>())
                            .map_err(|_| RenderError::ClusterIndexCapacity)?;
                        head.count = 0;
                        for (word, mut bits) in set.into_iter().enumerate() {
                            let first = u32::try_from(word * BITS).expect("a bounded light list");
                            head.count += bits.count_ones();
                            while bits != 0 {
                                let index = first + bits.trailing_zeros();
                                self.indices.extend_from_slice(bytes_of(&index));
                                bits &= bits - 1;
                            }
                        }
                    }
                    self.heads.extend_from_slice(bytes_of(&head));
                }
            }
        }
        self.dropped_references = 0;
        self.active = true;
        Ok(())
    }
}

fn intersection<const WORDS: usize>(a: &[u64; WORDS], b: &[u64; WORDS]) -> [u64; WORDS] {
    std::array::from_fn(|i| a[i] & b[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists(table: &ClusterTable) -> impl Iterator<Item = &[u8]> {
        table.heads.as_chunks::<8>().0.iter().map(|head| {
            let [offset, count] = bytemuck::pod_read_unaligned::<[u32; 2]>(head);
            &table.indices[offset as usize * 4..(offset + count) as usize * 4]
        })
    }

    #[test]
    fn every_cell_reads_the_same_lamps_in_the_same_order_as_collecting_them_one_by_one() {
        let lights: Vec<_> = (0..CAPACITY)
            .map(|i| SyntheticPointLight {
                position: [
                    (i % 23) as f32 - 11.0,
                    (i % 7) as f32 - 4.0,
                    3.0 - (i % 37) as f32,
                ],
                radius: 2.0 + (i % 9) as f32,
                candela: [if i % 11 == 0 { 0.0 } else { 6.0 }; 3],
                ..SyntheticPointLight::DARK
            })
            .collect();
        let view = SyntheticView::perspective(
            [1.0, 0.6, 3.0],
            [1.3, 0.4, -3.0],
            [0.0, 1.0, 0.0],
            1.1,
            1.7,
            0.05,
            80.0,
        )
        .unwrap();
        let mut table = ClusterTable::build(&lights, &view).unwrap();
        for count in [CAPACITY, 129, 128, 65, 64, 11, 63, 193] {
            let offered = &lights[..count];
            table.rebuild(offered, &view).unwrap();
            let mut reference = ClusterTable::empty();
            reference.max_lights = CAPACITY;
            reference.lights.clear();
            reference.heads.clear();
            reference.indices.clear();
            reference.collect_candidates(offered, &view).unwrap();
            assert_eq!(table.lights, reference.lights);
            assert_eq!(table.heads.len(), reference.heads.len());
            assert!(lists(&table).eq(lists(&reference)), "{count} lamps");
            assert!(table.indices.len() < reference.indices.len());
        }
    }
}
