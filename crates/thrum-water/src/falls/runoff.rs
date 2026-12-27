//! Resolve a free stream once where it first hits a rock. From there
//! follow gravity between successive contacts. Store time as well as
//! distance so that texture, spray and the plunge all see the delay.
use super::rocks::{Hit, Rocks};
use glam::{Vec3, Vec4};
use thrum_water_model::Plunge;

const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
const SKIN: f32 = 0.0007;
// Fraction of the normal speed redirected along a rough surface.
const REDIRECT: f32 = 0.41;

#[derive(Clone, Copy, Debug)]
pub(super) struct Knot {
    pub place: Vec3,
    pub velocity: Vec3,
    pub time: f32,
    pub distance: f32,
}

impl Knot {
    fn between(self, to: Self, t: f32) -> Self {
        Self {
            place: self.place.lerp(to.place, t),
            velocity: self.velocity.lerp(to.velocity, t),
            time: self.time + (to.time - self.time) * t,
            distance: self.distance + (to.distance - self.distance) * t,
        }
    }

    fn step(self, dt: f32) -> Self {
        let travel = (self.velocity + 0.5 * dt * GRAVITY) * dt;
        Self {
            place: self.place + travel,
            velocity: self.velocity + dt * GRAVITY,
            time: self.time + dt,
            distance: self.distance + travel.length(),
        }
    }
}

// Macroscopic free flights between contacts. Travel on the surface
// (including tiny hops over faceted rock) stays a continuous wet film.
pub(super) const FLIGHTS: usize = 4;
pub(super) const STEPS: usize = 128;
pub(super) struct Flight {
    pub start: Knot,
    pub end: Knot,
    pub normal: Vec3,
    // Speed available to spread the stream sideways within the outgoing head.
    pub splay: f32,
}

// Growth in metres per second of the aerated layer on the two faces.
// Castillo's rectangular jet estimate, as reported by Carrillo et al.
// (Water 12, 1773, equations 1–3). With g = 9.81, K = 0.85 and Cd = 1.85,
// 1/IC ≈ 0.0197 in SI. Use the actual departure speed after a strike.
pub(super) fn air_growth(unit_rate: f32, speed: f32) -> f32 {
    2.0 * 1.24 * 0.0197 * unit_rate.max(0.0).powf(0.43) * speed
}

pub(super) struct Runoff {
    pub flights: Vec<Flight>,
    // XYZ is the contact normal and W the incoming normal speed.
    supports: Vec<Vec4>,
    path: Vec<Knot>,
    pub first: f32,
    pub spray: Knot,
    pub normal: Vec3,
    lost_head: f32,
    arrived: bool,
}

// A rough wet surface redirects some of the incident head into a fan.
// Project the rest down the face, preserving speed on a grazing contact.
// No pressure can send a parcel up a slope with more head than it brought.
fn slide(velocity: Vec3, normal: Vec3, forward: Vec3) -> Vec3 {
    let incoming = (-velocity.dot(normal)).max(0.0);
    let tangent = velocity + normal * incoming;
    let down = forward - normal * normal.dot(forward);
    let side = tangent.normalize_or(down.normalize_or_zero());
    let speed = (tangent.length_squared() + (REDIRECT * incoming).powi(2)).sqrt();
    side * speed
}

