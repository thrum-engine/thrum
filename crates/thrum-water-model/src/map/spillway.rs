//! A prescribed lake feeds a lower, closed bowl through a broad sill.
//! The fixed tick owns its stage. Both presentation and queries still
//! sample the usual per-basin levels and connectivity tables.
use super::{Arc, Bed, Body, BodyKind, HollowsProfile, Map, Profile, WaterError, sills};
use crate::GRAVITY;
use std::time::Duration;
mod channel;
pub use channel::SpillPatch;
use channel::Strip;

/// Prepared cross-section and storage curve between two basin seeds.
/// Only the receiving basin stores water. The source is an imposed boundary.
pub struct Spillway {
    source: usize,
    receiver: usize,
    strips: Vec<Strip>,
    storage: Vec<Storage>,
}

#[derive(Clone, Copy)]
struct Storage {
    level: f64,
    volume: f64,
    area: f64,
}

impl Map {
    /// Prepare a gauged lake and a bowl that fills and drains through a sill.
    /// Both seeds compete for cells in one flood. Advance the returned
    /// [Spillway] once per fixed tick after setting the source stage.
    /// # Errors
    /// As [Self::prepare]. Both basins must move, share a maximum level and
    /// have a resolved dividing ridge. The receiver must be one open bowl.
    pub fn prepare_with_spillway(
        bed: Bed,
        bodies: Vec<Body>,
        profile: Profile,
        source: usize,
        receiver: usize,
    ) -> Result<(Self, Arc<Spillway>), WaterError> {
        let (mut map, flow) =
            Self::prepare_basins(bed, bodies, profile, HollowsProfile::default(), |map| {
                Spillway::prepare(map, source, receiver)
            })?;
        let flow = Arc::new(flow);
        let patch = flow.patch(&map);
        map.spill = Some((Arc::clone(&flow), patch));
        Ok((map, flow))
    }

    /// The area currently receiving overland discharge. Absent for still basins.
    pub fn spill_patch(&self) -> Option<&SpillPatch> {
        let (_, patch) = self.spill.as_ref()?;
        (!patch.columns.is_empty()).then_some(patch)
    }

    pub(super) fn refresh_spill(&mut self) {
        if let Some((flow, _)) = &self.spill {
            self.spill = Some((Arc::clone(flow), flow.patch(self)));
        }
    }

    /// Whether a layer for moving water over the sill is needed.
    pub fn has_spillway(&self) -> bool {
        self.spill.is_some()
    }
}

impl Spillway {
    fn prepare(map: &mut Map, source: usize, receiver: usize) -> Result<Self, WaterError> {
        let basin = |id| {
            let Some(Body {
                kind: BodyKind::Basin { seed },
                stage,
                level,
                ..
            }) = map.body(id)
            else {
                return Err(WaterError::new("spillway", "expected two basin seeds"));
            };
            if stage.min >= stage.max {
                return Err(WaterError::new("spillway", "fixed stage"));
            }
            Ok((*seed, level + stage.min, level + stage.max))
        };
        let (a, _, upper) = basin(source)?;
        let (b, floor, limit) = basin(receiver)?;
        if upper.to_bits() != limit.to_bits() {
            return Err(WaterError::new("spillway", "different maximum levels"));
        }
        let bed = &map.bed;
        let mut belongs = vec![false; bed.heights.len()];
        let mut left = sills::flood(bed, &map.bodies, &[a, b], limit, &mut belongs);
        let mut right = vec![f64::INFINITY; left.len()];
        let mut floors = Vec::new();
        for (i, &inside) in belongs.iter().enumerate() {
            if inside {
                std::mem::swap(&mut left[i], &mut right[i]);
                let ground = bed.heights[i];
                // An internal barrier would require another inventory at
                // the jump. A single level could not conserve that volume.
                if right[i] > ground + 1e-9 {
                    return Err(WaterError::new("spillway", "receiver has a perched hollow"));
                }
                floors.push(ground);
            }
        }
        let mut strips = Vec::new();
        for (i, &high) in left.iter().enumerate().filter(|(_, h)| h.is_finite()) {
            for j in bed.neighbours(i) {
                if right[j].is_finite() {
                    strips.push(Strip::survey(bed, high.max(right[j]), [i, j], &belongs));
                }
            }
        }
        strips.sort_unstable_by(|a, b| a.crest.total_cmp(&b.crest));
        let Some(lowest) = strips.first().map(|strip| strip.crest) else {
            return Err(WaterError::new("spillway", "no shared sill"));
        };
        let storage = storage_curve(floors, bed.spacing * bed.spacing);
        if floor > storage[0].level
            || storage[0].level >= lowest
            || !left.iter().any(|&s| s < lowest)
        {
            return Err(WaterError::new(
                "spillway",
                "separate bowl and dry stage required",
            ));
        }
        map.sills[source] = Some(left.into());
        map.sills[receiver] = Some(right.into());
        Ok(Self {
            source,
            receiver,
            strips,
            storage,
        })
    }

