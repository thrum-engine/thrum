//! A walled garden in afternoon sun.

pub mod art;
pub mod rules;

use thrum::prelude::*;

#[derive(Settings)]
struct Sun {
    #[slider(-20.0..=60.0, default = 25.0, step = 0.5, label = "Sun elevation", unit = "°")]
    elevation: f32,
    #[slider(0.0..=360.0, default = 150.0, step = 1.0, label = "Sun azimuth", unit = "°")]
    azimuth: f32,
}

#[derive(Settings)]
struct Display {
    #[toggle]
    exposure_zones: bool,
}

/// Describe the scene and the controls that affect only this screen.
pub fn game() -> Game {
    Game::new("Thrum starter")
        .add(rules_module!(crate::rules))
        .local_settings::<Sun>()
        .local_settings::<Display>()
        .scene(show)
}

fn show(scene: &mut Scene<rules::Courtyard>) {
    scene.sky(Sky::clear().sun(25.0, 150.0));
    scene.ground(Ground::flat().material(Color::rgb(0.16, 0.15, 0.11)));
    scene.camera(Camera3d::looking_at([2.6, 1.6, 6.2], [-0.25, 1.15, -0.8]).fov(46.0));
    scene.lens(Lens::clean().exposure(-0.24));
    scene.on_enter(rules::build);
    scene.each_frame(|sun: Screen<'_, Sun>, mut sky: Screen<'_, Sky>| {
        *sky = Sky::clear().sun(sun.elevation, sun.azimuth);
    });
    scene.each_frame(|display: Screen<'_, Display>, mut lens: Screen<'_, Lens>| {
        lens.exposure_zones = display.exposure_zones;
    });
}