impl Runoff {
    pub(super) fn turn(
        rocks: &Rocks,
        a: Knot,
        b: Knot,
        hit: Hit,
        length: f32,
        level: f32,
        forward: Vec3,
    ) -> Self {
        let impact = a.between(b, hit.fraction);
        let mut path = Vec::with_capacity(48);
        let mut supports = Vec::with_capacity(48);
        let mut flights = Vec::new();
        let mut start = impact;
        let mut support = hit.normal;
        let mut spread_squared = 0.0_f32;
        let mut place = impact;
        let mut normal = Some(hit.normal);
        let mut lost_head = 0.0;
        // Bound time on a closed shelf. A trapped stream cannot seed
        // waves or a submerged plume in the pool behind the rock.
        for _ in 0..STEPS {
            let incoming = normal.map_or(0.0, |n| (-place.velocity.dot(n)).max(0.0));
            if let Some(n) = normal {
                Self::flight(&mut flights, start, place, support, spread_squared);
                support = n;
                let v = slide(place.velocity, n, forward);
                // Shares from successive strikes add in energy. They decay
                // between contacts and never add to the speed of the path.
                let decay = (-6.8 * (place.time - start.time)).exp();
                spread_squared = (spread_squared * decay + (REDIRECT * incoming).powi(2))
                    .min(v.length_squared());
                lost_head +=
                    (place.velocity.length_squared() - v.length_squared()).max(0.0) / 19.62;
                place.velocity = v;
                place.place += SKIN * n;
                start = place;
            }
            path.push(place);
            supports.push(normal.unwrap_or(Vec3::ZERO).extend(incoming));
            let dt = (0.065 / place.velocity.length().max(0.01)).min(1.0 / 30.0);
            let next = place.step(dt);
            let solid = rocks.sweep(place.place, next.place);
            if next.place.y <= level && place.place.y > level {
                let t = (place.place.y - level) / (place.place.y - next.place.y);
                if solid.is_none_or(|hit| hit.fraction >= t) {
                    place = place.between(next, t);
                    place.place.y = level;
                    break;
                }
            }
            normal = solid.map(|s| s.normal);
            place = solid.map_or(next, |s| place.between(next, s.fraction));
            if place.place.y <= level {
                break;
            }
        }
        let arrived = place.place.y <= level;
        Self::flight(&mut flights, start, place, support, spread_squared);
        supports.push(Vec4::ZERO);
        path.push(place);
        Self {
            flights,
            supports,
            path,
            first: (impact.distance / length).clamp(0.0, 1.0),
            spray: impact,
            normal: hit.normal,
            lost_head,
            arrived,
        }
    }

    fn flight(
        flights: &mut Vec<Flight>,
        start: Knot,
        end: Knot,
        normal: Vec3,
        spread_squared: f32,
    ) {
        let length = end.distance - start.distance;
        if length < 0.095 {
            return;
        }
        let leg = Flight {
            start,
            end,
            normal,
            splay: spread_squared.sqrt(),
        };
        if flights.len() < FLIGHTS {
            flights.push(leg);
            return;
        }
        // A scatter of tiny hops across the top of a ledge must not
        // crowd the last, much longer fall to the pool out of the draw.
        let span = |f: &Flight| f.end.distance - f.start.distance;
        if let Some(short) = flights
            .iter_mut()
            .min_by(|a, b| span(a).total_cmp(&span(b)))
            && span(short) < length
        {
            *short = leg;
        }
    }

    pub(super) fn sample(&self, fraction: f32) -> Option<(Knot, Vec3, f32)> {
        if fraction < self.first {
            return None;
        }
        let end = self.path.last()?;
        let t = ((fraction - self.first) / (1.0 - self.first).max(1e-6)).clamp(0.0, 1.0);
        let distance = self.spray.distance + (end.distance - self.spray.distance) * t;
        let index = self
            .path
            .partition_point(|p| p.distance < distance)
            .clamp(1, self.path.len() - 1);
        let a = self.path[index - 1];
        let b = self.path[index];
        let t = ((distance - a.distance) / (b.distance - a.distance).max(1e-6)).clamp(0.0, 1.0);
        let flight = self
            .flights
            .iter()
            .find(|f| f.start.distance <= distance && distance <= f.end.distance + 1e-5);
        let n = self.supports[index - 1]
            .lerp(self.supports[index], t)
            .truncate()
            .normalize_or(flight.map_or(self.normal, |leg| leg.normal));
        let air = flight.map_or(0.0, |f| distance - f.start.distance);
        Some((a.between(b, t), n, air))
    }

