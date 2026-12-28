//! Return a solved entry to the wave field. Collapse pressure samples from
//! the same tick by matching spatial and temporal moments. The GPU already
//! projects elliptical Gaussians and advances each at its own age.
use super::{BodyPressure, Collision, Kick, Mailbox, SprayPath};
use std::f64::consts::PI;
use thrum_water_model::{EntryEnd, EntryLoad, GRAVITY, Impulse, WATER_DENSITY, WaterEntry};

#[derive(Clone, Copy)]
pub(super) struct Footprint {
    pub(super) axis: [f32; 2],
    pub(super) width: [f32; 2],
}

#[derive(Default)]
struct Load {
    weight: f64,
    time: f64,
    place: [f64; 2],
    spread: [f64; 3],
    impulse: [f64; 3],
    loss: f64,
}

impl Load {
    fn add(&mut self, load: EntryLoad) {
        self.loss += load.loss;
        for (sum, j) in self.impulse.iter_mut().zip(load.impulse) {
            *sum += j;
        }
        let weight = load.impulse[1].abs();
        if weight == 0. {
            return;
        }
        let share = weight / (self.weight + weight);
        let x = load.place[0] - self.place[0];
        let z = load.place[1] - self.place[1];
        self.place[0] += share * x;
        self.place[1] += share * z;
        self.time += share * (load.time - self.time);
        // Parallel axis theorem. A translating patch can travel many
        // times its width while the host is between ticks.
        for ((sum, local), shift) in
            self.spread
                .iter_mut()
                .zip(load.spread)
                .zip([x * x, x * z, z * z])
        {
            *sum += weight * local + self.weight * share * shift;
        }
        self.weight += weight;
    }

    fn ellipse(&self, core: f64) -> (f64, [f64; 2]) {
        let [xx, xz, zz] = self.spread.map(|s| s / self.weight);
        let heading = 0.5 * (2. * xz).atan2(xx - zz);
        let delta = 0.5 * (xx - zz).hypot(2. * xz);
        let half = xx.midpoint(zz);
        (
            heading,
            [half + delta, half - delta].map(|v| (v.max(0.) + core * core).sqrt()),
        )
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the wave projection uses GPU metres"
    )]
    fn footprint(&self, core: f64) -> Footprint {
        let (heading, width) = self.ellipse(core);
        let (s, c) = heading.sin_cos();
        Footprint {
            axis: [c as f32, s as f32],
            width: width.map(|v| v as f32),
        }
    }
}

impl BodyPressure {
    /// Continuing support from a free solid. Include alongside the
    /// other reactions for this tick. Brief entries are posted separately
    /// with [`Mailbox::post_entry`]. Fully submerged forces stay underwater.
    #[must_use]
    pub fn from_solid(id: u32, solid: &thrum_water_model::TranslatingSolid) -> Option<Self> {
        let mut load = Load::default();
        for &piece in solid.surface_loads() {
            load.add(piece);
        }
        if load.weight == 0. {
            return None;
        }
        let (heading, footprint) = load.ellipse(solid.radius());
        Some(Self {
            id,
            place: load.place,
            heading,
            footprint,
            force: load.impulse[1] / solid.at(1.).time,
        })
    }
}

impl Mailbox {
    /// Move water swept by a submerged surface, with one distinct ID
    /// per sign and per solid. The equivalent horizontal radius is in
    /// metres. This consumes one impulse slot without emitting spray.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    #[expect(clippy::cast_possible_truncation, reason = "fractional GPU time")]
    pub fn post_displacement(
        &self,
        id: u64,
        tick: u64,
        radius: f64,
        volume: thrum_water_model::SweptVolume,
    ) {
        if !(0.0..=1.0).contains(&volume.fraction)
            || !volume.volume.is_finite()
            || volume.volume == 0.
            || !volume.depth.is_finite()
            || volume.depth < 0.
            || !radius.is_finite()
            || radius <= 0.
        {
            return;
        }
        // Pressure at depth preferentially suppresses short waves. Use
        // a wider normalized kernel, retaining the integrated volume.
        let width = radius.hypot(volume.depth);
        let mut kick = Kick::impact(
            Impulse {
                id,
                tick,
                place: volume.place,
                radius: width,
                vertical: 0.,
            },
            0.,
        );
        kick.volume = volume.volume;
        kick.remaining = Some((1. - volume.fraction) as f32);
        self.post_kick(kick);
    }

