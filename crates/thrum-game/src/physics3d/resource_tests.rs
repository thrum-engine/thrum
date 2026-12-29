//! Held contact snapshots stay unchanged as the writer and history reuse their slots.
use std::num::NonZeroUsize;

use super::PhysicsContacts3d;
use crate::prelude::*;

#[test]
fn the_contact_payload_survives_history_reuse_and_replay() -> Result {
    let mut game = Game::new("Contact copies")
        .scene(|scene: &mut Scene| {
            scene.resource(PhysicsContacts3d::default());
            scene.physics3d(Physics3d::gravity(vec3(0, -10, 0)));
            scene.on_enter(|mut entities: Entities<'_>| {
                entities.spawn((
                    Transform3d::at(0, -1, 0),
                    Collider3d::cuboid(10, 2, 10),
                    Body3d::fixed(),
                ));
                entities.spawn((
                    Transform3d::at(0, 0.49, 0),
                    Collider3d::sphere(0.5),
                    Body3d::dynamic(),
                ));
            });
            scene.rules(physics3d::step);
        })
        .test_setup()
        .history_ticks(NonZeroUsize::new(4).expect("positive"))
        .start()?;
    game.step()?;
    let held = game.test_state().resources.clone();
    let contacts = held.get::<PhysicsContacts3d>().expect("active");
    assert_eq!(contacts.contacts.entries().len(), 1);
    let original = contacts.contacts.clone();
    game.step_ticks(12)?;
    let digest = game.digest();
    game.rewind(4)?;
    for _ in 0..4 {
        assert!(game.replay_next()?);
    }
    assert_eq!(game.digest(), digest);
    assert_eq!(contacts.contacts, original);
    Ok(())
}
