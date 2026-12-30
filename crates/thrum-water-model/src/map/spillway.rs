//! A prescribed lake feeds a lower, closed bowl through a broad sill.
//! The fixed tick owns its stage and the water travelling between the
//! basins. Presentation and queries share that inventory.
use super::{
    body::{Body, BodyKind},
    sills,
};
use crate::{Bed, WaterError};
use std::sync::Arc;
mod channel;
mod survey;
mod tick;
mod transit;
pub(super) use channel::Channel;
pub use channel::SpillPatch;
use survey::Strip;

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

impl Spillway {
    pub(super) fn prepare(
        bed: &Bed,
        bodies: &[Arc<Body>],
        barriers: &mut [Option<Arc<[f64]>>],
        source: usize,
        receiver: usize,
    ) -> Result<Self, WaterError> {
        let basin = |id: usize| {
            let Some(Body {
                kind: BodyKind::Basin { seed },
                stage,
                level,
                ..
            }) = bodies.get(id).map(AsRef::as_ref)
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
        let mut belongs = vec![false; bed.heights.len()];
        let mut left = sills::flood(bed, bodies, &[a, b], limit, &mut belongs);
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
        barriers[source] = Some(left.into());
        barriers[receiver] = Some(right.into());
        Ok(Self {
            source,
            receiver,
            strips,
            storage,
        })
    }

    /// Lowest elevation that the higher surface must exceed, in metres.
    pub fn crest(&self) -> f64 {
        self.strips[0].crest
    }

    pub(super) fn in_transit(&self, channel: &Channel, body: usize) -> f64 {
        if body == self.receiver {
            channel.held[1]
        } else if body == self.source {
            channel.held[0]
        } else {
            0.
        }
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
    use crate::{GRAVITY, Map, Profile, Stage};
    use std::time::Duration;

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
        assert!(map.wet_sample([8.0, 4.0]).is_none());
        let came = flow.advance(&mut map, second).expect("free flow");
        let expected = 2.0 * (2.0 / 3.0) * (GRAVITY * 2.0 / 3.0).sqrt();
        assert!((came - expected).abs() < 1e-12);
        let run = map.wet_sample([8.0, 4.0]).expect("shallow stream");
        assert!(run.row.current[0] > 0.0 && run.depth < 2.01);
        // The crest and the next step are still taking up water.
        assert!((map.spill_in_transit(1) - came).abs() < 1e-12);
        assert!(map.wet_sample([10.0, 4.0]).is_none());
        let rest = flow.advance(&mut map, second * 100).expect("fill");
        assert!((map.bodies[1].stage.value - 3.0).abs() < 1e-12);
        map.set_stage(0, 0.0).expect("recede");
        let start = flow
            .advance(&mut map, Duration::from_millis(100))
            .expect("reversal");
        assert!(start.abs() < 1e-12 && map.spill_in_transit(0) > 0.0);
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
    fn short_release_keeps_its_volume_and_travel_time_after_the_gate_closes() {
        let (mut map, flow) = two_pools();
        let dt = Duration::from_millis(100);
        map.set_stage(0, 3.0).expect("head");
        let admitted = flow.advance(&mut map, dt).expect("one pulse");
        assert!(admitted > 0. && map.spill_in_transit(1) > 0.);
        map.set_stage(0, 0.0).expect("shut off");
        let mut single = map.clone();
        let speed = (GRAVITY * 2. / 3.).sqrt();
        // Two 2 m sections, free fall of 0 m and 1 m respectively.
        let exit = flow.strips[0].paths[1][1].speed(1.);
        assert!(exit > speed && exit < (speed * speed + 2. * GRAVITY).sqrt());
        let delay = 2. / speed + 2. / exit;
        for n in 2..=14 {
            let received = flow.advance(&mut map, dt).expect("coast");
            let fraction = (f64::from(n) - delay / dt.as_secs_f64()).clamp(0., 1.);
            let stored = flow.volume(map.bodies[1].stage.value);
            assert!(received.abs() < 1e-12);
            assert!(
                (stored - fraction * admitted).abs() < 1e-12,
                "tick {n}: {stored}"
            );
            assert!((stored + map.spill_in_transit(1) - admitted).abs() < 1e-12);
            if n == 12 {
                flow.advance(&mut single, dt * 11).expect("one long step");
                assert!((single.spill_in_transit(1) - map.spill_in_transit(1)).abs() < 1e-12);
            }
        }
        assert!(map.spill_patch().is_none());
    }

    #[test]
    fn converging_streams_spend_their_head_only_once_as_the_flow_reverses() {
        let mut ground = Vec::new();
        for j in -18..=18 {
            for i in -17..=41 {
                let x = f64::from(i);
                let z = f64::from(j) * 1.16;
                ground.push(0.12 * x.hypot(z).min((x - 24.).hypot(z)));
            }
        }
        let bed = Bed::new([-17., -18.], 1., [59, 37], ground).expect("two conical hollows");
        let bodies = [0., 24.].map(|x| Body {
            name: format!("lake {x}"),
            kind: BodyKind::Basin { seed: [x, 0.] },
            level: 0.,
            stage: Stage {
                min: 0.,
                max: 1.9,
                value: 0.,
            },
            fetch: 1.,
            gains: [0.; 4],
        });
        let (mut map, flow) = Map::prepare_with_spillway(
            bed,
            bodies.into(),
            Profile {
                margin_height: 0.,
                swash_ratio: 0.,
            },
            0,
            1,
        )
        .expect("spillway");
        let mut budget = 0.;
        let mut peak = [0_f64; 2];
        let mut joined = 0;
        for i in 0..180 {
            let lake = 1.35 + 0.55 * (1. - (1. - f64::from(i) / 55.).abs()).clamp(0., 1.);
            map.set_stage(0, lake).expect("lake");
            budget += flow
                .advance(&mut map, Duration::from_secs(2))
                .expect("route");
            let pond = map.bodies[1].stage.value;
            let stored = flow.volume(pond) + map.spill_in_transit(0) + map.spill_in_transit(1);
            assert!(
                (stored - budget).abs() < 1e-8,
                "tick {i}: {stored} vs {budget}"
            );
            let ceiling = map
                .spill_patches()
                .map(|p| p.upper)
                .fold(lake.max(pond), f64::max);
            for j in -12..=12 {
                for k in 0..=32 {
                    let p = [8. + 0.5 * f64::from(k), 0.5 * f64::from(j)];
                    if let Some(wet) = map.wet_sample(p) {
                        let [u, v] = wet.row.current;
                        let energy = wet.row.level + (u * u + v * v) / (2. * GRAVITY);
                        assert!(
                            energy <= ceiling + 1e-10,
                            "tick {i}: {p:?} {wet:?} {energy} > {ceiling}"
                        );
                        peak[0] = peak[0].max(u);
                        peak[1] = peak[1].max(-u);
                    } else if j == 0 && pond > 0.35 && lake > 1.65 {
                        panic!("dry gap through the flow at tick {i}, {p:?}");
                    }
                }
            }
            if pond > 0.35 && lake > 1.65 {
                joined += 1;
            }
        }
        assert!(
            joined > 10 && peak[0] > 2.0 && peak[1] > 0.3,
            "{joined} {peak:?}"
        );
        assert!(
            map.bodies[1].stage.value >= flow.crest(),
            "the receding lake emptied the bowl"
        );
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
