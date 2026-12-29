//! A ring of seven standing stones at dawn.

pub mod art;
pub mod rules;

use thrum::prelude::*;

#[derive(Settings)]
struct Sun {
    #[slider(-6.0..=40.0, default = 3.0, step = 0.5, label = "Sun elevation", unit = "°")]
    elevation: f32,
    #[slider(40.0..=140.0, default = 85.0, step = 0.5, label = "Sun azimuth", unit = "°")]
    azimuth: f32,
}

#[derive(Settings)]
struct Camera {
    #[slider(0.0..=360.0, default = 270.0, step = 0.5, label = "Camera orbit", unit = "°")]
    orbit: f32,
}

/// Describe the scene and the controls that affect only this screen.
pub fn game() -> Game {
    Game::new("Stone circle at dawn")
        .add(rules_module!(crate::rules))
        .local_settings::<Sun>()
        .local_settings::<Camera>()
        .scene(show)
}

fn show(scene: &mut Scene<rules::Circle>) {
    scene.sky(Sky::clear().sun(3.0, 85.0));
    scene.ground(
        Ground::flat().material(Material::matte(Color::rgb(0.16, 0.15, 0.11)).roughness(1)),
    );
    scene.camera(orbit(270.0));
    scene.lens(Lens::clean().exposure(1.50));
    scene.on_enter(rules::build);
    scene.each_frame(|sun: Screen<'_, Sun>, mut sky: Screen<'_, Sky>| {
        *sky = Sky::clear().sun(sun.elevation, sun.azimuth);
    });
    scene.each_frame(
        |settings: Screen<'_, Camera>, mut view: Screen<'_, Camera3d>| {
            *view = orbit(settings.orbit);
        },
    );
}

fn orbit(degrees: f32) -> Camera3d {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Camera3d::looking_at([17.0 * sin, 1.7, -17.0 * cos], [0.0, 1.4, 0.0]).fov(40.0)
}
