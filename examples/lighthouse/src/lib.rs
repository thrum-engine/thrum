//! A lantern above a striped tower at sunset.

pub mod art;
pub mod rules;

use thrum::prelude::*;

#[derive(Settings)]
struct Sun {
    #[slider(-8.0..=60.0, default = 6.0, step = 0.5, label = "Sun elevation", unit = "°")]
    elevation: f32,
    #[slider(0.0..=360.0, default = 250.0, step = 1.0, label = "Sun azimuth", unit = "°")]
    azimuth: f32,
}

#[derive(Settings)]
struct Camera {
    #[slider(0.0..=360.0, default = 200.0, step = 1.0, label = "Camera orbit", unit = "°")]
    orbit: f32,
    #[slider(12.0..=60.0, default = 30.0, step = 0.5, label = "Camera distance", unit = " m")]
    distance: f32,
}

/// Describe the scene and the controls that affect only this screen.
pub fn game() -> Game {
    Game::new("Thrum lighthouse")
        .add(rules_module!(crate::rules))
        .local_settings::<Sun>()
        .local_settings::<Camera>()
        .scene(show)
}

fn show(scene: &mut Scene<rules::Headland>) {
    scene.sky(Sky::clear().sun(6.0, 250.0));
    scene.ground(
        Ground::flat().material(Material::matte(Color::rgb(0.62, 0.52, 0.38)).roughness(0.95)),
    );
    scene.camera(orbit(200.0, 30.0));
    scene.on_enter(rules::build);
    scene.each_frame(|sun: Screen<'_, Sun>, mut sky: Screen<'_, Sky>| {
        *sky = Sky::clear().sun(sun.elevation, sun.azimuth);
    });
    scene.each_frame(
        |settings: Screen<'_, Camera>, mut view: Screen<'_, Camera3d>| {
            *view = orbit(settings.orbit, settings.distance);
        },
    );
}

fn orbit(degrees: f32, distance: f32) -> Camera3d {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Camera3d::looking_at([distance * sin, 1.7, -distance * cos], [0.0, 7.0, 0.0]).fov(50.0)
}
