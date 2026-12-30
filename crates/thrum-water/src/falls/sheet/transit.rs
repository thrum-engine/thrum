//! Render each portion of a changing flow at the age it has reached.
//! The resident mesh is reused with no history work at steady flow.
use super::{front::Curtain, section::Vertex};
use crate::falls::segment::COLUMNS;
use crate::falls::{
    plunge::{ROLL, residence},
    release::{Ages, Releases},
};
use crate::optics::BodyBounds;
use glam::Vec3;

// A fan needs a short feather along its travel direction. Rock film
// drains for longer. Each burst of spray follows its own ballistic age.
pub(super) const BLEND: f32 = 0.040;
const STONE: f32 = 0.214;
const SPRAY_LIFE: f32 = 1.35;
const RADIX: f32 = 4096.0;

#[derive(Default)]
pub(super) struct Survey {
    pub curtains: Vec<Curtain>,
    pub flights: Vec<Vertex>,
    pub contacts: Vec<Vertex>,
    delays: Vec<f64>,
}

impl AsRef<[Curtain]> for Survey {
    fn as_ref(&self) -> &[Curtain] {
        &self.curtains
    }
}

fn spray(v: &Vertex) -> bool {
    v.across_fraction[3] < -1.5 || super::film::strike(v)
}

impl Survey {
    fn release(mut self) -> (Self, f64, usize) {
        self.delays.extend(
            self.flights
                .iter()
                .chain(&self.contacts)
                .map(|v| residence(f64::from(v.velocity_along[3]))),
        );
        let flight = self
            .flights
            .iter()
            .map(|v| v.world_time[3] + v.discharge[1] + 2. * BLEND);
        let contact = self.contacts.iter().map(|v| {
            let tail = if spray(v) { SPRAY_LIFE } else { STONE };
            v.world_time[3] + tail
        });
        let sheet = self
            .curtains
            .iter()
            .filter_map(|c| c.rows.last())
            .flatten()
            .map(|v| v.world_time[3]);
        let delay = flight.chain(contact).chain(sheet).fold(0., f32::max);
        let stored = self.flights.len()
            + self.contacts.len()
            + self
                .curtains
                .iter()
                .map(|c| c.rows.len() * (COLUMNS + 1))
                .sum::<usize>();
        let latest = if self.curtains.is_empty() {
            self.delays.iter().copied().fold(0., f64::max)
        } else {
            ROLL
        };
        (self, f64::from(delay) + latest, stored)
    }
}

// Two twelve-bit endpoints fit exactly in a shader float. Offsetting
// the sampling window puts the whole feather behind the leading drop.
fn clip(v: &mut Vertex, youngest: f32, oldest: f32) -> bool {
    let duration = v.discharge[1];
    if youngest >= duration + 2.0 * BLEND || oldest <= 0.0 {
        return false;
    }
    if youngest > 0.0 || oldest < duration + 2.0 * BLEND {
        let encode = |t: f32| {
            let f = (t / (duration + 2.0 * BLEND)).clamp(0.0, 1.0);
            ((RADIX - 1.0) * f).round()
        };
        let begin = encode(youngest);
        let end = encode(oldest);
        if begin >= end {
            return false;
        }
        v.across_fraction[3] = begin + RADIX * end;
    }
    true
}

// A partial release whose oldest and youngest living parcels span
// less than 0.24 s also fits the short draw. The shader advances the
// first slot, leaving at least two spare for phase and birth jitter.
pub(super) fn short(v: &Vertex) -> bool {
    let code = v.across_fraction[3];
    let length = v.discharge[1];
    if code < RADIX {
        return length < 0.175;
    }
    let step = (length + 2. * BLEND) / (RADIX - 1.);
    let start = ((code % RADIX) * step - 2. * BLEND).max(0.);
    let end = ((code / RADIX).floor() * step).min(length);
    end - start <= 0.24
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "flight times in shader seconds"
)]
fn cover(v: &mut Vertex, ages: Ages) -> bool {
    let travel = f64::from(v.world_time[3]);
    let begin = (ages.youngest - travel).clamp(0., f64::from(SPRAY_LIFE)) as f32;
    let end = (ages.oldest - travel).clamp(0., f64::from(SPRAY_LIFE)) as f32;
    if end <= begin {
        return false;
    }
    // A hit is an emitter, not a stationary spray. Keep its launch
    // window so drops in flight survive a cut in the supply.
    let share = ages.share(travel, f64::from(STONE)) as f32;
    v.edge_receiver = [begin, end, 0., share - 1.];
    share > 0.001 || spray(v)
}

