//! Runoff already in flight must finish its own trajectory when the
//! incoming river changes. Keep the routes with their release intervals.
//! The current survey still owns the main curtain and the pool boundary.
use super::Vertex;
use std::collections::VecDeque;
use std::sync::Arc;

// Sample the changing boundary at most 15 times per second. Contacts move
// for the full travel time of their water, including between surveys.
const INTERVAL: f64 = 1.0 / 15.0;
const LIMIT: usize = 32;
// Half the overlap of two water releases, in seconds. A wet footprint
// drains more slowly. Both ramps partition unity at a steady discharge.
pub(super) const BLEND: f32 = 0.040;
const STONE: f32 = 0.107;
const POOL: f32 = 0.061;
const RADIX: f32 = 4096.0;

#[derive(Clone)]
struct Release {
    since: f64,
    delay: f32,
    routes: Arc<[Vertex]>,
}

fn pool(v: &Vertex) -> bool {
    v.across_fraction[3] < -1.5
}

fn carried(v: &Vertex) -> bool {
    // At the lip the solid sheet still sets the path. Only a landing
    // with an incoming flight from a rock travels with the runoff.
    let support = v.across_fraction;
    support[3] != 0.0 && (!pool(v) || support[1] > 0.0)
}

fn span(v: &Vertex) -> f32 {
    if v.across_fraction[3] > 0.0 {
        v.discharge[1] + BLEND
    } else if pool(v) {
        POOL
    } else {
        STONE
    }
}