    /// Return the reaction of a resolved entry to the water. Use a unique
    /// ID for this crossing. The first touch occurs a fraction of the way
    /// through `tick`, at a cadence of `dt` seconds per tick. The advancing
    /// contact angle through water is in radians. A crossing owns its time
    /// interval. Resume ordinary reactions only after its last point.
    ///
    /// The caller commits to this brief path, including any later ticks,
    /// when it posts the entry. Invalid clocks and angles are ignored.
    ///
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite nonnegative tick offset and fractional GPU age"
    )]
    pub fn post_entry(
        &self,
        id: u64,
        tick: u64,
        fraction: f64,
        dt: f64,
        entry: &WaterEntry,
        contact_angle: f64,
    ) {
        if !(0.0..=1.0).contains(&fraction)
            || !(0.0..=PI).contains(&contact_angle)
            || !dt.is_normal()
            || dt <= 0.
            || !(entry.last().time / dt).is_finite()
        {
            return;
        }
        let mut total = Load::default();
        for part in entry.loads() {
            total.add(part);
        }
        if total.weight == 0. {
            return;
        }
        let radius = entry.radius();
        let aperture = entry.cavity_radius(contact_angle);
        // Keep the entire reaction to a fast, compact plunge together.
        // The returning column reserves its impulse from this same pulse.
        let compact = entry.end() == EntryEnd::Submerged
            && entry.last().time < (radius / GRAVITY).sqrt()
            && aperture > 0.;
        let mut burst = 0.5 * total.loss;
        // A Gaussian of width sigma in deep water has wave energy
        // J²/(16 sqrt(pi) rho sigma³). Bound even a coherent sum of
        // pulses by half the lost work. The rest can feed foam and spray.
        // Add the core in quadrature to the measured pressure footprint.
        let energy_width = if burst > 0. {
            (total.weight.powi(2) / (16. * PI.sqrt() * WATER_DENSITY * burst)).cbrt()
        } else {
            0.
        };
        let core = energy_width.max(if compact {
            0.75_f64.sqrt() * radius
        } else {
            0.5 * radius
        });
        let [jx, jy, jz] = total.impulse;
        let age = |seconds: f64| fraction + seconds / dt;
        // A fast moving load opens two flanks along its track. Fit the
        // travel before grouping by tick; averaging into a single wave
        // impulse at low rates must not shorten or delay the spray.
        let mut path = entry.loads().filter(|p| p.impulse[1] > 0.);
        let sweep = path.next().zip(path.last()).and_then(|(first, last)| {
            let dx = last.place[0] - first.place[0];
            let dz = last.place[1] - first.place[1];
            let span = last.time - first.time;
            (!compact && span > 0. && dx.hypot(dz) > 1.3 * radius).then(|| {
                (
                    age(first.time),
                    SprayPath {
                        place: first.place,
                        remaining: Some((1. - age(first.time).fract()) as f32),
                        travel: [
                            dx as f32,
                            dz as f32,
                            span as f32,
                            ((total.time - first.time) / span).clamp(0., 1.) as f32,
                        ],
                    },
                )
            })
        });
        let mut post = |load: &Load| {
            if load.weight == 0. {
                return;
            }
            let instant = age(load.time);
            let Some(tick) = tick.checked_add(instant as u64) else {
                return;
            };
            let impulse = Impulse {
                id,
                tick,
                place: load.place,
                radius,
                vertical: load.impulse[1],
            };
            let mut kick = Kick::impact(impulse, 0.);
            kick.remaining = Some((1. - instant.fract()) as f32);
            kick.footprint = Some(load.footprint(core));
            // Eject once per crossing. Use the momentum of the entire
            // contact to infer the mass, not that of the first slice.
            if impulse.vertical > 0. && jy > 0. && burst > 0. {
                kick.work_j = std::mem::take(&mut burst);
                kick.spray_vertical = jy;
                if let Some((start, path)) = sweep
                    && start as u64 == instant as u64
                {
                    kick.spray_path = Some(path);
                }
                let kind = if compact && aperture > 0. {
                    kick.air =
                        super::air::Intake::Pocket(super::air::Descent::new(entry, load.time));
                    Collision::Sphere(aperture)
                } else {
                    if aperture == 0. && entry.cavity_radius(PI) > 0. {
                        kick.air = super::air::Intake::Wetted;
                    }
                    Collision::Oblique([-jx, -jz])
                };
                self.collide(kick, kind);
            } else {
                self.post_kick(kick);
            }
        };
        if compact {
            post(&total);
            return;
        }
        let mut group = Load::default();
        let mut page = 0;
        for part in entry.loads() {
            let at = age(part.time) as u64;
            if page != at {
                post(&group);
                group = Load::default();
                page = at;
            }
            group.add(part);
        }
        post(&group);
    }
}

#[cfg(test)]
mod tests;
