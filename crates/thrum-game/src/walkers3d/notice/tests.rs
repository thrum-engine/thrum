use super::*;

fn watcher(who: Entity) -> Watcher {
    Watcher {
        who,
        whole: who,
        eyes: Vec3::ZERO,
        facing: Vec3::X,
    }
}

#[test]
fn the_first_of_equal_noises_wins_in_the_absence_of_ground() {
    let who = Entity(10);
    for first in [Vec3::X, Vec3::Z] {
        let mut mind = Mind {
            watcher: watcher(who),
            senses: Senses3d::of(Layer::new("people")),
            keeps: None,
            down: false,
        };
        let mut sounds = Noises3d::default();
        sounds.make_by(who, Vec3::ZERO, 10);
        sounds.make(Vec3::Y * 4, 1);
        sounds.make(first, 3);
        sounds.make(-first, 3);
        mind.listen(&sounds.0, None, Tick::test(3), &|_| None);
        let heard = mind.senses.heard().unwrap();
        assert_eq!(heard.place, first);
        assert_eq!(heard.since, Seconds::ZERO);
    }
}
