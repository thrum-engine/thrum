use super::{NOISES, Noises3d};
use crate::{Entity, Num, Vec3, seconds};

#[test]
fn the_queue_ages_reports_once_for_every_listener_and_reuses_its_bound() {
    let source = Entity(10);
    let mut pending = Noises3d::default();
    pending.make_by(source, Vec3::X, -1);
    pending.report(Vec3::Y, Num::ONE, Some(source), Vec3::Z, seconds(2));
    for _ in 2..NOISES {
        pending.make(Vec3::X, 2);
    }
    let full = pending.clone();
    pending.make(Vec3::Z, 99);
    assert_eq!(pending, full);
    pending.age_reports(seconds(1));
    for _ in 0..2 {
        let mut sounds = pending.sounds();
        assert_eq!(sounds.len(), NOISES);
        let step = sounds.next().unwrap();
        assert_eq!(step.by(), Some(source));
        assert_eq!(step.place(), Vec3::X);
        assert_eq!(step.carries(), Num::ZERO);
        assert_eq!(step.tells(), None);
        let report = sounds.next().unwrap();
        assert_eq!(report.by(), None);
        assert_eq!(report.place(), Vec3::Y);
        assert_eq!(report.tells(), Some((Some(source), Vec3::Z, seconds(3))));
        assert!(sounds.all(|noise| noise.place() == Vec3::X));
    }
    pending.clear();
    assert!(pending.is_empty());
    pending.make(Vec3::Z, 1);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending.sounds().next().unwrap().place(), Vec3::Z);
}
