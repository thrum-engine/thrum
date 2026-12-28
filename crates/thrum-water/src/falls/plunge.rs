use super::{Falls, active};
use bytemuck::{Pod, Zeroable};
use thrum_water_model::{Impulse, Map, PlungeProfile};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Source {
    pub place_axis: [f32; 4],
    pub footprint_rate: [f32; 4],
}

struct Impact {
    id: u64,
    place: [f64; 2],
    delay: f64,
    arrival: f64,
    along: f64,
    radius: f64,
    rms: f64,
}

#[derive(Default)]
struct Arrivals {
    impacts: Vec<Impact>,
    coarse: Vec<Impact>,
    births: Vec<([f64; PARTS], Source)>,
}

// The receiving cell filters a short pressure pulse. Its response is
// causal and integrates to the full input even for a shorter release.
const RESPONSE: f64 = 0.06;
const PARTS: usize = 3;

// A gauge sets the mean flow through a section. The current fills the
// standing roll at the brink unevenly. Estimate the local residence
// time from the spatial pressure modes, from zero to one short period.
// Keep the offset fixed for each lane. Both ends of a pulse pass
// through the same delay, so the volume and steady flux are unchanged.
pub(super) const ROLL: f64 = thrum_sea_model::LOOP_SECONDS / 5113.;

pub(super) fn residence(along: f64) -> f64 {
    let energy = packet(along, 0.).powi(2);
    ROLL * energy / (packet_rms().powi(2) + energy)
}

impl Arrivals {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "bounded stations, world coordinates and rates for the foam shader"
    )]
    fn push(&mut self, source: &super::Segment, profile: &PlungeProfile, waves: bool) {
        let Some(plunge) = source.arrival(0, 1).filter(|p| p.drop > 0.) else {
            return;
        };
        let segment = &source.data;
        let [a, b] = segment.lip.map(glam::DVec2::from_array);
        let along = (b - a).normalize_or_zero();
        let width = (b - a).length();
        let pieces = if source.bends.is_some() || width > 1.8 {
            PARTS
        } else if width > 1.12 {
            2
        } else {
            1
        };
        let fraction = 1. / pieces as f64;
        let axis = along.as_vec2();
        let lag = |part| residence(a.lerp(b, part).dot(along));
        let emit = |p: thrum_water_model::Plunge, start: f64, part: f64| {
            let birth = segment.births(profile, &p);
            // Power and receiving width take the same fraction of
            // the lip. The rate per unit area is unchanged.
            let gain = 1.0 / (birth.width * birth.length).max(1e-9);
            (
                std::array::from_fn(|i| {
                    p.time + lag(start + (i as f64 + 0.5) * part / PARTS as f64)
                }),
                Source {
                    place_axis: [birth.place[0] as f32, birth.place[1] as f32, axis.x, axis.y],
                    footprint_rate: [
                        (birth.width * part) as f32,
                        birth.length as f32,
                        (birth.air * gain) as f32,
                        (birth.foam * gain) as f32,
                    ],
                },
            )
        };
        let impact = |p: thrum_water_model::Plunge, part: f64, share: f64| Impact {
            id: segment.id,
            place: p.place,
            delay: p.time,
            arrival: p.time + lag(part),
            along: a.lerp(b, part).dot(along),
            // Matching rho*q*v per metre to hydrostatic force sets
            // the cross-stream length scale sqrt(q*v/g).
            radius: (0.5 * (share * width).max(profile.foam_cell)).hypot(
                0.5 * (segment.discharge * p.normal_speed / thrum_water_model::GRAVITY).sqrt(),
            ),
            rms: segment.impulse_rms(profile, &p) * share,
        };
        let push = waves && profile.wave_share > 0.;
        let bent = source.bends.is_some();
        if !bent {
            self.births.push(emit(plunge, 0., 1.));
        }
        if push {
            self.coarse.push(impact(plunge, 0.5, 1.));
        }
        if push || bent {
            for i in 0..pieces {
                if let Some(p) = source.arrival(i, pieces) {
                    if bent {
                        self.births.push(emit(p, i as f64 * fraction, fraction));
                    }
                    if push {
                        self.impacts
                            .push(impact(p, (i as f64 + 0.5) * fraction, fraction));
                    }
                }
            }
        }
    }

    fn release(self, step: f64) -> (Self, f64, usize) {
        let last = self
            .births
            .iter()
            .flat_map(|(delay, _)| *delay)
            .chain(self.impacts.iter().chain(&self.coarse).map(|i| i.arrival))
            .fold(0., f64::max);
        // Keep enough history for every interaction tick still to run
        // on this submission, including the first after a hitch.
        let delay = last + RESPONSE + step * crate::interaction::MAX_TICKS as f64;
        let active = usize::from(!self.births.is_empty());
        (self, delay, active)
    }
}

