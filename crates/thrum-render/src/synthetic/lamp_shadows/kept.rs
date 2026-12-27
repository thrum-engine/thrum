//! A lamp at rest only needs rays through what changed since its map was last made.
//! Keep the actual poses offered to the ray structure, including presentation interpolation.
//! Each map remembers changes within its own reach, even while it waits for its turn.

use glam::Vec3;

use super::{LampCarriers, LampMapRefresh, MAPS, map_of};
use crate::contribution::ShadowBounds;

type Lamp = [[f32; 4]; 5];
type Cones = [[f32; 4]; 4];
pub(super) const ALL: Cones = [[0.0, 0.0, 0.0, -1.0]; 4];
const NONE: Cones = [[0.0, 0.0, 0.0, 1.0]; 4];

fn placed(rows: &[f32; 12], bounds: [[f32; 3]; 2]) -> Option<ShadowBounds> {
    let [lo, hi] = bounds.map(Vec3::from_array);
    let mut low = Vec3::ZERO;
    let mut high = Vec3::ZERO;
    for (i, row) in rows.as_chunks::<4>().0.iter().enumerate() {
        let axis = Vec3::from_slice(row);
        let a = axis * lo;
        let b = axis * hi;
        // Allow for rounding in the ray structure and cancellation in large world coordinates.
        let margin = 0.001 + 1e-5 * (row[3].abs() + a.abs().max(b.abs()).element_sum());
        low[i] = row[3] + a.min(b).element_sum() - margin;
        high[i] = row[3] + a.max(b).element_sum() + margin;
    }
    ShadowBounds::new(low.to_array(), high.to_array())
}

/// The cone from the lamp tangent to the sphere around the box. Widen it a little
/// so a ray at the rim is traced even after normalisation in the shader.
fn cone(bounds: ShadowBounds, origin: Vec3) -> [f32; 4] {
    let [low, high] = bounds.corners().map(Vec3::from_array);
    let axis = (low - origin + (high - origin)) * 0.5;
    let radius = (high - low).length() * 0.5;
    let distance = axis.length();
    if !distance.is_finite() || !radius.is_finite() || distance <= radius {
        return ALL[0];
    }
    let sine = radius / distance;
    let cosine = (1.0 - sine * sine).sqrt() - 0.0001;
    (axis / distance).extend(cosine).to_array()
}

struct Pose {
    mesh: wgpu::Blas,
    rows: [f32; 12],
}

#[derive(Default)]
struct Map {
    lamp: Option<Lamp>,
    changed: [Option<ShadowBounds>; 4],
}

impl Map {
    fn moved(&mut self, bounds: ShadowBounds) {
        let Some(lamp) = self.lamp else { return };
        if !bounds.within_reach(lamp[0]) {
            return;
        }
        // Keep separated movers apart. Joining boxes is always safe, but can include the lamp
        // itself and make a whole map due even for two small changes on opposite sides.
        let [lo, hi] = bounds.corners().map(Vec3::from_array);
        let mut nearest = 0;
        let mut least = f32::INFINITY;
        for (i, entry) in self.changed.iter_mut().enumerate() {
            let Some(old) = *entry else {
                *entry = Some(bounds);
                return;
            };
            let [a, b] = old.corners().map(Vec3::from_array);
            let d = (lo - b).max(a - hi).max(Vec3::ZERO).length_squared();
            if d <= 0.0 {
                *entry = Some(old.union(bounds));
                return;
            }
            if d < least {
                least = d;
                nearest = i;
            }
        }
        let entry = &mut self.changed[nearest];
        *entry = entry.map(|old| old.union(bounds));
    }

    fn refresh(&mut self, lamp: Lamp) -> Cones {
        let changed = std::mem::take(&mut self.changed);
        // A carrier can change which pieces the rays pass through without moving the lamp.
        if super::faces::carrier(&lamp).is_some() {
            self.lamp = None;
            return ALL;
        }
        if self.lamp.replace(lamp) != Some(lamp) {
            return ALL;
        }
        let origin = Vec3::from_slice(&lamp[0]);
        changed.map(|bounds| bounds.map_or(NONE[0], |b| cone(b, origin)))
    }
}

#[derive(Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Submitted,
    Poses,
    Maps,
}

#[derive(Default)]
pub(in crate::synthetic) struct Kept {
    pub(in crate::synthetic) carried: Vec<(u32, [f32; 3])>,
    poses: Vec<Pose>,
    replaced: bool,
    stage: Stage,
    count: usize,
    maps: [Map; MAPS],
    beyond: bool,
    contributed: bool,
}

impl Kept {
    pub(in crate::synthetic) fn begin(&mut self, contributed: bool) {
        if self.stage != Stage::Submitted {
            // A recording that was never submitted cannot supply any of the maps.
            self.maps = Default::default();
        }
        self.replaced = false;
        self.stage = Stage::Poses;
        self.count = 0;
        self.contributed = contributed;
    }

