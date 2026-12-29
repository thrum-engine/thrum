//! Mark the columns and rows each light can touch, separately for every depth slice.
//! The intersection at a cell is its ordered set of candidate lights.

use glam::{Vec2, Vec3};

use super::{
    CAPACITY, ClusterHead, ClusterTable, Projection, RenderError, SyntheticPointLight,
    SyntheticView, X, Y, Z, Zeroable, bounds, bytes_of, ndc_index, pack_light, projected_axis,
};

const BITS: usize = u64::BITS as usize;

/// The log-spaced depths read by `local_radiance`. Half a pixel in either direction
/// covers all phases of the raster jitter, even in a small view.
struct Grid {
    planes: [f32; Z + 1],
    camera: glam::Mat4,
    focal: Vec2,
    jitter: Vec2,
}

impl Grid {
    fn new(view: &SyntheticView) -> Self {
        let Projection::Perspective {
            view: camera,
            fx,
            fy,
            near,
            far,
        } = view.projection()
        else {
            unreachable!("only a perspective view uses the axis lists")
        };
        Self {
            planes: std::array::from_fn(|i| near * (far / near).powf(i as f32 / Z as f32)),
            camera,
            focal: Vec2::new(fx, fy),
            jitter: view.jitter_extent().map_or(Vec2::ZERO, |[w, h]| {
                Vec2::new(1.0 / w as f32, 1.0 / h as f32)
            }),
        }
    }

    fn sphere(&self, light: SyntheticPointLight) -> (Vec3, f32) {
        let (origin, radius) = light.reach();
        let world = Vec3::from_array(origin);
        let point = self.camera.transform_point3(world);
        // Allow for rounding a translated point and for the tolerance on a cone's unit axis.
        let error = 64.0
            * f32::EPSILON
            * (1.0 + world.abs().max_element() + self.camera.w_axis.abs().max_element());
        (point, radius * 1.002 + error)
    }

