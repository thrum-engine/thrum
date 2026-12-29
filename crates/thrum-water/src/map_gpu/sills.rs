//! The water level and a distant connecting sill can round to the same
//! f32, even with metres of water in the hollow beyond it. Compare their
//! ranks on the GPU. Only the cut moves as the water level changes.
pub(super) struct SillOrder(Vec<f64>);

impl SillOrder {
    fn new(mut sorted: Vec<f64>) -> Self {
        sorted.retain(|v| v.is_finite());
        sorted.sort_unstable_by(f64::total_cmp);
        sorted.dedup();
        Self(sorted)
    }

    pub(super) fn cut(&self, height: f64) -> f32 {
        // Consecutive positive normal floats preserve the exact order even
        // for beds with more than 2^24 centres. An unreachable centre ranks
        // after every finite sill and can never fall below the level cut.
        let rank = self.0.partition_point(|&sill| sill < height);
        let rank = u32::try_from(rank).expect("GPU bed dimensions");
        f32::from_bits(1.0_f32.to_bits() + rank)
    }
}

impl SillOrder {
    // All four lanes are immutable, including on the dry side of the waterline.
    // Rank the bare bed too so exact equality survives f32 rounding on the GPU.
    pub(super) fn survey(
        map: &thrum_water_model::Map,
        id: usize,
        pixels: &mut [[f32; 4]],
    ) -> Option<Self> {
        let sills = map.basin_sills(id)?;
        let heights = map.bed().heights();
        let margins = map.basin_margins(id)?;
        let mut levels = Vec::with_capacity(sills.len() * 3);
        levels.extend_from_slice(sills);
        levels.extend_from_slice(heights);
        levels.extend_from_slice(&margins);
        let order = Self::new(levels);
        for (i, pixel) in pixels.iter_mut().enumerate() {
            *pixel = [
                order.cut(sills[i]),
                1.,
                order.cut(heights[i]),
                order.cut(margins[i]),
            ];
        }
        Some(order)
    }

    pub(super) fn bank(&self, map: &thrum_water_model::Map, id: usize) -> [f32; 2] {
        let height = map.bank_height(id).expect("prepared lake");
        [
            self.cut(height),
            self.cut((height + map.profile().margin_height).next_up()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::SillOrder;

    #[test]
    fn inundation_compares_the_unrounded_heights() {
        let sills = [12.5_f64, 12.5_f64.next_up(), f64::INFINITY, 12.5, 10.25];
        let order = SillOrder::new(sills.to_vec());
        for centre in sills {
            for stage in sills {
                for level in [stage.next_down(), stage, stage.next_up()] {
                    assert_eq!(order.cut(centre) < order.cut(level), centre < level);
                }
            }
        }
    }
}
