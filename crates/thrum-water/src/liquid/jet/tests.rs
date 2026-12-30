use super::*;
use glam::DVec3;
use thrum_water_model::{GRAVITY, JetInlet};
fn port() -> FreeJet {
    FreeJet::new(Some(0.24), [1., 0., 0.])
}
const MOUTH: JetRelease = JetRelease {
    origin: [0., 1., 0.],
    velocity: [0., 0., 3.],
    area_m2: 0.008,
    label: 17.,
    age: 0.,
};

fn sample(age: f64) -> JetRelease {
    let inlet = JetInlet::new(MOUTH.area_m2, 3., port().width).unwrap();
    JetRelease {
        age,
        label: MOUTH.label - age * inlet.label_rate(),
        ..MOUTH
    }
}

#[test]
fn intermediate_skins_follow_the_same_material_and_carry_the_same_flow() {
    let rate = JetInlet::new(MOUTH.area_m2, 3., port().width)
        .unwrap()
        .label_rate();
    let draw = |steps| {
        let samples: Vec<_> = (0..=steps)
            .map(|i| sample(f64::from(i) * 0.20 / f64::from(steps)))
            .collect();
        let mut out = Vec::new();
        port().append(&mut out, &samples, 1. / 60., None);
        assert!(out.len() <= 3 * FreeJet::triangles(samples.len()));
        let (strips, tail) = out.as_chunks::<{ 6 * N }>();
        assert!(tail.is_empty());
        let mut points = Vec::new();
        let mut steep = 0;
        for strip in strips {
            let age = (MOUTH.label + f64::from(strip[0].material[1])) / rate;
            let centre = DVec3::new(0., 1. - 0.5 * GRAVITY * age * age, 3. * age);
            let velocity = DVec3::new(0., -GRAVITY * age, 3.);
            let mut flow = 0.;
            for edge in strip.as_chunks::<6>().0 {
                let p = Vec3::from_array(edge[0].position).as_dvec3() - centre;
                let q = Vec3::from_array(edge[1].position).as_dvec3() - centre;
                flow += p.cross(q).dot(velocity) * 0.5;
                let normal = Vec3::from_array(edge[0].normal).as_dvec3();
                assert!((normal.length() - 1.).abs() < 1e-5);
                if normal.dot(velocity.normalize()).abs() > 0.05 {
                    steep += 1;
                }
            }
            assert!((flow - 3. * MOUTH.area_m2).abs() < 2e-6, "{age}: {flow}");
            points.push(strip[0].position);
        }
        assert!(steep > 10);
        points
    };
    let spare = draw(1);
    let dense = draw(12);
    assert!(spare.len() > 50);
    for p in spare {
        assert!(
            dense
                .iter()
                .any(|&v| Vec3::from_array(p).distance(Vec3::from_array(v)) < 1e-6)
        );
    }
}

#[test]
fn the_upper_edge_reaches_the_receiver_only_after_contact() {
    let sample = sample(0.20);
    let face = port().section(sample).unwrap();
    let mut air = Vec::new();
    let mut water = Vec::new();
    port().append(&mut air, &[MOUTH, sample], 0., None);
    port().append(&mut water, &[MOUTH, sample], 0., Some(face.centre.y));
    assert_eq!(air.len() + 6 * N, water.len());
    let last = |out: &[Vertex]| {
        out[out.len() - 6 * N..]
            .as_chunks::<6>()
            .0
            .iter()
            .map(|e| e[2].position[1])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert!(last(&air) > face.centre.y + 0.005);
    assert!((last(&water) - face.centre.y).abs() < 1e-5);
}

#[test]
fn a_chattering_valve_shares_one_budget_without_joining_its_tails() {
    let mut pipe = port();
    pipe.bore = 0.1;
    let mut out = Vec::new();
    let mut total = 0;
    for i in 0..32 {
        let start = 0.05 * f64::from(i);
        let samples = [sample(start), sample(start + 0.03)];
        let last = pipe.section(samples[1]).unwrap();
        let begin = out.len();
        pipe.append(&mut out, &samples, 1. / 60., Some(last.centre.y));
        total += samples.len();
        assert!(out.len() <= 3 * FreeJet::triangles(total));
        if i > 0 {
            let first = pipe.section(samples[0]).unwrap();
            assert_eq!(out[begin].position, first.points[0].to_array());
        }
    }
}

#[test]
fn a_contact_throws_water_within_the_available_head_and_the_vessel_walls() {
    let current = sample(0.20);
    let at = port().section(current).unwrap().centre;
    let mut out = Vec::new();
    assert!(
        port()
            .append(&mut out, &[MOUTH, current], 0., None)
            .is_none()
    );
    let contact = port()
        .append(&mut out, &[MOUTH, current], 0., Some(at.y))
        .unwrap();
    let mut seen = 0;
    for t in [0., 0.015, 0.12, 0.5] {
        out.clear();
        contact.splash(&mut out, 0.025, t, 1. / 60., |p| {
            let delta = Vec3::from_array(p.centre) - at;
            assert!(delta.y >= 0.);
            // Before the first impact no spray is already in flight.
            assert!(delta.y <= 2. * t && delta.y <= 0.20);
            seen += 1;
            delta.x <= 0.
        });
        assert!(out.len() <= 3 * JetImpact::TRIANGLES);
        assert!(
            out.iter()
                .filter(|v| v.curved < 0.)
                .all(|v| v.position[0] <= at.x + 0.5 * v.thickness)
        );
    }
    assert!(seen > 20);
}
