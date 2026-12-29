//! A lantern above a striped tower at sunset.

use crate::art::meshes;
use thrum::prelude::*;

/// The one place in this game.
#[derive(Scene, Default)]
pub struct Headland;

/// Only the tower takes the striped paint. The rocks keep their plain material.
pub fn build(mut entities: Entities<'_>) {
    let paint = Material::matte(Color::WHITE).shaded(crate::art::LANTERN);
    let tower = Model::new(meshes::LIGHTHOUSE).standing().material(paint);
    entities.spawn((Transform3d::ORIGIN, tower));
    let stone = Material::matte(Color::rgb(0.20, 0.19, 0.18)).roughness(0.9);
    for (x, z, scale, turn) in [
        (num(3.2), num(-1.0), num(1.2), 20),
        (num(-2.6), num(2.4), num(0.8), 140),
        (num(1.0), num(4.5), num(1.5), 75),
    ] {
        let at = Transform3d::at(x, -meshes::ROCK.bounds().0.y * scale, z)
            .turned_y(-Angle::degrees(turn))
            .scaled(scale);
        entities.spawn((at, Model::new(meshes::ROCK).material(stone)));
    }
}