    fn patch(&self, map: &Map) -> Arc<SpillPatch> {
        Arc::new(SpillPatch::sample(
            map,
            [self.source, self.receiver],
            &self.strips,
        ))
    }

    /// Lowest elevation that the higher surface must exceed, in metres.
    pub fn crest(&self) -> f64 {
        self.strips[0].crest
    }

    /// Signed volume received in m³, negative during return flow. At most
    /// the water above the sill can leave. The source keeps its imposed level.
    /// # Errors
    /// Refuses a map other than the one prepared with this spillway or its clones.
    pub fn advance(&self, map: &mut Map, step: Duration) -> Result<f64, WaterError> {
        if map
            .spill
            .as_ref()
            .is_none_or(|(flow, _)| !std::ptr::eq(flow.as_ref(), self))
        {
            return Err(WaterError::new("spillway", "unrelated map"));
        }
        let level = |id: usize| map.bodies[id].level + map.bodies[id].stage.value;
        let lake = level(self.source);
        let pond = level(self.receiver);
        let high = lake.max(pond);
        let low = lake.min(pond);
        if high <= self.crest() || high <= low || step.is_zero() {
            return Ok(0.0);
        }
        let volume = self.volume(pond);
        let equilibrium = self.volume(lake.max(self.crest()));
        let bound = (equilibrium - volume).abs();
        let flux: f64 = self
            .strips
            .iter()
            .take_while(|strip| strip.crest < high)
            .map(|strip| discharge(high - strip.crest, low - strip.crest))
            .sum();
        let change = (map.bed.spacing * flux * step.as_secs_f64())
            .min(bound)
            .copysign(lake - pond);
        let target = if change.abs() >= bound {
            lake.max(self.crest())
        } else {
            self.level(volume + change)
        };
        let body = &map.bodies[self.receiver];
        map.set_stage(
            self.receiver,
            (target - body.level).clamp(body.stage.min, body.stage.max),
        )?;
        let body = &map.bodies[self.receiver];
        Ok(self.volume(body.level + body.stage.value) - volume)
    }

    fn volume(&self, level: f64) -> f64 {
        let index = self.storage.partition_point(|k| k.level <= level);
        let k = self.storage[index.saturating_sub(1)];
        k.volume + k.area * (level - k.level).max(0.0)
    }

    fn level(&self, volume: f64) -> f64 {
        let index = self.storage.partition_point(|k| k.volume <= volume);
        let k = self.storage[index.saturating_sub(1)];
        k.level + (volume - k.volume) / k.area
    }
}

// Free overflow runs at critical depth. Submerged flow slows with
// back pressure, joining the free branch at exactly the same flux.
fn discharge(head: f64, tail: f64) -> f64 {
    let depth = (head * (2.0 / 3.0)).max(tail);
    depth * (2.0 * GRAVITY * (head - depth)).sqrt()
}

