//! A yard beside a lake as a storm comes up and goes over. The rain falls on stone, grass, wood, cloth
//! and water, and leaves puddles behind. A fire in the open goes out, and the one in the shed lives.
//!
//! ```sh
//! cd examples/storm
//! cargo play
//! cargo play --scene 'Storm(view: 5, sun: -25, bearing: 215, rests: true)'
//! ```
//!
//! The views are [`VIEWS`], counted from one: the yard and the shed, from inside the shed, close to the
//! stones, along the shore, a lamp at the gate, and two people. A scene that `rests` has rained for a
//! minute already and goes on.

pub mod rules;

use rules::{Fire, Lamp, Storm};
use thrum::prelude::*;

/// Where each view's eye is, and what it looks at.
pub const VIEWS: [[[f32; 3]; 2]; 8] = [
    [[4.6, 1.65, 1.4], [-3.0, 1.0, -5.0]],
    [[-5.2, 1.65, -7.4], [3.0, 1.1, -3.0]],
    [[2.4, 0.95, 0.4], [0.6, 0.0, -2.6]],
    [[3.0, 0.5, 15.6], [4.4, -1.0, 20.0]],
    [[7.0, 1.6, 0.2], [2.6, 1.9, -3.6]],
    [[1.6, 1.6, 0.6], [-0.6, 1.2, -3.0]],
    [[15.0, 1.9, 8.5], [22.0, 1.0, 15.0]],
    [[23.2, 1.7, 15.6], [6.0, 1.4, 2.0]],
];

/// Describe the game with its one place.
pub fn game() -> Game {
    Game::new("Storm")
        .add(rules_module!(crate::rules))
        .look(Look::standard())
        .scene(storm)
}

fn storm(scene: &mut Scene<Storm>) {
    scene.sky(Sky::clear());
    scene.ground(rules::land().on(rules::GROUND));
    scene.weather(Weather::cloudy());
    scene.camera(Camera3d::looking_at(VIEWS[0][0], VIEWS[0][1]).fov(60.0));
    scene.on_enter((rules::build, rules::light, rules::stand));
    scene.rules((rules::turn, rules::drown));
    scene.each_frame((sky, watch, burn));
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn sky(place: Res<'_, Storm>, mut sky: Screen<'_, Sky>) {
    *sky = Sky::clear().sun(place.sun as f32, place.bearing as f32);
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn watch(place: Res<'_, Storm>, mut camera: Screen<'_, Camera3d>) {
    let view = (place.view.max(1) as usize - 1).min(VIEWS.len() - 1);
    let [eye, to] = VIEWS[view];
    *camera = Camera3d::looking_at(eye, to).fov(60.0);
}

/// A fire is as bright as it is hot, and wavers.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn burn(
    fires: Query<'_, (Entity, &Fire)>,
    lamps: Query<'_, Entity, With<Lamp>>,
    mut lights: Shown<'_, Light3d>,
    mut models: Shown<'_, Model>,
) {
    for (entity, fire) in &fires {
        let heat = fire.heat.f32();
        lights.of(entity).strength(heat);
        lights.of(entity).flicker(0.25 * heat);
        if heat <= 0.0 {
            models.of(entity).hide();
        } else {
            models.of(entity).scale(0.4 + 0.6 * heat);
        }
    }
    for lamp in &lamps {
        lights.of(lamp).flicker(0.03);
    }
}