#[derive(Default)]
pub(crate) struct Plunges {
    key: Option<([u64; 2], std::time::Duration)>,
    history: super::release::Releases<Arrivals>,
    births: Vec<Source>,
    profile: PlungeProfile,
}

impl Plunges {
    pub(crate) fn capacity(falls: &Falls) -> usize {
        // Only live arrivals run in the shader. This small buffer also
        // covers the case when a faster jet overtakes a slower one.
        falls
            .records
            .iter()
            .map(|(_, record)| record.segment_capacity())
            .sum::<usize>()
            * PARTS
            * super::release::LIMIT
    }

    pub(crate) fn record(
        &mut self,
        falls: &Falls,
        map: &Map,
        time: thrum_render::contribution::EffectTime,
        reset: bool,
        waves: bool,
        rebuilt: Option<Vec<Vec<super::Segment>>>,
    ) -> bool {
        let key = (map.query_revision(), time.tick_duration);
        let now = time.tick as f64 * time.tick_duration.as_secs_f64();
        let mut change = None;
        if reset
            || self.key.is_none()
            || self.history.unsubmitted()
            || (self.key != Some(key) && self.history.due(now))
        {
            self.key = Some(key);
            self.profile = PlungeProfile {
                tick: time.tick_duration.as_secs_f64(),
                ..falls.profile.plunge
            };
            let mut paths = Arrivals::default();
            let mut append = |segments: Vec<super::Segment>| {
                for source in &segments {
                    paths.push(source, &self.profile, waves);
                }
            };
            if let Some(paths) = rebuilt {
                paths.into_iter().for_each(append);
            } else {
                active(falls, map).for_each(&mut append);
            }
            change = Some(paths.release(self.profile.tick));
        } else if !self.history.moving() {
            return false;
        }
        self.history
            .record(now, reset, change, super::release::LIMIT);
        true
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a unit share of the shader birth rate"
    )]
    pub(crate) fn receive(&mut self, tick: u64, step: f64) -> &[Source] {
        let now = tick as f64 * self.profile.tick;
        self.births.clear();
        for (ages, paths) in self.history.samples(now) {
            for &(delay, mut row) in &paths.births {
                let fraction = (delay
                    .into_iter()
                    .map(|t| ages.mean(t, RESPONSE, step))
                    .sum::<f64>()
                    / 3.) as f32;
                if fraction > 0. {
                    row.footprint_rate[2] *= fraction;
                    row.footprint_rate[3] *= fraction;
                    self.births.push(row);
                }
            }
        }
        &self.births
    }

    pub(crate) fn submitted(&mut self, advance: bool) {
        if !advance && self.history.unsubmitted() {
            self.key = None;
        }
        self.history.submitted(advance);
    }

    pub(crate) fn impulses(&self, tick: u64, slots: usize) -> impl Iterator<Item = Impulse> + '_ {
        let now = tick as f64 * self.profile.tick;
        let live = move |coarse| {
            self.history.samples(now).flat_map(move |(ages, paths)| {
                let rows = if coarse {
                    &paths.coarse
                } else {
                    &paths.impacts
                };
                rows.iter().filter_map(move |impact| {
                    let fraction = ages.share(impact.arrival, RESPONSE);
                    (fraction > 0.).then_some((impact, fraction))
                })
            })
        };
        let kick = move |impact: &Impact, fraction: f64| {
            let birth = (now - impact.delay).rem_euclid(thrum_sea_model::LOOP_SECONDS);
            let pressure = packet(impact.along, birth) / packet_rms();
            Impulse {
                id: impact.id,
                place: impact.place,
                vertical: impact.rms * pressure * fraction,
                radius: impact.radius,
                tick,
            }
        };
        // Use the full-width integrals when game contacts need room.
        // Overlapping arrivals along one lip must not spend the slots
        // of a neighbouring stream. Only this fallback needs storage.
        let coarse = slots == 0 || live(false).take(slots.saturating_add(1)).count() > slots;
        let mut grouped: Vec<(Impulse, f64)> = Vec::new();
        if coarse && slots > 0 {
            for (hit, share) in live(true) {
                let next = kick(hit, share);
                let flux = hit.rms * share;
                if let Some((old, weight)) = grouped.iter_mut().find(|(old, _)| old.id == next.id) {
                    *weight += flux;
                    let fraction = flux / weight.max(f64::MIN_POSITIVE);
                    for (a, b) in old.place.iter_mut().zip(next.place) {
                        *a += (b - *a) * fraction;
                    }
                    old.vertical += next.vertical;
                    old.radius = old.radius.max(next.radius);
                } else if grouped.len() < slots {
                    grouped.push((next, flux));
                }
            }
        }
        live(false)
            .take(if coarse { 0 } else { slots })
            .map(move |(hit, share)| kick(hit, share))
            .chain(grouped.into_iter().map(|(hit, _)| hit))
    }
}

