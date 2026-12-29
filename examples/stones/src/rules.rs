//! A ring of seven standing stones at dawn.

use crate::art::meshes;
use thrum::prelude::*;

/// The one place in this game.
#[derive(Scene, Default)]
pub struct Circle;

/// Turn each stone onto its broad end, with its face toward the centre.
pub fn build(mut entities: Entities<'_>) {
    let upright = Rot3::about(Vec3::Z, Angle::degrees(-90));
    let rock = || {
        Model::new(meshes::ROCK)
            .material(Material::matte(Color::rgb(0.42, 0.40, 0.36)).roughness(0.9))
    };
    let (low, high) = meshes::ROCK.bounds();
    for index in 0..7 {
        let bearing = Angle::turns(Num::from(index) / 7);
        let rotation = Rot3::about_y(-bearing) * upright;
        let size = num(0.85) + num(0.12) * (index % 3);
        // The lowest point of the rotated rock was its largest X coordinate.
        let at = Transform3d::at(bearing.sin() * 6, high.x * size, -bearing.cos() * 6)
            .rotated(rotation)
            .scaled(size);
        entities.spawn((at, rock()));
    }
    let fallen = Transform3d::at(0, -low.y * num(0.6), 0)
        .turned_y(Angle::degrees(-23))
        .scaled(0.6);
    entities.spawn((fallen, rock()));
}
