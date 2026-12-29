//! A walled garden in afternoon sun.

use crate::art::meshes;
use thrum::prelude::*;

/// The one place in this game.
#[derive(Scene, Default)]
pub struct Courtyard;

/// Set out the wall, paving and lamp, then scatter rocks on both sides of the path.
pub fn build(mut entities: Entities<'_>) {
    let metal = Material::metal(Color::rgb(0.09, 0.09, 0.10)).roughness(0.5);
    let lamp = Transform3d::at(2.05, 2, -1.02);
    for (mesh, tint, rough) in [
        (meshes::WALL, Color::rgb(0.46, 0.40, 0.31), num(0.9)),
        (meshes::PAVING, Color::rgb(0.36, 0.34, 0.31), num(0.8)),
        (meshes::EARTH, Color::rgb(0.16, 0.15, 0.11), num(0.95)),
    ] {
        entities.spawn((
            Transform3d::ORIGIN,
            weathered(mesh, Material::matte(tint).roughness(rough)),
        ));
    }
    entities.spawn((lamp, weathered(meshes::LAMP, metal)));
    entities.spawn((
        lamp,
        weathered(
            meshes::LAMP_GLASS,
            Material::matte(Color::WHITE).roughness(0.4),
        ),
    ));
    entities.spawn((
        lamp,
        Light3d::point(Color::rgb(1.0, 0.625, 0.28125), 9).lumens(201),
    ));
    let copper = Material::metal(Color::rgb(0.93, 0.52, 0.34)).roughness(0.24);
    entities.spawn((
        Transform3d::at(-1.05, 0.02, -0.3),
        weathered(meshes::POT, copper),
    ));

    for (x, z, turn, scale) in [
        (num(-2.1), num(1.3), 20, num(0.42)),
        (num(-1.75), num(2.0), 140, num(0.2)),
        (num(2.9), num(0.4), 75, num(0.5)),
        (num(3.5), num(1.5), 200, num(0.22)),
        (num(-5.6), num(-2.6), 310, num(1.5)),
        (num(6.8), num(-6.5), 100, num(2.3)),
    ] {
        let stone = Material::matte(Color::rgb(0.33, 0.30, 0.26)).roughness(0.88);
        let at = Transform3d::at(x, num(-0.05) - meshes::ROCK.bounds().0.y * scale, z)
            .turned_y(-Angle::degrees(turn))
            .scaled(scale);
        entities.spawn((at, weathered(meshes::ROCK, stone)));
    }
}

fn weathered(mesh: ModelAsset, paint: Material) -> Model {
    Model::new(mesh).material(paint.shaded(crate::art::WEATHERED))
}