    pub(super) fn contacts(&self) -> impl Iterator<Item = (Knot, Vec3, f32)> + '_ {
        self.path
            .iter()
            .zip(&self.supports)
            .filter(|(_, s)| s.truncate().length_squared() > 0.0)
            .map(|(p, s)| (*p, s.truncate(), s.w))
    }

    pub(super) fn support(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.contacts().map(|(p, _, _)| p.place)
    }

    pub(super) fn landing(&self) -> Option<&Knot> {
        self.path.last().filter(|_| self.arrived)
    }

    pub(super) fn arrival(&self, mut free: Plunge) -> Option<Plunge> {
        let end = self.landing()?;
        free.place = [f64::from(end.place.x), f64::from(end.place.z)];
        free.time = f64::from(end.time);
        free.distance = f64::from(end.distance);
        free.normal_speed = f64::from((-end.velocity.y).max(0.0));
        free.drop = (free.drop - f64::from(self.lost_head)).max(0.0);
        Some(free)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_water_model::SheetProfile;

    fn shelf(y: f32, edge: f32) -> [[[f32; 3]; 3]; 2] {
        let a = [-1.0, y, -0.5];
        let b = [-1.0, y, edge];
        let c = [1.0, y, -0.5];
        let d = [1.0, y, edge];
        [[a, b, c], [d, b, c]]
    }

    fn strike(rocks: &Rocks) -> Runoff {
        let a = Knot {
            place: Vec3::new(0.0, 1.1, -0.02),
            velocity: Vec3::new(0.0, -4.3, 0.9),
            time: 0.42,
            distance: 1.0,
        };
        let b = a.step(0.05);
        let hit = rocks
            .sweep(a.place, b.place)
            .expect("intercepted on the ledge");
        Runoff::turn(rocks, a, b, hit, 2.2, 0.0, Vec3::Z)
    }

    fn free() -> Plunge {
        Plunge {
            segment: 7,
            place: [0.0, 0.16],
            level: 0.0,
            time: 0.65,
            drop: 2.0,
            distance: 2.2,
            sheet: SheetProfile::default().sample(0.028, 0.9, 2.0, 2.2),
            normal_speed: 6.26,
        }
    }

    #[test]
    fn first_solid_wins_on_either_winding_and_through_a_shared_edge() {
        let triangles = (0_u16..10).flat_map(|i| shelf(f32::from(i) / 10.0, 0.5));
        let rocks = Rocks::new(triangles).unwrap();
        for x in [-0.5, 0.0, 0.5] {
            let at = Vec3::new(x, 0.0, 0.0);
            let above = rocks.sweep(at + Vec3::Y, at - Vec3::Y).expect("falling");
            let below = rocks.sweep(at - Vec3::Y, at + Vec3::Y).expect("rising");
            assert!(above.normal.y > 0.99 && (above.fraction - 0.05).abs() < 1e-5);
            assert!(below.normal.y < -0.99 && (below.fraction - 0.5).abs() < 1e-5);
        }
        assert!(rocks.sweep(Vec3::Y + Vec3::Z, Vec3::Z).is_none());
        assert!(Rocks::new([[[f32::NAN; 3]; 3]]).is_err());
    }

    #[test]
    fn ledge_redirects_the_stream_and_costs_head_before_the_pool() {
        let bent = strike(&Rocks::new(shelf(1.0, 0.42)).unwrap());
        let pool = bent.arrival(free()).expect("leaves the shelf");
        assert!(pool.place[1] > 0.42 && pool.time > free().time);
        assert!(pool.normal_speed > 3.9 && pool.normal_speed < free().normal_speed);
        assert!(pool.drop > 0.7 && pool.drop < 1.5);
        assert!(bent.sample(0.25).is_none());
        assert!((bent.sample(1.0).unwrap().0.place.y).abs() < 1e-6);
        let jet = bent.flights.last().expect("free fall to the pool");
        assert!(jet.start.place.z > 0.35 && jet.end.place.y == 0.0);
        assert!(bent.sample(1.0).unwrap().2 > 0.8);
        assert!(bent.support().count() > 2);
        assert!(bent.support().all(|p| p.y > 0.99));
        for pair in bent.path.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            assert!(b.time >= a.time && b.distance >= a.distance);
            assert!(b.place.z > 0.42 || b.place.y >= 1.0 - 1e-5);
        }
    }

    #[test]
    fn a_graze_spreads_less_than_a_strike_and_a_longer_slide_loses_the_spread() {
        let short = Rocks::new(shelf(1.0, 0.025)).unwrap();
        let direct = strike(&short);
        let long = strike(&Rocks::new(shelf(1.0, 0.67)).unwrap());
        let a = Knot {
            place: Vec3::new(0.0, 1.003, -0.02),
            velocity: Vec3::new(0.0, -0.25, 4.35),
            time: 0.42,
            distance: 1.0,
        };
        let b = a.step(0.05);
        let hit = short
            .sweep(a.place, b.place)
            .expect("just grazes the ledge");
        let graze = Runoff::turn(&short, a, b, hit, 2.2, 0.0, Vec3::Z);
        let departure = |route: &Runoff| {
            let leg = route.flights.last().expect("leaves the edge");
            assert!(leg.end.place.y == 0.0 && leg.splay <= leg.start.velocity.length());
            leg.splay
        };
        let spread = departure(&direct);
        assert!(spread > 1.6 && spread < 1.95);
        assert!(departure(&graze) < 0.15 * spread);
        assert!(departure(&long) < 0.5 * spread);
    }

    #[test]
    fn two_free_surfaces_grow_together_as_a_thin_stream_accelerates() {
        // For q = 72 L/s/m and a 1.4 m head the rectangular jet
        // estimate gives 10.63 mm of spread over a 13.74 mm core.
        let rate = 0.072_f32;
        let head = (rate / 1.85).powf(2.0 / 3.0);
        let launch = 2.0 * (9.81 * head).sqrt();
        let end = (19.62_f32 * 1.4).sqrt();
        let age = (end - launch) / 9.81;
        let spread = air_growth(rate, launch) * age;
        assert!((spread - 0.01063).abs() < 0.00002);
        let relative = |q| air_growth(q, launch) * age / (q / end);
        assert!(relative(rate) < 1.0 && relative(rate * 0.25) > 1.0);
        assert_eq!(air_growth(0.0, launch), 0.0);
        assert_eq!(air_growth(rate, 0.0), 0.0);
    }

    #[test]
    fn each_struck_shelf_receives_the_jet_at_its_own_normal_speed() {
        let shelves = shelf(1.0, 0.38).into_iter().chain(shelf(0.52, 1.55));
        let stream = strike(&Rocks::new(shelves).unwrap());
        let landings = stream
            .contacts()
            .filter(|(_, _, speed)| *speed > 0.82)
            .collect::<Vec<_>>();
        let [(first, n1, v1), (next, n2, v2)] = landings.as_slice() else {
            panic!("expected two strikes, got {landings:?}");
        };
        assert!((first.place.y - 1.0 - SKIN).abs() < 1e-5);
        assert!((next.place.y - 0.52 - SKIN).abs() < 1e-5);
        assert!(next.place.z > 0.38 && next.place.z < 1.55);
        assert!(first.time < next.time && n1.y > 0.99 && n2.y > 0.99);
        assert!(*v1 > 4.3 && (2.9..3.2).contains(v2));
        for (p, _, _) in stream.contacts() {
            assert!(p.place.y > 0.99 || (p.place.y - 0.52).abs() < 0.002);
        }
        let after = stream
            .flights
            .iter()
            .find(|f| f.start.time >= next.time)
            .unwrap();
        assert!(after.splay > 0.0 && after.splay <= after.start.velocity.length());
        let pool = stream.arrival(free()).expect("leaves both shelves");
        assert!(pool.time > f64::from(next.time) && pool.place[1] > 1.55);
    }

    #[test]
    fn short_hops_do_not_crowd_out_the_long_drop() {
        let start = Knot {
            place: Vec3::Y,
            velocity: Vec3::Z,
            time: 0.0,
            distance: 0.0,
        };
        let mut legs = Vec::new();
        for t in [0.11, 0.12, 0.13, 0.14, 0.48, 0.105] {
            Runoff::flight(&mut legs, start, start.step(t), Vec3::Y, 0.);
        }
        assert_eq!(legs.len(), FLIGHTS);
        assert!(legs.iter().any(|leg| leg.end.place.y < 0.0));
    }

    #[test]
    fn a_shelf_with_no_reachable_edge_does_not_feed_a_hidden_pool() {
        let bent = strike(&Rocks::new(shelf(1.0, 80.0)).unwrap());
        assert!(bent.arrival(free()).is_none());
        assert!(bent.flights.is_empty());
    }
}
