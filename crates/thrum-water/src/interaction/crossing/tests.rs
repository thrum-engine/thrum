use super::*;
use crate::interaction::Limits;
use thrum_water_model::Surface;

fn crossing(tilt: f64, velocity: [f64; 3]) -> WaterEntry {
    // A broad thin rectangular body entering corner-first.
    let mut faces = Vec::new();
    let (s, c) = tilt.sin_cos();
    let corner = |i: u32| {
        let x = if i & 1 == 0 { -0.1 } else { 0.1 };
        let y = if i & 2 == 0 { -0.008 } else { 0.008 };
        let z = if i & 4 == 0 { -0.07 } else { 0.07 };
        [c * x - s * y, c * y + s * x, z]
    };
    for ids in [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [1, 3, 7, 5],
        [0, 4, 6, 2],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
    ] {
        let [a, b, c, d] = ids.map(corner);
        faces.extend([[a, b, c], [c, d, a]]);
    }
    let water = Surface {
        depth: 4.,
        wet: true,
        ..Surface::default()
    };
    WaterEntry::from_touch(&faces, [31., -13.], velocity, 0.93, &water).unwrap()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 2.0e-7_f64 * b.abs().max(1.), "{a} {b}");
}

#[test]
fn one_crossing_returns_the_same_pressure_position_time_and_work_at_every_cadence() {
    let entry = crossing(0.3, [8., -2., 0.]);
    let mut total = Load::default();
    for x in entry.loads() {
        total.add(x);
    }
    for rate in [30, 60, 90, 120, 240] {
        let sender = Mailbox::new(Limits::default(), false, None);
        let dt = 1. / f64::from(rate);
        for _ in 0..2 {
            sender.post_entry(77, 83, 0.61, dt, &entry, 0.5);
        }
        let pages = sender.pages.lock().unwrap();
        assert!(pages.impulses.len() >= 2);
        let mut momentum = 0.;
        let mut spent = 0.;
        let mut x = 0.;
        let mut t = 0.;
        let mut count = 0;
        let mut wave = 0.;
        let mut previous = f64::NEG_INFINITY;
        for (&tick, page) in &pages.impulses {
            assert_eq!(page.impulses.len(), 1);
            let tap = page.impulses[0];
            let j = tap.impulse.vertical;
            let at = (f64::from(u32::try_from(tick - 83).unwrap()) + 0.39
                - f64::from(tap.remaining.unwrap()))
                * dt;
            let patch = tap.footprint.unwrap();
            assert!(patch.width[0] >= patch.width[1] && patch.width[1] > 0.);
            let [u, v] = patch.axis.map(f64::from);
            near(u * u + v * v, 1.);
            assert!(tap.impulse.place[0] > previous);
            previous = tap.impulse.place[0];
            momentum += j;
            spent += tap.work_j;
            x += tap.impulse.place[0] * j;
            t += at * j;
            wave += j.abs() / f64::from(patch.width[1]).powf(1.5);
            if tap.work_j > 0. {
                count += 1;
                let path = tap.spray_path();
                let [dx, dz, span, mean] = path.travel.map(f64::from);
                assert!(dx > 0.3 && dz.abs() < 1.0e-6 && span > 0.04);
                let start = (f64::from(u32::try_from(tick - 83).unwrap()) + 0.39
                    - f64::from(path.remaining.unwrap()))
                    * dt;
                near(start + span * mean, total.time);
                let mut measured = entry.loads().filter(|p| p.impulse[1] > 0.);
                let first = measured.next().unwrap();
                let last = measured.last().unwrap();
                near(start, first.time);
                near(start + span, last.time);
                near(path.place[0], first.place[0]);
                near(path.place[0] + dx, last.place[0]);
                let [a, b, c] = total.impulse;
                near(f64::from(tap.spray().0), a.hypot(b).hypot(c));
            }
        }
        near(momentum, total.impulse[1]);
        near(spent, 0.5 * total.loss);
        near(x / momentum, total.place[0]);
        near(t / momentum, total.time);
        assert!(wave * wave / (16. * PI.sqrt() * WATER_DENSITY) + spent <= total.loss);
        assert_eq!(count, 1);
    }
}

#[test]
fn wetting_closes_the_path_for_air_without_erasing_the_reaction() {
    let entry = crossing(0., [0., -4., 0.]);
    let first = |angle| {
        let sender = Mailbox::new(Limits::default(), false, None);
        sender.post_entry(1, 21, 0., 1. / 60., &entry, angle);
        let pages = sender.pages.lock().unwrap();
        let hit = pages.impulses.values().next().unwrap().impulses[0];
        let total: f64 = pages
            .impulses
            .values()
            .map(|p| p.impulses[0].impulse.vertical)
            .sum();
        (hit, total)
    };
    let (wet, a) = first(0.);
    let (open, b) = first(PI);
    near(a, b);
    near(wet.work_j, open.work_j);
    assert!(a > 0. && wet.work_j > 0.);
    assert!(matches!(wet.air, crate::interaction::air::Intake::Wetted));
    assert!(matches!(
        open.air,
        crate::interaction::air::Intake::Pocket(_)
    ));
}

#[test]
fn one_plunge_reserves_the_column_from_the_same_load_and_bad_clocks_post_nothing() {
    let sender = Mailbox::new(Limits::default(), false, None);
    let entry = crossing(0., [0., -9., 0.]);
    for (dt, at, angle) in [
        (0., 0., 0.),
        (1., -0.1, 0.),
        (1., 0.5, 4.),
        (f64::NAN, 0., 0.),
    ] {
        sender.post_entry(7, 11, at, dt, &entry, angle);
    }
    assert!(sender.pages.lock().unwrap().impulses.is_empty());
    sender.post_entry(7, 11, 0., 1. / 60., &entry, 1.);
    let pages = sender.pages.lock().unwrap();
    assert_eq!(pages.impulses.len(), 1);
    let tap = pages.impulses[&11].impulses[0];
    assert!(tap.cavity > 0.);
    near(
        tap.impulse.vertical,
        entry.loads().map(|x| x.impulse[1]).sum(),
    );
    near(2. * tap.work_j, entry.loads().map(|x| x.loss).sum());
}
