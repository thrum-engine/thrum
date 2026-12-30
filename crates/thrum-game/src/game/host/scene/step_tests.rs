//! Only a built-in function item acquires a step name. No authored
//! callback changes its stream or its place among the declared rules.
use super::Scene;
use crate::{Game, Random, definition::steps::STEP_NAME, physics, seconds};

#[derive(crate::Phase)]
enum Watch {
    Patrol,
}

fn step(_: Random) {}

#[test]
fn the_game_binds_main_entry_exit_and_expiry_steps_once() {
    let mut scene = Scene::<()>::default();
    scene.on_enter(physics::step);
    scene.rules((step, physics::step));
    scene.on_exit(physics::step);
    scene
        .phase(Watch::Patrol)
        .on_enter(physics::step)
        .rules(physics::step)
        .on_exit(physics::step)
        .lasts(seconds(1))
        .then_run(physics::step);
    let authored = &scene.definition.plan.main[0].1.invoke;
    let (own, stream) = (authored.name, authored.stream);
    let mut visits = 0;
    scene.name_steps(|rule| {
        visits += 1;
        if rule.name != own {
            rule.name = "implementation::moved::step";
        }
        crate::simulation::steps::name(rule);
    });
    let mut callbacks = Vec::new();
    scene.definition.plan.callback_names(&mut callbacks);
    assert_eq!(visits, 8);
    assert_eq!(callbacks[0], own);
    assert_eq!(callbacks[1..], [STEP_NAME; 7]);
    assert_eq!(scene.definition.plan.main[0].1.invoke.stream, stream);
    #[cfg(feature = "dev")]
    {
        let scene = &scene.definition.plan;
        assert_eq!(scene.enter[0].written_order, 0);
        assert_eq!(scene.main[0].1.written_order, 1);
        assert_eq!(scene.main[1].1.written_order, 2);
        assert_eq!(scene.exit[0].written_order, 3);
        assert_eq!(scene.phases[0].enter[0].written_order, 4);
        assert_eq!(scene.main[2].1.written_order, 5);
        assert_eq!(scene.phases[0].exit[0].written_order, 6);
    }
}

#[test]
fn the_game_binds_steps_before_duplicate_and_setting_checks() {
    let game = Game::new("One step").scene(|scene: &mut Scene| {
        scene.rules((physics::step, physics::step));
    });
    let Err(error) = game.test() else {
        panic!("a scene cannot run its rigid body step twice");
    };
    assert_eq!(error.code(), "T0250");
}