    pub(in crate::synthetic) fn caster(
        &mut self,
        mesh: &wgpu::Blas,
        rows: [f32; 12],
        bounds: [[f32; 3]; 2],
    ) {
        let i = self.count;
        self.count += 1;
        let Some(old) = self.poses.get_mut(i) else {
            self.poses.push(Pose {
                mesh: mesh.clone(),
                rows,
            });
            self.replaced = true;
            return;
        };
        if old.mesh != *mesh {
            old.mesh = mesh.clone();
            self.replaced = true;
        } else if old.rows.map(f32::to_bits) == rows.map(f32::to_bits) {
            return;
        } else if let Some((before, after)) = placed(&old.rows, bounds).zip(placed(&rows, bounds)) {
            let swept = before.union(after);
            for map in &mut self.maps {
                map.moved(swept);
            }
        } else {
            self.replaced = true;
        }
        old.rows = rows;
    }

    pub(super) fn faces(&mut self, beyond: bool) {
        self.beyond = beyond;
    }

    pub(super) fn cones(&mut self, due: &LampMapRefresh, carriers: &mut LampCarriers) {
        let valid = self.stage == Stage::Poses;
        self.stage = Stage::Maps;
        if self.replaced || self.poses.len() != self.count {
            self.poses.truncate(self.count);
            self.maps = Default::default();
        }
        // Neither the extra ray instances nor the cube faces give us their previous poses.
        if self.contributed || self.beyond || !valid {
            self.maps = Default::default();
            return;
        }
        for lamp in &due.maps[..due.count[0] as usize] {
            let index = map_of(lamp);
            carriers.cones[index] = self.maps[index].refresh(*lamp);
        }
    }

    pub(super) fn submitted(&mut self) {
        if self.stage != Stage::Maps {
            self.maps = Default::default();
        }
        self.stage = Stage::Submitted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable as _;

    fn due() -> LampMapRefresh {
        let mut due = LampMapRefresh::zeroed();
        due.count[0] = 1;
        due.maps[0][0][3] = 10.0;
        due.maps[0][1][3] = 3.0;
        due
    }

    fn trace(kept: &mut Kept, due: &LampMapRefresh) -> Cones {
        let mut carriers = super::super::shone_through(due, &[]);
        kept.cones(due, &mut carriers);
        carriers.cones[3]
    }

    #[test]
    fn only_a_submitted_map_of_the_same_lamp_and_known_casters_is_reused() {
        let mut kept = Kept::default();
        let mut due = due();
        for (extra, faces, submit, expected) in [
            (false, false, true, ALL),
            (false, false, false, NONE),
            (false, false, true, ALL),
            (false, true, true, ALL),
            (false, false, true, ALL),
            (false, false, true, NONE),
            (true, false, true, ALL),
            (false, false, true, ALL),
            (false, false, true, NONE),
        ] {
            kept.begin(extra);
            kept.faces(faces);
            assert_eq!(trace(&mut kept, &due), expected);
            if submit {
                kept.submitted();
            }
        }
        for lane in [0, 1, 2, 3, 3] {
            due.maps[0][lane][if lane == 3 { 3 } else { 0 }] += 1.0;
            kept.begin(false);
            assert_eq!(trace(&mut kept, &due), ALL);
            kept.submitted();
        }
    }

    #[test]
    fn distant_motion_is_free_and_the_fifth_move_still_casts() {
        let lamp = due().maps[0];
        let mut map = Map::default();
        let around =
            |at: Vec3| ShadowBounds::new((at - 0.1).to_array(), (at + 0.1).to_array()).unwrap();
        assert_eq!(map.refresh(lamp), ALL);
        map.moved(around(11.0 * Vec3::X));
        assert_eq!(map.refresh(lamp), NONE);
        let changes = [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            -Vec3::X,
            Vec3::new(1.0, 0.25, 0.0),
        ];
        for at in changes {
            map.moved(around(at * 6.0));
        }
        let cones = map.refresh(lamp);
        assert!(cones.iter().all(|c| c[3] > 0.9));
        for at in changes {
            assert!(
                cones
                    .iter()
                    .any(|c| Vec3::from_slice(c).dot(at.normalize()) >= c[3])
            );
        }
        map.moved(around(Vec3::ZERO));
        assert_eq!(map.refresh(lamp)[0], ALL[0]);
    }

    #[test]
    fn a_map_that_waited_sees_both_ends_of_every_move() {
        let mut kept = Kept::default();
        let due = due();
        kept.begin(false);
        assert_eq!(trace(&mut kept, &due), ALL);
        kept.submitted();
        for y in [-1.0, 1.0] {
            kept.begin(false);
            kept.maps[3].moved(
                placed(
                    &[0.0, -0.5, 0.0, 5.0, 0.25, 0.0, 0.0, y, 0.0, 0.0, 0.5, 0.0],
                    [[-1.0; 3], [1.0; 3]],
                )
                .unwrap(),
            );
            trace(&mut kept, &LampMapRefresh::zeroed());
            kept.submitted();
        }
        kept.begin(false);
        let cones = trace(&mut kept, &due);
        let cone = cones[0];
        assert!(cone[3] > 0.9);
        for x in [4.5, 5.5] {
            for y in [-1.25, 1.25] {
                for z in [-0.5, 0.5] {
                    assert!(
                        cones.iter().any(|c| Vec3::from_slice(c)
                            .dot(Vec3::new(x, y, z).normalize())
                            >= c[3])
                    );
                }
            }
        }
        kept.submitted();
        kept.begin(false);
        assert_eq!(trace(&mut kept, &due), NONE);
    }
}