#[derive(Default)]
pub(super) struct Transit {
    history: Releases<Survey>,
    pub vertices: Vec<Vertex>,
    pub flights: Vec<Vertex>,
    pub film: Vec<Vertex>,
    bounds: Vec<(Vec3, Vec3)>,
    pub reflectors: Vec<BodyBounds>,
}

impl Transit {
    pub(super) fn unsubmitted(&self) -> bool {
        self.history.unsubmitted()
    }

    pub(super) fn submitted(&mut self, advance: bool) {
        self.history.submitted(advance);
    }

    pub(super) fn due(&self, now: f64) -> bool {
        self.history.due(now)
    }

    pub(super) fn moving(&self) -> bool {
        self.history.moving()
    }

    pub(super) fn record(
        &mut self,
        now: f64,
        reset: bool,
        changed: Option<Survey>,
        capacity: usize,
    ) {
        // Compact stations cost much less than expanded triangles. Limit
        // the retained CPU history and the submitted draw independently.
        self.history.record(
            now,
            reset,
            changed.map(Survey::release),
            capacity.saturating_mul(4),
        );
        loop {
            self.sample(now);
            if self.vertices.len() + self.flights.len() + self.film.len() <= capacity {
                break;
            }
            assert!(
                self.history.coarsen(),
                "a single survey fits the prepared fall buffer"
            );
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "relative ages in shader seconds"
    )]
    fn sample(&mut self, now: f64) {
        self.vertices.clear();
        self.flights.clear();
        self.film.clear();
        self.bounds.clear();
        self.reflectors.clear();
        let history: Vec<_> = self.history.samples(now).collect();
        for (index, &(ages, paths)) in history.iter().enumerate() {
            for curtain in &paths.curtains {
                let first = self.vertices.len();
                curtain.draw(&mut self.vertices, now, &history, index);
                if self.bounds.len() <= curtain.group {
                    self.bounds.resize(
                        curtain.group + 1,
                        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                    );
                }
                let (low, high) = &mut self.bounds[curtain.group];
                for v in &self.vertices[first..] {
                    let p = Vec3::from_slice(&v.world_time);
                    *low = low.min(p);
                    *high = high.max(p);
                }
            }
            let (flight, contact) = paths.delays.split_at(paths.flights.len());
            for (mut v, &delay) in paths.flights.iter().copied().zip(flight) {
                let start = v.world_time[3] + delay as f32;
                if clip(
                    &mut v,
                    ages.youngest as f32 - start,
                    ages.oldest as f32 - start,
                ) {
                    self.flights.push(v);
                }
            }
            for (mut v, &delay) in paths.contacts.iter().copied().zip(contact) {
                let active = Ages {
                    youngest: ages.youngest - delay,
                    oldest: ages.oldest - delay,
                };
                if cover(&mut v, active) {
                    self.film.push(v);
                }
            }
        }
        let drift = Vec3::new(0.22, 0.42, 0.22);
        self.reflectors
            .extend(self.bounds.iter().filter_map(|&(low, high)| {
                BodyBounds::fall((low - drift).to_array(), (high + drift).to_array())
            }));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn sample(
        state: &mut Transit,
        now: f64,
        reset: bool,
        changed: bool,
        capacity: usize,
        air: &mut Vec<Vertex>,
        contacts: &mut Vec<Vertex>,
    ) {
        let input = changed.then(|| Survey {
            flights: std::mem::take(air),
            contacts: std::mem::take(contacts),
            ..Survey::default()
        });
        state.record(now, reset, input, capacity);
        air.clone_from(&state.flights);
        contacts.clone_from(&state.film);
    }

    fn launch(lane: f32, start: f32) -> Vertex {
        let mut v = Vertex::zeroed();
        v.world_time = [lane, 2.0, 0.0, start];
        v.discharge[1] = 0.6;
        v.across_fraction[3] = 0.1;
        v
    }

    fn share(v: &Vertex, age: f32) -> f32 {
        let code = v.across_fraction[3];
        if code < RADIX {
            return 1.0;
        }
        let scale = (v.discharge[1] + 2.0 * BLEND) / (RADIX - 1.);
        let ramp = |slot: f32| {
            let t = ((slot * scale - age) / (2.0 * BLEND)).clamp(0.0, 1.0);
            t * t * (3. - 2. * t)
        };
        ramp((code / RADIX).floor()) - ramp(code % RADIX)
    }

    #[test]
    fn short_draw_contains_every_live_particle_slot_in_a_partial_release() {
        for duration in [0.09_f32, 0.24, 0.55, 0.99, 1.24, 2.4] {
            let interval = 2_f32.powf(duration.max(1.).log2().ceil()) / 256.;
            for n in 0..260_u16 {
                for length in [0.007, 0.06, 0.12, 0.158, 0.161, 0.78] {
                    let mut v = launch(0., 0.);
                    v.discharge[1] = duration;
                    let begin = f32::from(n) * 0.011;
                    if !clip(&mut v, begin, begin + length)
                        || !short(&v)
                        || v.across_fraction[3] < RADIX
                    {
                        continue;
                    }
                    let code = v.across_fraction[3];
                    let step = (duration + 2. * BLEND) / (RADIX - 1.);
                    let start = (((code % RADIX) * step - 2. * BLEND).max(0.) / interval).floor();
                    let end = ((code / RADIX).floor() * step).min(duration);
                    // The jitter is strictly less than 1 / 256 s.
                    assert!((start + 64.) * interval - 1. / 256. >= end);
                }
            }
        }
    }

    #[test]
    fn only_the_front_of_the_new_stream_has_reached_the_changed_path() {
        let mut history = Transit::default();
        let mut air = vec![launch(-1., 0.4)];
        let mut wet = vec![];
        sample(&mut history, 0., true, true, 4, &mut air, &mut wet);
        history.submitted(true);
        air = vec![launch(1., 0.4)];
        sample(&mut history, 1., false, true, 4, &mut air, &mut wet);
        history.submitted(true);
        assert!(air.len() == 1 && air[0].world_time[0] < 0.);
        sample(&mut history, 1.7, false, false, 4, &mut air, &mut wet);
        history.submitted(true);
        assert_eq!(air.len(), 2);
        for v in &air {
            let near = share(v, 0.18);
            let far = share(v, 0.42);
            if v.world_time[0] > 0. {
                assert!(near > 0.999 && far < 0.001);
            } else {
                assert!(near < 0.001 && far > 0.999);
            }
        }
        for i in 0..=60_u16 {
            let age = f32::from(i) * 0.01;
            let sum = air.iter().map(|v| share(v, age)).sum::<f32>();
            assert!((1. - sum).abs() < 0.0001);
        }
        sample(&mut history, 2.1, false, false, 4, &mut air, &mut wet);
        history.submitted(true);
        assert!(!history.moving());
        assert!(air.len() == 1 && air[0].world_time[0] > 0.);
    }

    #[test]
    fn a_dry_brink_leaves_the_last_hit_but_an_unsubmitted_change_leaves_nothing() {
        let mut state = Transit::default();
        let mut air = vec![];
        let mut at = launch(0., 0.5);
        let mut wet = vec![];
        at.across_fraction[3] = -1.;
        wet.push(at);
        sample(&mut state, 0., true, true, 4, &mut air, &mut wet);
        state.submitted(true);
        wet.clear();
        sample(&mut state, 1., false, true, 4, &mut air, &mut wet);
        state.submitted(false);
        assert!(!state.moving());
        wet.clear();
        sample(&mut state, 2., false, true, 4, &mut air, &mut wet);
        state.submitted(true);
        assert_eq!(wet.len(), 1);
        sample(&mut state, 2.607, false, false, 4, &mut air, &mut wet);
        assert_eq!(wet.len(), 1);
        assert!((wet[0].edge_receiver[3] + 0.5).abs() < 0.001);
        state.submitted(true);
        sample(&mut state, 2.73, false, false, 4, &mut air, &mut wet);
        assert!(wet.is_empty());
    }

    #[test]
    fn filling_an_empty_route_takes_the_full_flight_time() {
        let mut state = Transit::default();
        let mut air = vec![];
        let mut contacts = vec![];
        sample(&mut state, 0., true, true, 4, &mut air, &mut contacts);
        state.submitted(true);
        air.push(launch(1., 0.4));
        sample(&mut state, 1., false, true, 4, &mut air, &mut contacts);
        assert!(air.is_empty());
        state.submitted(true);
        sample(&mut state, 1.7, false, false, 4, &mut air, &mut contacts);
        assert_eq!(air.len(), 1);
        assert!(share(&air[0], 0.2) > 0.99 && share(&air[0], 0.4) < 0.01);
        state.submitted(true);
        sample(&mut state, 2.1, false, false, 4, &mut air, &mut contacts);
        assert!(share(&air[0], 0.55) > 0.99);
        state.submitted(true);
        assert!(!state.moving());
    }

    #[test]
    fn a_short_direct_pulse_reaches_the_water_before_its_spray() {
        let mut state = Transit::default();
        let mut free = launch(0., 0.);
        free.across_fraction[3] = 0.;
        let mut contact = launch(0., 0.6);
        contact.across_fraction[3] = super::super::film::POOL;
        let mut air = Vec::new();
        let mut wet = Vec::new();
        sample(&mut state, 0., true, true, 6, &mut air, &mut wet);
        state.submitted(true);
        air.push(free);
        wet.push(contact);
        sample(&mut state, 1., false, true, 6, &mut air, &mut wet);
        assert!(air.is_empty() && wet.is_empty());
        state.submitted(true);
        sample(&mut state, 1.25, false, true, 6, &mut air, &mut wet);
        state.submitted(true);
        assert!(wet.is_empty());
        assert_eq!(air.len(), 1);
        assert!(share(&air[0], 0.1) > 0.99 && share(&air[0], 0.3) < 0.001);
        sample(&mut state, 1.59, false, false, 6, &mut air, &mut wet);
        assert!(wet.is_empty());
        state.submitted(true);
        sample(&mut state, 1.67, false, false, 6, &mut air, &mut wet);
        assert_eq!(wet.len(), 1);
        assert!(wet[0].edge_receiver[0] == 0. && (wet[0].edge_receiver[1] - 0.07).abs() < 0.001);
        state.submitted(true);
        sample(&mut state, 2.1, false, false, 6, &mut air, &mut wet);
        assert!(air.is_empty());
        assert_eq!(wet.len(), 1);
        assert!(
            (wet[0].edge_receiver[0] - 0.25).abs() < 0.001
                && (wet[0].edge_receiver[1] - 0.5).abs() < 0.001
        );
        state.submitted(true);
        sample(&mut state, 3.3, false, false, 6, &mut air, &mut wet);
        assert!(air.is_empty() && wet.is_empty());
    }

    #[test]
    fn rapid_edits_share_the_mesh_with_direct_releases_and_reset_at_a_cut() {
        let mut state = Transit::default();
        let mut immediate = launch(0., 0.0);
        immediate.across_fraction[3] = 0.;
        let mut air = vec![];
        let mut contacts = vec![];
        for i in 0..500_u16 {
            air.clear();
            air.extend([immediate, launch(f32::from(i), 1.)]);
            sample(
                &mut state,
                f64::from(i) / 120.,
                false,
                true,
                9,
                &mut air,
                &mut contacts,
            );
            state.submitted(true);
            assert!(air.len() <= 9);
            assert!(air.iter().any(|v| v.world_time[3] == 0.));
        }
        assert!(state.moving());
        air.clear();
        sample(&mut state, 0., true, true, 9, &mut air, &mut contacts);
        state.submitted(true);
        assert!(air.is_empty() && !state.moving());
    }
}