fn storage_curve(mut ground: Vec<f64>, area: f64) -> Vec<Storage> {
    ground.sort_unstable_by(f64::total_cmp);
    let mut knots = Vec::new();
    let mut section = Storage {
        level: ground[0],
        volume: 0.0,
        area: 0.0,
    };
    for level in ground {
        if level > section.level {
            knots.push(section);
            section.volume += (level - section.level) * section.area;
            section.level = level;
        }
        section.area += area;
    }
    knots.push(section);
    knots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stage;

    fn two_pools() -> (Map, Arc<Spillway>) {
        let mut ground = vec![6.0; 7 * 5];
        ground[15..20].copy_from_slice(&[0.0, 1.0, 2.0, 1.0, 0.0]);
        let bed = Bed::new([0.0; 2], 2.0, [7, 5], ground).expect("bed");
        let bodies = [2.0, 10.0].map(|x| Body {
            name: format!("pool {x}"),
            kind: BodyKind::Basin { seed: [x, 4.0] },
            level: 0.0,
            stage: Stage {
                min: 0.0,
                max: 3.0,
                value: 0.0,
            },
            fetch: 1.0,
            gains: [0.0; 4],
        });
        let profile = Profile {
            margin_height: 0.0,
            swash_ratio: 0.0,
        };
        Map::prepare_with_spillway(bed, bodies.into(), profile, 0, 1).expect("spillway")
    }

    #[test]
    fn overtopping_budgets_the_strip_and_retains_the_water_below_the_sill() {
        let (mut map, flow) = two_pools();
        let second = Duration::from_secs(1);
        map.set_stage(0, 2.0).expect("to crest");
        assert!(flow.advance(&mut map, second).expect("closed").abs() < 1e-12);
        map.set_stage(0, 3.0).expect("one metre head");
        assert!(map.bodies[1].stage.value.abs() < 1e-12);
        // The channel can already run over the bed before the first
        // fixed step adds volume to the still pool.
        let run = map.wet_sample([8.0, 4.0]).expect("shallow stream");
        assert!(run.row.current[0] > 0.0 && run.depth < 2.01);
        let came = flow.advance(&mut map, second).expect("free flow");
        let expected = 2.0 * (2.0 / 3.0) * (GRAVITY * 2.0 / 3.0).sqrt();
        assert!((came - expected).abs() < 1e-12);
        let sample = map.wet_sample([10.0, 4.0]).expect("now wet");
        assert!((sample.depth - expected / 4.0).abs() < 1e-12);
        let rest = flow.advance(&mut map, second * 100).expect("fill");
        assert!((map.bodies[1].stage.value - 3.0).abs() < 1e-12);
        map.set_stage(0, 0.0).expect("recede");
        let reverse = map.wet_sample([4.0, 4.0]).expect("return flow");
        assert!(reverse.row.current[0] < 0.0);
        let drained = flow.advance(&mut map, second * 100).expect("backflow");
        assert!(drained < 0.0);
        // Two submerged cells, two metres and one metre deep, each 4 m².
        assert!((came + rest + drained - 12.0).abs() < 1e-12);
        assert!(flow.advance(&mut map, second).expect("retained").abs() < 1e-12);
        assert!((map.bodies[1].stage.value - 2.0).abs() < 1e-12);
    }

    #[test]
    fn submerged_flow_slows_and_does_not_cross_between_maps() {
        let (mut map, flow) = two_pools();
        let dt = Duration::from_millis(100);
        assert!(flow.advance(&mut two_pools().0, dt).is_err());
        map.set_stage(0, 3.0).expect("head");
        let free = flow.advance(&mut map.clone(), dt).expect("free");
        map.set_stage(1, 2.99).expect("nearly level");
        let drowned = flow.advance(&mut map, dt).expect("slowed");
        assert!(0.0 < drowned && drowned < free * 0.3);
        assert!((drowned - 0.1 * 2.0 * 0.99 * (2.0 * GRAVITY * 0.01).sqrt()).abs() < 1e-12);
    }
}