// Release time labels the falling water. Changing the launch velocity
// changes the time of flight, not the identity of every parcel in the loop.
// The sheet takes the same two bands of travelling waves as the plunge.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Band {
    cycles: [f32; 4],
    across: [f32; 4],
    weight: [f32; 4],
}

pub(super) const BANDS: [Band; 2] = [
    Band {
        cycles: [757., 1109., 1597., 2293.],
        across: [0.172, -0.293, 0.431, -0.612],
        weight: [0.081, 0.104, 0.095, 0.072],
    },
    Band {
        cycles: [2833., 3761., 5113., 7457.],
        across: [-0.755, 1.53, -2.13, 3.28],
        weight: [0.053, 0.046, 0.032, 0.017],
    },
];

// Distinct non-zero whole harmonics close on the loop. Each sine has
// mean zero and variance 1/2. Cross terms vanish for any spatial phase,
// so changing river level never requires sampling the whole loop again.
fn packet_rms() -> f64 {
    let squares = BANDS
        .iter()
        .flat_map(|band| band.weight)
        .map(|w| f64::from(w).powi(2));
    (0.5 * squares.sum::<f64>()).sqrt()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "matches the sheet shader's bounded f32 phase"
)]
pub(super) fn packet(along: f64, birth: f64) -> f64 {
    let u = along as f32;
    let clock = (birth / thrum_sea_model::LOOP_SECONDS) as f32;
    let mut result = 0.0;
    for (band, bend) in BANDS
        .iter()
        .zip([0.31 * (2.31 * u).sin(), 0.073 * (8.65 * u).sin()])
    {
        for i in 0..4 {
            let phase = band.cycles[i] * clock + band.across[i] * (u + bend);
            result += band.weight[i] * (std::f32::consts::TAU * phase.fract()).sin();
        }
    }
    f64::from(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_sea_model::LOOP_SECONDS;

    fn arrivals(fronts: &[(u16, f64, f64)]) -> Arrivals {
        let mut paths = Arrivals::default();
        for &(id, delay, x) in fronts {
            let hit = || Impact {
                id: u64::from(id),
                place: [x, 0.],
                delay,
                arrival: delay,
                along: f64::from(id),
                radius: 0.5,
                rms: 2.,
            };
            paths.impacts.push(hit());
            paths.coarse.push(hit());
            paths.births.push((
                [delay; PARTS],
                Source {
                    place_axis: [f32::from(id), 0., 1., 0.],
                    footprint_rate: [2., 3., 1., 4.],
                },
            ));
        }
        paths
    }

    #[test]
    fn short_burst_reaches_two_pools_at_different_ticks_and_charges_the_same_stock() {
        let mut plunges = Plunges::default();
        let dt = 1. / 60.;
        plunges.profile.tick = dt;
        for (now, paths) in [
            (0., arrivals(&[])),
            (0.25, arrivals(&[(1, 0.53, 1.), (2, 0.81, 3.)])),
            (0.35, arrivals(&[])),
        ] {
            plunges
                .history
                .record(now, false, Some(paths.release(dt)), 32);
            plunges.submitted(true);
        }
        assert_eq!(plunges.impulses(46, 8).count(), 0);
        let landed = plunges.impulses(51, 8).collect::<Vec<_>>();
        assert_eq!(landed.len(), 1);
        assert_eq!(landed[0].id, 1);
        assert!(landed[0].vertical.abs() > 0.001);
        assert_eq!(plunges.impulses(60, 8).count(), 0);
        assert_eq!(plunges.impulses(67, 8).next().unwrap().id, 2);
        assert_eq!(plunges.impulses(75, 8).count(), 0);
        for cadence in [1_u32, 2, 3, 5, 8] {
            let mut integral = [[0.; 2]; 2];
            let step = f64::from(cadence) * dt;
            for k in 1..=90 / cadence {
                let tick = u64::from(k * cadence);
                for birth in plunges.receive(tick, step) {
                    let i = usize::from(birth.place_axis[0] > 1.5);
                    let [w, l, air, foam] = birth.footprint_rate;
                    integral[i][0] += step * f64::from(w * l * air);
                    integral[i][1] += step * f64::from(w * l * foam);
                }
            }
            for [air, foam] in integral {
                assert!((air - 0.6).abs() < 1e-6 && (foam - 2.4).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn converging_releases_share_a_slot_under_contact_pressure() {
        let mut pool = Plunges::default();
        let dt = 1. / 60.;
        pool.profile.tick = dt;
        for (now, x) in [(0., 1.), (1., 3.)] {
            let paths = arrivals(&[(2, 0.47, x), (3, 0.47, 7.)]);
            pool.history.record(now, false, Some(paths.release(dt)), 32);
            pool.submitted(true);
        }
        let fine: Vec<_> = pool.impulses(90, 4).collect();
        let coarse: Vec<_> = pool.impulses(90, 2).collect();
        assert_eq!(fine.len(), 4);
        assert_eq!(coarse.len(), 2);
        assert_eq!(pool.impulses(90, 0).count(), 0);
        for hit in &coarse {
            let expected: f64 = fine
                .iter()
                .filter(|v| v.id == hit.id)
                .map(|v| v.vertical)
                .sum();
            assert!((hit.vertical - expected).abs() < 1e-8);
        }
        assert!((coarse[0].place[0] - 2.).abs() < 1e-8);
        assert!((coarse[1].place[0] - 7.).abs() < 1e-8);
    }

    #[test]
    fn travelling_packets_keep_their_power_and_delay_on_the_whole_loop() {
        for (rate, along, delay) in [(30, 0.0, 0.0), (60, 184.8, 1.288), (120, -73.3, 0.547)] {
            let mut sum = 0.;
            let mut power = 0.;
            let count = thrum_water_model::loop_ticks(1.0 / f64::from(rate));
            for tick in 0..count {
                let t = (tick as f64 / f64::from(rate) - delay).rem_euclid(LOOP_SECONDS);
                let pressure = packet(along, t) / packet_rms();
                sum += pressure;
                power += pressure * pressure;
            }
            assert!((sum / count as f64).abs() < 0.0001);
            assert!((power / count as f64 - 1.0).abs() < 0.0001);
            assert!((packet(along, LOOP_SECONDS) - packet(along, 0.)).abs() < 0.001);
        }
    }
}
