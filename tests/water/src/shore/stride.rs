//! Step spacing follows the path swept over the bed. The optical eye,
//! including its pan, bob and height, never drives the contact calculation.
mod body;
use thrum_render::extract::SourceTick;
use thrum_water::{
    foam::{Hull, Input},
    interaction::{BodyPressure, Mailbox},
    query::{BodyAnswers, BodyQuery, QueryMailbox, QueryPoint},
};
use thrum_water_model::{Field, Map};

use glam::DVec2;
use thrum_water_model::{GRAVITY, Impulse, WATER_DENSITY};

#[derive(Clone, Copy, Default)]
struct Stride {
    previous: Option<DVec2>,
    distance: f64,
    count: u64,
}

impl Stride {
    // Predict the next landing at its exact use tick. Only the two pages
    // before contact consume a query point, and only the real step can post
    // an impulse. Re-evaluating the path also follows a change in heading.
    #[expect(clippy::cast_possible_truncation, reason = "query uses GPU metres")]
    fn request(
        mut self,
        site: super::Site,
        mut walk: super::Walk,
        tick: u64,
        dt: f64,
    ) -> Option<BodyQuery> {
        for lead in 1..=2 {
            walk.seconds += dt;
            if let Some((point, _)) = self.plant(walk.point(site), dt) {
                return Some(BodyQuery {
                    id: 1,
                    generation: u32::try_from(self.count).expect("short walk"),
                    points: vec![QueryPoint {
                        position: point.map(|x| x as f32),
                        radius: 0.09,
                        use_tick: tick.saturating_add(lead),
                    }],
                });
            }
        }
        None
    }

    fn plant(&mut self, point: [f64; 2], dt: f64) -> Option<([f64; 2], f64)> {
        let p = DVec2::from_array(point);
        let travel = p - self.previous.replace(p)?;
        let speed = travel.length() / dt;
        if speed > 3.5 {
            // A seek or change of path has no swept contact.
            self.distance = 0.0;
            return None;
        }
        let stride = 0.49 + 0.19 * speed.min(1.7);
        self.distance += travel.length();
        if self.distance < stride || speed < 0.08 {
            return None;
        }
        self.distance -= stride;
        self.count += 1;
        let forward = travel / speed / dt;
        let side = if self.count.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let place = (p + forward * (0.5 * stride - self.distance) + side * 0.115 * forward.perp())
            .to_array();
        Some((place, speed))
    }

    fn step(
        &mut self,
        point: [f64; 2],
        tick: u64,
        dt: f64,
        water: impl FnOnce([f64; 2]) -> Option<(f64, f64)>,
    ) -> Option<Impulse> {
        let (place, speed) = self.plant(point, dt)?;
        let (depth, vertical) = water(place)?;
        // A 26 by 10 cm sole enters through the surface only up to the
        // height the foot can clear. Submerged steps cannot throw spray.
        let clearance = 0.095 + 0.09 * speed.min(1.6);
        if depth <= 0.0 || depth >= clearance {
            return None;
        }
        let area = 0.26 * 0.10;
        let radius = (area / std::f64::consts::PI).sqrt();
        let speed = ((2.0 * GRAVITY * (clearance - depth)).sqrt() + vertical).max(0.0);
        let vertical = WATER_DENSITY * area * depth.min(radius) * speed;
        (vertical > 0.0).then_some(Impulse {
            id: self.count,
            tick,
            place,
            vertical,
            radius,
        })
    }
}

/// A kinematic walker. The sole can strike the surface. The immersed
/// volume keeps displacing water even when the sole stays underwater.
pub(super) struct Wader {
    gait: Stride,
    site: super::Site,
    feet: QueryMailbox,
    waves: Mailbox,
    foam: Input,
    field: Field,
    generation: u32,
}

struct Column {
    slope: [f64; 2],
    depth: f64,
    velocity: [f64; 3],
}

impl Wader {
    pub(super) fn new(
        site: super::Site,
        feet: QueryMailbox,
        waves: Mailbox,
        foam: Input,
        field: Field,
    ) -> Self {
        Self {
            gait: Stride::default(),
            site,
            feet,
            waves,
            foam,
            field,
            generation: 0,
        }
    }

    pub(super) fn reset(&mut self, endpoint: SourceTick) {
        self.gait = Stride::default();
        self.generation = self.generation.wrapping_add(1);
        self.feet.post(endpoint, vec![]);
        self.waves.post_bodies(endpoint.tick, None, vec![]);
        self.foam.post(endpoint.tick, []);
    }

