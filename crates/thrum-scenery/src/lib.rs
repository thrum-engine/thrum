//! What a game's rules know of its model files.
//!
//! A picture of a model is cooked into a store that only a screen reads. The rules of a game run
//! where there is no screen, on a server and in a test, and have to know the same model: which of
//! it is solid, and what a level made in a modelling program holds. That is this file. The game
//! command writes it beside the game's other generated names, the game carries its bytes, and a
//! running game reads it again after a save.
//!
//! The format is little-endian words with nothing in it that a reader has to work out: a mesh is
//! its corners and triangles, a hull its corners and faces.

mod bytes;
mod level;
#[cfg(test)]
mod tests;

pub use bytes::{Broken, VERSION};
pub use level::{Kind, Lamp, Level, LevelModel, Place, Thing, Value, Wish};

use bytes::{MAGIC, Reader, Writer};

/// Everything the models and levels of one game say to its rules.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scenery {
    /// How solid each model is.
    pub models: Vec<Solids>,
    /// Every level file.
    pub levels: Vec<Level>,
}

/// How solid one model is, in its own frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solids {
    /// The model's name in the catalog.
    pub model: String,
    /// The surface of what stands still. Nothing where the maker said that nothing is solid.
    pub surface: Option<Surface>,
    /// The hulls of what moves.
    pub hulls: Vec<Hull>,
    /// How far the surface strays from what is drawn, in metres, at most.
    pub away: f32,
    /// Who shaped it.
    pub by: By,
    /// One number for what it was made from, so that it need not be made again.
    pub source: u64,
}

/// Where the solid shape of a model comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    /// Its own triangles.
    #[default]
    Triangles,
    /// Its triangles, with fewer of them.
    Fewer,
    /// Shapes the maker put in the file for it.
    Maker,
}

/// A triangle mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// Corners in metres.
    pub corners: Vec<[f32; 3]>,
    /// Each triangle by the places of its corners, counter-clockwise from the front.
    pub triangles: Vec<[u32; 3]>,
}

/// A convex solid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hull {
    /// Corners in metres.
    pub corners: Vec<[f32; 3]>,
    /// Each face by the places of its corners, counter-clockwise from outside.
    pub faces: Vec<Vec<u8>>,
}

impl Solids {
    /// Whether a generated model constant still supplies exactly these
    /// static triangles and moving hulls. A newer source stamp alone
    /// does not change the collision geometry.
    #[must_use]
    pub fn same_shape(&self, other: &Self) -> bool {
        self.model == other.model && self.surface == other.surface && self.hulls == other.hulls
    }
}

impl Scenery {
    /// Cameras and model constants work outside of any game or world.
    /// Their data belongs to their library. The other level objects can
    /// be replaced by a new description without recompiling the code.
    #[must_use]
    pub fn same_constants(&self, other: &Self) -> bool {
        fn cameras(scenery: &Scenery) -> impl Iterator<Item = (&str, &Thing)> {
            scenery.levels.iter().flat_map(|level| {
                level
                    .things
                    .iter()
                    .filter(|item| matches!(item.kind, Kind::Camera { .. }))
                    .map(|item| (level.name.as_str(), item))
            })
        }
        self.models.len() == other.models.len()
            && self
                .models
                .iter()
                .zip(&other.models)
                .all(|(a, b)| a.same_shape(b))
            && cameras(self).eq(cameras(other))
    }

    /// The file's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.raw(&MAGIC);
        out.word(VERSION);
        out.list(&self.models, |out, model| {
            out.words(&model.model);
            out.option(model.surface.as_ref(), |out, surface| {
                out.list(&surface.corners, |out, corner| out.numbers(corner));
                out.list(&surface.triangles, |out, triangle| {
                    for corner in triangle {
                        out.word(*corner);
                    }
                });
            });
            out.list(&model.hulls, |out, hull| {
                out.list(&hull.corners, |out, corner| out.numbers(corner));
                out.list(&hull.faces, |out, face| {
                    out.list(face, |out, corner| out.raw(&[*corner]));
                });
            });
            out.numbers(&[model.away]);
            out.raw(&[match model.by {
                By::Triangles => 0,
                By::Fewer => 1,
                By::Maker => 2,
            }]);
            out.long(model.source);
        });
        out.list(&self.levels, |out, level| {
            out.words(&level.name);
            out.list(&level.models, |out, model| {
                out.words(&model.name);
                out.numbers(&model.low);
                out.numbers(&model.high);
                out.raw(&[u8::from(model.drawn)]);
            });
            out.list(&level.things, Writer::thing);
            out.long(level.source);
        });
        out.bytes
    }

    /// Read a file.
    ///
    /// # Errors
    /// Reports a file that another version wrote, or one that is cut short or no such file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Broken> {
        let mut from = Reader::new(bytes);
        if from.raw::<4>()? != MAGIC {
            return Err(Broken::Other);
        }
        let version = from.word()?;
        if version != VERSION {
            return Err(Broken::Version(version));
        }
        let models = from.list(|from| {
            Ok(Solids {
                model: from.words()?,
                surface: from.option(|from| {
                    Ok(Surface {
                        corners: from.list(Reader::numbers)?,
                        triangles: from
                            .list(|from| Ok([from.word()?, from.word()?, from.word()?]))?,
                    })
                })?,
                hulls: from.list(|from| {
                    Ok(Hull {
                        corners: from.list(Reader::numbers)?,
                        faces: from.list(|from| from.list(|from| Ok(from.raw::<1>()?[0])))?,
                    })
                })?,
                away: from.numbers::<1>()?[0],
                by: match from.raw::<1>()?[0] {
                    0 => By::Triangles,
                    1 => By::Fewer,
                    2 => By::Maker,
                    _ => return Err(Broken::Other),
                },
                source: from.long()?,
            })
        })?;
        let levels = from.list(|from| {
            Ok(Level {
                name: from.words()?,
                models: from.list(|from| {
                    Ok(LevelModel {
                        name: from.words()?,
                        low: from.numbers()?,
                        high: from.numbers()?,
                        drawn: from.raw::<1>()?[0] != 0,
                    })
                })?,
                things: from.list(Reader::thing)?,
                source: from.long()?,
            })
        })?;
        from.end()?;
        Ok(Self { models, levels })
    }
}