// Two 12-bit ends fit exactly in a float. Reserve zero for a free
// path and small positive values for steady aeration. A clipped flight
// reconstructs growth from its discharge and launch speed instead.
fn clip(v: &mut Vertex, youngest: f32, oldest: f32) -> bool {
    let duration = v.discharge[1];
    if youngest >= duration + BLEND || oldest <= -BLEND {
        return false;
    }
    if youngest > -BLEND || oldest < duration + BLEND {
        let encode = |t: f32| {
            let f = ((t + BLEND) / (duration + 2.0 * BLEND)).clamp(0.0, 1.0);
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

fn cover(v: &mut Vertex, youngest: f32, oldest: f32) -> bool {
    let width = span(v);
    let ramp = |t: f32| {
        let x = (0.5 + t / (2.0 * width)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let share = ramp(oldest) - ramp(youngest);
    v.edge_receiver[3] = share - 1.0;
    share > 0.001
}

#[derive(Clone, Default)]
struct History {
    releases: VecDeque<Release>,
    count: usize,
}

impl History {
    fn prune(&mut self, now: f64, capacity: usize) {
        while self.releases.len() > 1 {
            let first = &self.releases[0];
            let next = &self.releases[1];
            if self.releases.len() <= LIMIT
                && self.count <= capacity
                // A dry or short path preceding a long one still holds
                // its place until the far end of the new route fills.
                && now < next.since + f64::from(first.delay.max(next.delay))
            {
                break;
            }
            self.count -= self
                .releases
                .pop_front()
                .expect("oldest release")
                .routes
                .len();
        }
        // On startup, or at the storage bound, continue the oldest
        // available flow backwards to supply the far end of a long drop.
        if let Some(first) = self.releases.front_mut() {
            first.since = f64::NEG_INFINITY;
        }
    }

    fn keep(&mut self, now: f64, air: &[Vertex], contacts: &[Vertex]) {
        // Several edits in one interval can replace a pending release,
        // never a path that has already started down the rock.
        if let Some(pending) = self.releases.pop_back_if(|p| p.since >= now - 1e-8) {
            self.count -= pending.routes.len();
        }
        let since = self
            .releases
            .back()
            .map_or(f64::NEG_INFINITY, |last| now.max(last.since + INTERVAL));
        let routes: Arc<[Vertex]> = air
            .iter()
            .chain(contacts)
            .copied()
            .filter(carried)
            .collect();
        let delay = routes
            .iter()
            .map(|v| v.world_time[3] + span(v))
            .fold(0.0, f32::max);
        self.count += routes.len();
        self.releases.push_back(Release {
            since,
            delay,
            routes,
        });
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "relative flight ages, clamped to the stored duration"
    )]
    fn sample(&self, now: f64, air: &mut Vec<Vertex>, contacts: &mut Vec<Vertex>) {
        let mut youngest = f32::NEG_INFINITY;
        for release in self.releases.iter().rev() {
            let oldest = (now - release.since) as f32;
            for &route in release.routes.iter() {
                let mut v = route;
                let start = v.world_time[3];
                if v.across_fraction[3] > 0.0 {
                    if clip(&mut v, youngest - start, oldest - start) {
                        air.push(v);
                    }
                } else if cover(&mut v, youngest - start, oldest - start) {
                    contacts.push(v);
                }
            }
            youngest = oldest;
        }
    }
}

#[derive(Default)]
pub(super) struct Transit {
    accepted: History,
    recorded: Option<History>,
}

impl Transit {
    pub(super) fn unsubmitted(&self) -> bool {
        self.recorded.is_some()
    }

    pub(super) fn submitted(&mut self, advance: bool) {
        if let Some(history) = self.recorded.take()
            && advance
        {
            self.accepted = history;
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.accepted.releases.len() > 1
    }

    pub(super) fn record(
        &mut self,
        now: f64,
        reset: bool,
        changed: bool,
        capacity: usize,
        air: &mut Vec<Vertex>,
        contacts: &mut Vec<Vertex>,
    ) {
        let mut history = if reset {
            History::default()
        } else {
            self.accepted.clone()
        };
        if changed {
            history.keep(now, air, contacts);
        }
        if history.releases.len() > 1 {
            air.retain(|v| !carried(v));
            contacts.retain(|v| !carried(v));
            // Even counting complete paths before clipping, stay within
            // the existing space for the prepared sheet and its contacts.
            history.prune(now, capacity - air.len() - contacts.len());
            history.sample(now, air, contacts);
        }
        self.recorded = Some(history);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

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
    fn only_the_front_of_the_new_stream_has_reached_the_changed_path() {
        let mut history = Transit::default();
        let mut air = vec![launch(-1., 0.4)];
        let mut wet = vec![];
        history.record(0., true, true, 4, &mut air, &mut wet);
        history.submitted(true);
        air = vec![launch(1., 0.4)];
        history.record(1., false, true, 4, &mut air, &mut wet);
        history.submitted(true);
        assert!(air.len() == 1 && air[0].world_time[0] < 0.);
        history.record(1.7, false, false, 4, &mut air, &mut wet);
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
        history.record(2.1, false, false, 4, &mut air, &mut wet);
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
        state.record(0., true, true, 4, &mut air, &mut wet);
        state.submitted(true);
        wet.clear();
        state.record(1., false, true, 4, &mut air, &mut wet);
        state.submitted(false);
        assert!(!state.moving());
        wet.clear();
        state.record(2., false, true, 4, &mut air, &mut wet);
        state.submitted(true);
        assert_eq!(wet.len(), 1);
        state.record(2.5, false, false, 4, &mut air, &mut wet);
        assert_eq!(wet.len(), 1);
        assert!((wet[0].edge_receiver[3] + 0.5).abs() < 0.001);
        state.submitted(true);
        state.record(2.7, false, false, 4, &mut air, &mut wet);
        assert!(wet.is_empty());
    }

    #[test]
    fn filling_an_empty_route_takes_the_full_flight_time() {
        let mut state = Transit::default();
        let mut air = vec![];
        let mut contacts = vec![];
        state.record(0., true, true, 4, &mut air, &mut contacts);
        state.submitted(true);
        air.push(launch(1., 0.4));
        state.record(1., false, true, 4, &mut air, &mut contacts);
        assert!(air.is_empty());
        state.submitted(true);
        state.record(1.7, false, false, 4, &mut air, &mut contacts);
        assert_eq!(air.len(), 1);
        assert!(share(&air[0], 0.2) > 0.99 && share(&air[0], 0.4) < 0.01);
        state.submitted(true);
        state.record(2.1, false, false, 4, &mut air, &mut contacts);
        assert!(share(&air[0], 0.55) > 0.99);
        state.submitted(true);
        assert!(!state.moving());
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
            state.record(f64::from(i) / 120., false, true, 9, &mut air, &mut contacts);
            state.submitted(true);
            assert!(air.len() <= 9 && state.accepted.count <= 8);
            assert_eq!(air.iter().filter(|v| !carried(v)).count(), 1);
        }
        assert!(state.moving());
        air.clear();
        state.record(0., true, true, 9, &mut air, &mut contacts);
        state.submitted(true);
        assert!(air.is_empty() && !state.moving());
    }
}
