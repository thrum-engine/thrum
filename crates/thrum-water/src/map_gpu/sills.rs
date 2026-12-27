//! The water level and a distant connecting sill can round to the same
//! f32, even with metres of water in the hollow beyond it. Compare their
//! ranks on the GPU. Only the cut moves as the water level changes.
pub(super) struct SillOrder(Vec<f64>);

impl SillOrder {
    pub(super) fn new(sills: &[f64]) -> Self {
        let mut sorted = sills
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect::<Vec<_>>();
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

// The ranks belong to the immutable survey. At a new stage only
// support on the dry margin can change. Compare the flag, including
// losses of support, before copying any part of the layer.
fn changed_region(
    size: [usize; 2],
    covers: [Option<[[usize; 2]; 2]>; 2],
    before: &[Option<usize>],
    after: &[Option<usize>],
) -> Option<[[usize; 2]; 2]> {
    let [width, _] = size;
    let [mut left, mut top] = size;
    let (mut right, mut bottom) = (0, 0);
    let [[x, z0], [end, z1]] = covers.into_iter().flatten().reduce(|[a, b], [c, d]| {
        [
            [a[0].min(c[0]), a[1].min(c[1])],
            [b[0].max(d[0]), b[1].max(d[1])],
        ]
    })?;
    for z in z0..z1 {
        let span = z * width + x..z * width + end;
        let (old, new) = (&before[span.clone()], &after[span]);
        let changed = |(a, b): (&Option<usize>, &Option<usize>)| a.is_some() != b.is_some();
        let mut pairs = old.iter().zip(new);
        if let Some(first) = pairs.clone().position(changed) {
            left = left.min(x + first);
            right = right.max(x + pairs.rposition(changed).expect("changed row") + 1);
            top = top.min(z);
            bottom = z + 1;
        }
    }
    (right > left).then_some([[left, top], [right, bottom]])
}

impl SillOrder {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "bed coordinates fit the texture"
    )]
    pub(super) fn write(
        &self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        layer: u32,
        map: &thrum_water_model::Map,
        body: usize,
        previous: Option<&thrum_water_model::Map>,
        pixels: &mut [[f32; 4]],
    ) -> bool {
        let (_, _, size) = map.bed().lattice();
        let origins = map.support_origins(body);
        let sills = map.basin_sills(body).expect("ordered moving lake");
        let [[x, z], [end, bottom]] = if let Some(last) = previous {
            let Some(changes) = changed_region(
                size,
                [last.support_bounds(body), map.support_bounds(body)],
                last.support_origins(body),
                origins,
            ) else {
                return false;
            };
            changes
        } else {
            [[0, 0], size]
        };
        let (width, height) = (end - x, bottom - z);
        let pixels = &mut pixels[..width * height];
        for (row, line) in pixels.chunks_exact_mut(width).enumerate() {
            let start = (z + row) * size[0] + x;
            for (i, pixel) in (start..).zip(line) {
                *pixel = [
                    self.cut(sills[i]),
                    1.,
                    0.,
                    f32::from(u8::from(origins[i].is_some())),
                ];
            }
        }
        super::write_rectangle(
            queue,
            texture,
            layer,
            pixels,
            [x as u32, z as u32],
            wgpu::Extent3d {
                width: width as u32,
                height: height as u32,
                depth_or_array_layers: 1,
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::SillOrder;

    #[test]
    fn the_basin_update_includes_departing_banks_and_ignores_origin_changes() {
        let size = [5, 4];
        let mut left = [None; 20];
        left[1] = Some(1);
        left[6] = Some(1);
        let mut right = [None; 20];
        right[6] = Some(6);
        right[17] = Some(17);
        let a = Some([[1, 0], [2, 2]]);
        let b = Some([[1, 1], [3, 4]]);
        assert_eq!(
            super::changed_region(size, [a, b], &left, &right),
            Some([[1, 0], [3, 4]])
        );
        assert_eq!(
            super::changed_region(size, [None, b], &[None; 20], &right),
            b
        );
        assert_eq!(
            super::changed_region(size, [b, None], &right, &[None; 20]),
            b
        );
        right = left;
        right[6] = Some(6);
        assert_eq!(super::changed_region(size, [a, a], &left, &right), None);
    }

    #[test]
    fn inundation_compares_the_unrounded_heights() {
        let sills = [12.5_f64, 12.5_f64.next_up(), f64::INFINITY, 12.5, 10.25];
        let order = SillOrder::new(&sills);
        for centre in sills {
            for stage in sills {
                for level in [stage.next_down(), stage, stage.next_up()] {
                    assert_eq!(order.cut(centre) < order.cut(level), centre < level);
                }
            }
        }
    }
}
