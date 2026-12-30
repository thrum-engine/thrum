//! Imported geometry, placement and the stable names of file objects.
//! Both detached pieces and attached models use the same conversions.

use thrum_core::profile::Digest;
use thrum_scenery::{Lamp, Level, LevelModel, Place};

use crate::{
    Data, Light3d, Model, ModelAsset, Transform3d, Vec3,
    data::{DataWriter, schema_id},
    ids::scenery::SceneryCatalog,
    scenery,
    transform::Rot3,
};

#[derive(Clone, Copy)]
pub(super) struct BoundLevel<'a> {
    pub(super) level: &'a Level,
    pub(super) scenery: &'a SceneryCatalog,
    pub(super) labels: &'a crate::ids::model::Names,
}

impl std::ops::Deref for BoundLevel<'_> {
    type Target = Level;
    fn deref(&self) -> &Level {
        self.level
    }
}

pub(super) fn print(write: impl FnOnce(&mut Digest<'_>)) -> u64 {
    let mut digest = Digest::default();
    write(&mut digest);
    digest.finish()
}

pub(super) fn print_of(value: &impl Data) -> u64 {
    print(|digest| value.write(&mut DataWriter::new(digest)))
}

/// An object's name without the number that Blender gives a copy.
pub(super) fn plain(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((own, number))
            if !own.is_empty()
                && number.len() >= 3
                && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            own
        }
        _ => name,
    }
}

/// Whether an object's name, or that name without its number, fits a pattern.
pub(super) fn fits(pattern: &str, name: &str) -> bool {
    fn all(pattern: &[u8], name: &[u8]) -> bool {
        match (pattern.split_first(), name.split_first()) {
            (None, None) => true,
            (Some((b'*', rest)), _) => {
                all(rest, name)
                    || name
                        .split_first()
                        .is_some_and(|(_, name)| all(pattern, name))
            }
            (Some((own, pattern)), Some((letter, name))) => own == letter && all(pattern, name),
            _ => false,
        }
    }
    [name, plain(name)]
        .iter()
        .any(|name| all(pattern.as_bytes(), name.as_bytes()))
}

pub(super) fn alike(place: Place) -> bool {
    let [x, y, z] = place.size;
    (x - y).abs() < 1e-4 && (y - z).abs() < 1e-4
}

/// The place of a copy as its model is stretched for it: one that is larger on every side alike is as
/// large as its model, on an entity that is larger.
pub(super) fn unstretched(place: Place) -> Place {
    if alike(place) {
        let size = [1.0; 3];
        Place { size, ..place }
    } else {
        place
    }
}

/// Where an object stands, and as large as it is if `scaled` and it is so on every side alike.
pub(super) fn posed(place: Place, scaled: bool) -> Transform3d {
    let [x, y, z, w] = place.turn;
    let pose = Transform3d::from(scenery::place(place.at)).rotated(Rot3::from_quaternion(
        scenery::place([x, y, z]),
        crate::num(w),
    ));
    if scaled && alike(place) {
        pose.scaled(place.size[0])
    } else {
        pose
    }
}

pub(super) fn asset(model: &LevelModel, scenery: &SceneryCatalog) -> ModelAsset {
    let id = schema_id(&model.name, &[]);
    ModelAsset::file_model(
        id,
        scenery,
        scenery::place(model.low),
        scenery::place(model.high),
    )
}

/// A model as large as a copy of it is.
pub(super) fn stretched(asset: ModelAsset, place: Place) -> Model {
    let mut model = Model::new(asset);
    let by = scenery::place(place.size);
    let own = model.size;
    model.size = Vec3 {
        x: own.x * by.x,
        y: own.y * by.y,
        z: own.z * by.z,
    };
    model
}

/// A lamp as strong as its file has it, and lighting as far as it is seen to.
pub(super) fn light(lamp: &Lamp) -> Light3d {
    /// What a lamp without a range still gives where it ends, in lux. Less is not seen by day or
    /// under another lamp.
    const LEAST: f32 = 0.2;
    let reach = lamp.reach.unwrap_or_else(|| (lamp.candela / LEAST).sqrt());
    Light3d::from_file(
        {
            let [r, g, b] = lamp.color;
            crate::Color::rgb(r, g, b)
        },
        lamp.candela,
        reach.clamp(0.5, 100.0),
        lamp.cone,
    )
}