    /// The largest cross section of a sphere in a slice is at the depth closest
    /// to its centre. Project a box that wide through just this slice. In particular
    /// a sphere crossing the eye plane no longer fills the screen at every depth.
    fn trim(
        &self,
        z: usize,
        (point, radius): (Vec3, f32),
        lo: &mut [usize; 3],
        hi: &mut [usize; 3],
    ) -> bool {
        // Overlap the slices slightly where the shader's logarithm decides between them.
        let near = self.planes[z] * 0.999;
        let far = self.planes[z + 1] * 1.001;
        let depth = -point.z;
        let front = near.max(depth - radius);
        let back = far.min(depth + radius);
        if front > back {
            return false;
        }
        let gap = (near - depth).max(depth - far).max(0.0);
        let width = (radius * radius - gap * gap).max(0.0).sqrt();
        for (i, cells) in [X, Y].into_iter().enumerate() {
            let (left, right) = projected_axis(point[i], width, front, back, self.focal[i]);
            let lower = left - self.jitter[i];
            let upper = right + self.jitter[i];
            if lower > 1.0 || upper < -1.0 {
                return false;
            }
            lo[i] = lo[i].max(ndc_index(lower, cells));
            hi[i] = hi[i].min(ndc_index(upper, cells));
            if lo[i] > hi[i] {
                return false;
            }
        }
        true
    }
}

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
        // Through four lights the independent GPU builder uses one box for every slice.
        let grid = (lights.len() > super::GPU_MAX_SOURCES).then(|| Grid::new(view));
        let mut columns = [[[0_u64; WORDS]; X]; Z];
        let mut rows = [[[0_u64; WORDS]; Y]; Z];
        for (index, &light) in lights.iter().enumerate() {
            pack_light(light, &mut self.lights);
            if !light.is_lit() {
                continue;
            }
            let Some((lo, hi)) = bounds(light, view) else {
                continue;
            };
            // A lamp in the player's hand may also light from a second position.
            let projected = grid
                .as_ref()
                .filter(|_| light.carried.and_then(|lamp| lamp.hand).is_none())
                .map(|grid| (grid, grid.sphere(light)));
            for z in lo[2]..=hi[2] {
                let (mut low, mut high) = (lo, hi);
                if let Some((grid, sphere)) = projected
                    && !grid.trim(z, sphere, &mut low, &mut high)
                {
                    continue;
                }
                for axis in [
                    &mut columns[z][low[0]..=high[0]],
                    &mut rows[z][low[1]..=high[1]],
                ] {
                    for set in axis {
                        set[index / BITS] |= 1 << (index % BITS);
                    }
                }
            }
        }
        // Neighbours often read the very same list, especially near the eye.
        // Give them the same offset. Low bits first preserves the order of addition.
        let mut previous = [0; WORDS];
        let mut head = ClusterHead::zeroed();
        for z in 0..Z {
            for row in &rows[z] {
                for column in &columns[z] {
                    let set = intersection(column, row);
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
    fn trimming_keeps_lamp_order_and_the_four_light_gpu_lists() {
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
        for count in [CAPACITY, 129, 128, 65, 64, 11, 63, 193, 5, 4, 3, 2] {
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
            if count <= super::super::GPU_MAX_SOURCES {
                assert!(lists(&table).eq(lists(&reference)), "{count} lamps");
            } else {
                let mut removed = 0;
                for (list, all) in lists(&table).zip(lists(&reference)) {
                    let mut original = all.as_chunks::<4>().0.iter();
                    for kept in list.as_chunks::<4>().0 {
                        assert!(original.any(|lamp| lamp == kept), "extra or reordered lamp");
                    }
                    removed += all.len() - list.len();
                }
                assert!(removed > 0);
            }
            assert!(table.indices.len() < reference.indices.len());
        }
    }

    #[test]
    fn a_light_across_the_eye_only_reaches_the_side_of_the_picture_it_shines_on() {
        let view = SyntheticView::perspective(
            [0.0; 3],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            1.2,
            1.6,
            0.05,
            100.0,
        )
        .unwrap();
        let lamp = SyntheticPointLight {
            position: [1.5, 0.0, -0.5],
            radius: 1.0,
            candela: [1.0; 3],
            ..SyntheticPointLight::DARK
        };
        let mut lights = [lamp; 5];
        lights[2].carried = Some(crate::lighting::lamps::CarriedLight {
            hand: Some([-0.1, 0.0, -0.1]),
            ..Default::default()
        });
        let table = ClusterTable::build(&lights, &view).unwrap();
        let cell = |x, z| lists(&table).nth((z * Y + Y / 2) * X + x).unwrap();
        let z = super::super::depth_index(1.0, 0.05, 100.0);
        // Previously all five filled the screen, even right next to the eye.
        assert_eq!(cell(0, 0), bytes_of(&2_u32));
        assert_eq!(cell(0, z), bytes_of(&2_u32));
        assert_eq!(
            cell(X - 1, z),
            bytemuck::cast_slice::<u32, u8>(&[0, 1, 2, 3, 4])
        );
    }

    fn check_slice(grid: &Grid, world: glam::Mat4, z: usize, lamp: SyntheticPointLight) -> usize {
        let (mut lo, mut hi) = ([0; 3], [X - 1, Y - 1, Z - 1]);
        let included = grid.trim(z, grid.sphere(lamp), &mut lo, &mut hi);
        let mut seen = 0;
        let (near, far) = (grid.planes[0], grid.planes[Z]);
        let (front, back) = (grid.planes[z], grid.planes[z + 1]);
        for depth in [front, front.midpoint(back), back] {
            let reverse_z = near * (far - depth) / (depth * (far - near));
            for y in 0..Y {
                for x in 0..X {
                    for offset in [0.001, 0.999] {
                        let ndc = Vec3::new(
                            (x as f32 + offset) * (2.0 / X as f32) - 1.0,
                            (y as f32 + offset) * (2.0 / Y as f32) - 1.0,
                            reverse_z,
                        );
                        let delta = world.project_point3(ndc) - Vec3::from_array(lamp.position);
                        if delta.length() < lamp.radius
                            && lamp.cone.is_none_or(|cone| {
                                delta.dot(Vec3::from_array(cone.direction))
                                    > delta.length() * cone.outer.cos()
                            })
                        {
                            seen += 1;
                            assert!(
                                included
                                    && (lo[0]..=hi[0]).contains(&x)
                                    && (lo[1]..=hi[1]).contains(&y),
                                "{lamp:?} missed ({x}, {y}, {z}) at depth {depth}"
                            );
                        }
                    }
                }
            }
        }
        seen
    }

    #[test]
    fn sphere_slices_cover_lit_points_near_cell_edges_and_depth_planes() {
        use crate::lighting::lamps::LightCone;
        let camera = SyntheticView::perspective(
            [2.0, 0.6, 4.0],
            [1.3, 0.4, -3.0],
            [0.0, 1.0, 0.0],
            1.1,
            1.7,
            0.02,
            250.0,
        )
        .unwrap();
        let light = |position, radius| SyntheticPointLight {
            position,
            radius,
            candela: [1.0; 3],
            ..SyntheticPointLight::DARK
        };
        let lights = [
            light([3.2, 0.6, 4.0], 1.4),
            light([-2.0, 1.8, -2.0], 3.0),
            light([11.0, 5.0, -10.0], 4.5),
            light([0.0, 2.0, -134.0], 100.0),
            SyntheticPointLight {
                cone: Some(LightCone {
                    direction: [0.0, 0.0, -1.0],
                    inner: 0.15,
                    outer: 0.31,
                }),
                ..light([0.0, 0.0, -1.5], 20.0)
            },
        ];
        for view in [
            camera,
            camera.with_jitter_phase(3, [29, 17]),
            camera.with_jitter_phase(6, [97, 61]),
        ] {
            let grid = Grid::new(&view);
            let world = view.raster_projection().inverse();
            for lamp in lights {
                let seen: usize = (0..Z).map(|z| check_slice(&grid, world, z, lamp)).sum();
                assert!(seen > 0, "no sample within {lamp:?}");
            }
        }
    }
}