    #[expect(clippy::cast_possible_truncation, reason = "query in GPU metres")]
    pub(super) fn advance(
        &mut self,
        map: &std::sync::Mutex<Map>,
        endpoint: SourceTick,
        step: std::time::Duration,
        walk: super::Walk,
    ) {
        if !walk.play || !walk.contact {
            if self.gait.previous.is_some() {
                self.reset(endpoint);
            }
            return;
        }
        let tick = endpoint.tick;
        let dt = step.as_secs_f64();
        let p = walk.point(self.site);
        let velocity = self
            .gait
            .previous
            .map_or(DVec2::ZERO, |old| (DVec2::from_array(p) - old) / dt);
        if velocity.length() > 3.5 {
            self.reset(endpoint);
            return;
        }
        let answers = self.feet.drain(endpoint, step);
        let read = |id, p| {
            water_at(
                &self.feet,
                &answers,
                map,
                &self.field,
                walk.seconds,
                tick,
                (id, p),
            )
        };
        let load = read(2, p).and_then(|water| reaction(p, velocity, &water));
        let (body, foam) = load.unzip();
        self.waves
            .post_bodies(tick, None, body.into_iter().collect());
        self.foam.post(tick, foam);
        if let Some(hit) = self.gait.step(p, tick, dt, |place| {
            let column = read(1, place)?;
            Some((column.depth, column.velocity[1]))
        }) {
            self.waves.post_impulse(hit);
        }
        let mut future = walk;
        future.seconds += 2.0 * dt;
        let centre = BodyQuery {
            id: 2,
            generation: self.generation,
            points: vec![QueryPoint {
                position: future.point(self.site).map(|c| c as f32),
                radius: 0.19,
                use_tick: tick.saturating_add(2),
            }],
        };
        let foot = self.gait.request(self.site, walk, tick, dt);
        self.feet
            .post(endpoint, std::iter::once(centre).chain(foot).collect());
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "foam in GPU metres and watts"
)]
fn reaction(place: [f64; 2], velocity: DVec2, water: &Column) -> Option<(BodyPressure, Hull)> {
    let h = water.depth;
    if h <= 0.0 {
        return None;
    }
    let heading = if velocity.length_squared() > 0.0 {
        velocity.normalize()
    } else {
        DVec2::X
    };
    let load = body::load(heading, velocity, water);
    let body = BodyPressure {
        id: 2,
        place,
        heading: heading.to_angle(),
        footprint: [0.18, 0.22],
        force: load.force[1],
    };
    let wake = Hull {
        place: place.map(|x| x as f32),
        forward: heading.as_vec2().to_array(),
        extent: [0.15, 0.21],
        velocity: velocity.as_vec2().to_array(),
        drag_power: load.dissipation as f32,
    };
    Some((body, wake))
}

