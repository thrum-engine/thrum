//! Generation, placement and growing strength of the spheres at a lattice site.
use super::clusters::{Cluster, Key};
use super::shape::{HeapedCell, HeapedPuff, HeapedShape, HeapedSphere};
use crate::{Cell, Field, Parameters, smooth};
use std::f64::consts::TAU;

impl Field {
    #[expect(clippy::cast_possible_truncation, reason = "generation is a floor")]
    fn visit_heaped_generations(
        &self,
        [i, j]: [i64; 2],
        time: f64,
        coverage: f64,
        share: f64,
        mut visit: impl FnMut(Cell, f64, f64),
    ) {
        let generation = (time / self.profile.period - self.random(i, j, 0, 1)).floor() as i64;
        let selection = 0.95 * smooth(coverage / 0.6);
        for g in [generation.wrapping_sub(1), generation] {
            let cell = self.cell(i, j, g);
            let age = (time - cell.birth) / cell.life;
            let selected = smooth((selection - cell.threshold) / 0.15);
            let strength = (std::f64::consts::PI * age).sin().powi(2) * selected * share;
            if strength > 0.0 && (0.0..1.0).contains(&age) {
                visit(cell, age, strength);
            }
        }
    }

    /// Visit every evolved puff of one air-frame lattice site.
    ///
    /// A consumer gathering spheres for a region visits the sites intersecting
    /// it and their immediate neighbours, exactly once each.
    pub fn visit_heaped_puffs(
        &self,
        site: [i64; 2],
        time: f64,
        parameters: Parameters,
        share: f64,
        mut visit: impl FnMut(HeapedPuff),
    ) {
        self.visit_heaped_cells(site, time, parameters, share, |cell| {
            self.heaped_shape(&cell).puffs(&cell).for_each(&mut visit);
        });
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "site coordinates are floors"
    )]
    pub(super) fn with_clusters<R>(
        &self,
        air: [f64; 2],
        time: f64,
        coverage: f64,
        share: f64,
        fade: f64,
        evaluate: impl FnOnce(&[Cluster]) -> R,
    ) -> R {
        if coverage <= 0.0 || share <= 0.0 {
            return evaluate(&[]);
        }
        let site = air.map(|axis| (axis / self.profile.pitch).floor() as i64);
        let key = Key {
            fade,
            site,
            time,
            coverage,
            share,
        };
        self.neighbourhoods
            .evaluate(key, || self.clusters(key), evaluate)
    }

    fn clusters(&self, key: Key) -> Vec<Cluster> {
        // This cache belongs to one field. Its seed, pitch, period and mature
        // geometry cannot change, so the key needs only the varying inputs.
        let depth = self.types[self.types.len() - 1].depth;
        let mut clusters = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                let i = key.site[0].wrapping_add(dx);
                let j = key.site[1].wrapping_add(dz);
                self.visit_heaped_generations(
                    [i, j],
                    key.time,
                    key.coverage,
                    key.share,
                    |cell, age, strength| {
                        clusters.push(Cluster {
                            shape: self.shape(cell, depth, key.fade),
                            cell: HeapedCell {
                                cell,
                                age,
                                strength,
                                base: 0.0,
                            },
                        });
                    },
                );
            }
        }
        clusters
    }

    /// Visit the evolved cells of one air-frame lattice site, without their spheres.
    pub fn visit_heaped_cells(
        &self,
        site: [i64; 2],
        time: f64,
        parameters: Parameters,
        share: f64,
        mut visit: impl FnMut(HeapedCell),
    ) {
        let kind = self.kind(parameters.kind);
        let share = (1.0 - kind.deck) * share;
        if parameters.coverage <= 0.0 || share <= 0.0 {
            return;
        }
        self.visit_heaped_generations(
            site,
            time,
            parameters.coverage,
            share,
            |cell, age, strength| {
                visit(HeapedCell {
                    cell,
                    age,
                    strength,
                    base: kind.base,
                });
            },
        );
    }

    /// Work out the spheres of a cell.
    pub fn heaped_shape(&self, cell: &HeapedCell) -> HeapedShape {
        // The heaped type supplies mature geometry. Type changes move the
        // same spheres vertically by changing the cell share.
        let depth = self.types[self.types.len() - 1].depth;
        self.shape(cell.cell, depth, self.profile.puff_fade)
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bounded nonnegative hash counts"
    )]
    pub(super) fn shape(&self, cell: Cell, depth: [f64; 2], fade: f64) -> HeapedShape {
        let [i, j, g] = cell.identity;
        let hash = |thermal: u32, level: u32, stream: u32| {
            self.random(i, j, g, 100 + thermal * 2048 + level * 16 + stream)
        };
        let count = 2 * (5 + (4.0 * hash(0, 0, 1)) as u32);
        let width = cell.radius.min(self.profile.pitch * 0.60);
        let depth = depth[0] + (depth[1] - depth[0]) * cell.depth;
        let mut puffs = Vec::new();
        for thermal in 0..count {
            let h = |level, stream| hash(thermal + 1, level, stream);
            let rho = 0.56 * width * h(0, 2).sqrt();
            let (s, c) = (TAU * h(0, 3)).sin_cos();
            let reach =
                depth * (1.0 - (rho / width).powi(2)).powf(0.8) * (0.4 + 0.6 * h(0, 4).powf(1.5));
            let size = width * (0.26 + 0.2 * h(0, 5));
            // Small, shallow thermals still have room for several levels.
            let mut radius = size.max(0.4 * fade).min(2.0 * fade).min(0.55 * reach);
            // Keep rounded shoulders where neighbouring thermals meet the base.
            let root_height = (0.35 + 0.30 * h(0, 14)) * radius;
            let mut centre = [rho * c, root_height, rho * s];
            for level in 0..=4 {
                puffs.push(HeapedSphere { centre, radius });
                for child in 0..4 + (3.0 * h(level, 6)) as u32 {
                    let sample = level * 8 + child + 8;
                    let (ps, pc) = (25.0 + 80.0 * h(sample, 7)).to_radians().sin_cos();
                    let (ts, tc) = (TAU * h(sample, 8)).sin_cos();
                    let distance = 0.85 * radius;
                    puffs.push(HeapedSphere {
                        centre: [
                            centre[0] + distance * ps * tc,
                            centre[1] + distance * pc,
                            centre[2] + distance * ps * ts,
                        ],
                        radius: radius * (0.36 + 0.24 * h(sample, 9)),
                    });
                }
                if centre[1] + radius >= reach {
                    break;
                }
                let (s, c) = (TAU * h(level, 10)).sin_cos();
                let lean = 0.7 * radius * h(level, 11);
                centre[0] += lean * c;
                centre[1] += radius * (0.7 + 0.3 * h(level, 12));
                centre[2] += lean * s;
                radius *= 0.76 + 0.16 * h(level, 13);
            }
        }
        // Fit the whole cluster around its condensation base so the stacks
        // and their shoulders keep the same proportions.
        let reach = puffs
            .iter()
            .map(|p| p.centre[0].hypot(p.centre[2]) + p.radius)
            .fold(0.0, f64::max);
        let top = puffs
            .iter()
            .map(|p| p.centre[1] + p.radius)
            .fold(0.0, f64::max);
        let scale = 1.0_f64.min(cell.radius / reach).min(depth / top);
        for puff in &mut puffs {
            puff.radius *= scale;
            puff.centre[0] = cell.centre[0] + puff.centre[0] * scale;
            puff.centre[1] *= scale;
            puff.centre[2] = cell.centre[1] + puff.centre[2] * scale;
        }
        HeapedShape {
            spheres: puffs,
            reach: reach * scale,
            top: top * scale,
        }
    }
}
