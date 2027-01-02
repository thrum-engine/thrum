//! A repeatable walk. In a game the character, terrain and props provide these facts.
use thrum::prelude::*;

#[derive(Resource, Default)]
pub struct Walk {
    pub z: Num,
    pub pulling: bool,
    elapsed: Seconds,
}

#[derive(Event)]
pub enum Action {
    Step { right: bool, stone: bool, z: Num },
    Unlatch,
    Open,
    Pull,
    Strike,
}

pub fn path(scene: &mut Scene) {
    scene.resource(Walk {
        z: num(7.5),
        ..Walk::default()
    });
    scene.rules(walk);
}

fn walk(mut walk: ResMut<Walk>, tick: Tick, mut events: Emit<Action>, mut scenes: Scenes) {
    let now = tick.in_scene();
    let last = walk.elapsed;
    walk.elapsed = now;
    // Pause on the threshold, then walk to the rope.
    let walked = now.min(seconds(4)) + (now - seconds(5)).min(seconds(4));
    walk.z = num(7.5) - walked.num() * 1.5;
    walk.pulling = (seconds(9.48)..seconds(11.2)).contains(&now);

    let crossed = |at| last < at && at <= now;
    for n in 0..15 {
        let delay = if n >= 7 { seconds(1) } else { seconds(0) };
        if crossed(seconds(0.42) + seconds(0.53) * Num::from(n) + delay) {
            events.send(Action::Step {
                right: n % 2 == 1,
                stone: walk.z < 0.5,
                z: walk.z,
            });
        }
    }
    for (time, action) in [
        (seconds(4.05), Action::Unlatch),
        (seconds(4.18), Action::Open),
        (seconds(9.48), Action::Pull),
        (seconds(9.92), Action::Strike),
    ] {
        if crossed(time) {
            events.send(action);
        }
    }
    if now >= seconds(16) {
        scenes.go_to(());
    }
}