/// A dry reading is conclusive. Only an absent or stale query uses the
/// analytic fallback. Body load omits its own pressure depression, but a
/// sole crossing the actual surface still sees the resulting wake.
fn water_at(
    feet: &QueryMailbox,
    answers: &[BodyAnswers],
    map: &std::sync::Mutex<Map>,
    field: &Field,
    seconds: f64,
    tick: u64,
    (id, p): (u32, [f64; 2]),
) -> Option<Column> {
    if let Some(body) = answers.iter().find(|r| r.id == id)
        && let Some(answer) = body.points.first()
        && (id == 2 || answer.point.use_tick == tick)
        && (f64::from(answer.point.position[0]) - p[0])
            .hypot(f64::from(answer.point.position[1]) - p[1])
            < if id == 2 { 0.09 } else { 0.0001 }
    {
        let (s, bed) =
            crate::floating::sample_answer(Some(body), 0, glam::DVec3::new(p[0], 0.0, p[1]))?;
        let pressure = if id == 2 {
            f64::from(answer.wake_height)
        } else {
            0.0
        };
        return s.wet.then_some(Column {
            slope: s.sample.slope,
            depth: s.sample.height - pressure - bed?,
            velocity: s.sample.velocity,
        });
    }
    feet.report_unavailable();
    let map = map.lock().expect("shore");
    let row = map.sample(p)?;
    let bed = row.bed?;
    let s = map.surface_on_row(field, p, seconds, row).ok()?;
    s.wet.then_some(Column {
        slope: s.sample.slope,
        depth: s.sample.height - bed,
        velocity: s.sample.velocity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_moving_foot_crossing_the_water_can_start_a_splash() {
        for depth in [-0.01, 0.0, 0.07, 0.9] {
            let run = |hz: u32| {
                let mut gait = Stride::default();
                let mut marks = vec![];
                let dt = 1.0 / f64::from(hz);
                for i in 0..hz * 9 {
                    let p = [(f64::from(i) * dt).min(6.7), 0.0];
                    if let Some(hit) = gait.step(p, u64::from(i), dt, |_| Some((depth, 0.0))) {
                        assert!(
                            hit.vertical > 0.0 && hit.vertical < 6.0 && f64::from(i) * dt < 6.7
                        );
                        marks.push(hit.place);
                    }
                }
                assert!(
                    gait.step([45.0, 33.0], 600, dt, |_| Some((0.07, 0.0)))
                        .is_none()
                );
                marks
            };
            let a = run(60);
            let b = run(120);
            if depth > 0.0 && depth < 0.2 {
                assert!(a.len() >= 9 && a.len() == b.len());
                for (u, v) in a.iter().zip(b) {
                    assert!((u[0] - v[0]).abs() < 1e-8 && (u[1] - v[1]).abs() < 1e-8);
                }
                assert!(a.windows(2).all(|p| p[0][1] * p[1][1] < 0.0));
            } else {
                assert!(a.is_empty() && b.is_empty());
            }
        }
    }

    #[test]
    fn load_follows_immersed_volume_and_drag_follows_the_current() {
        let contact = |depth, speed, current| {
            reaction(
                [1.0, 0.0],
                DVec2::X * speed,
                &Column {
                    depth,
                    slope: [0.; 2],
                    velocity: [current, 0.0, 0.0],
                },
            )
        };
        assert!(contact(0.0, 1.0, 0.0).is_none());
        let (knee, together) = contact(0.45, 0.9, 0.9).unwrap();
        let (waist, crossing) = contact(0.90, 0.9, 0.0).unwrap();
        let (deep, against) = contact(1.75, 0.9, -0.9).unwrap();
        assert_eq!(together.drag_power, 0.0);
        assert!(crossing.drag_power > 0.0 && against.drag_power > 8.0 * crossing.drag_power);
        assert!((waist.force - 2.0 * knee.force).abs() < 1e-8);
        assert!((deep.force / GRAVITY - 76.0).abs() < 2.0);
        // Summing opposing face pressures at different depths changes the
        // last few bits. Check the net load against the displaced volume.
        let full = GRAVITY * WATER_DENSITY * (0.90 * 0.028 + 0.61 * 0.073 + 0.24 * 0.026);
        for h in [1.75, 1.8, 3.0, 8.0] {
            let force = contact(h, 0., 0.).unwrap().0.force;
            assert!((force - full).abs() < 1e-10);
            assert!((force - deep.force).abs() < 1e-10);
        }
    }

    #[test]
    fn a_walker_feels_crossflow_and_the_vertical_water_speed() {
        let moving = |velocity, slope| {
            let column = Column {
                depth: 0.66,
                velocity,
                slope,
            };
            reaction([3.5, 0.], DVec2::ZERO, &column).unwrap()
        };
        let (still, calm) = moving([0.; 3], [0.; 2]);
        let (rising, up) = moving([0., 1.5, 0.], [0.; 2]);
        let (cross, side) = moving([0., 0., 1.5], [0.; 2]);
        let (sloped, _) = moving([0., 0., 1.5], [0., 0.9]);
        assert_eq!(calm.drag_power, 0.);
        assert!(rising.force > still.force && up.drag_power > 0.);
        assert!(side.drag_power > 0. && (cross.force - still.force).abs() < 1e-9);
        assert!(sloped.force.is_finite() && (sloped.force - still.force).abs() < 1e-9);
    }

    #[test]
    fn only_a_real_landing_spends_two_advance_queries() {
        use super::super::{Site, Traverse, Walk};
        for site in [Site::Lake, Site::River, Site::Sea] {
            for route in [Traverse::Across, Traverse::Along] {
                let mut walk = Walk {
                    route,
                    ..Walk::new()
                };
                let dt = 1.0 / 60.0;
                let mut gait = Stride::default();
                let mut requests = vec![];
                let mut steps = 0;
                for tick in 1..=1083 {
                    walk.seconds += dt;
                    if let Some(hit) = gait.step(walk.point(site), tick, dt, |_| Some((0.05, 0.0)))
                    {
                        steps += 1;
                        assert_eq!(requests.len(), 2);
                        for (posted, position, use_tick) in requests.drain(..) {
                            assert!(posted + 2 >= tick && posted < tick);
                            assert_eq!(use_tick, tick);
                            let delta = DVec2::from_array(hit.place) - DVec2::from_array(position);
                            assert!(delta.length() < 0.00001);
                        }
                    }
                    if let Some(request) = gait.request(site, walk, tick, dt) {
                        let point = request.points[0];
                        requests.push((tick, point.position.map(f64::from), point.use_tick));
                    }
                }
                assert!(steps > 10 && requests.is_empty());
            }
        }
    }
}
