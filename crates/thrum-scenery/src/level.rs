//! Objects placed in a level and the space they occupy.

/// A level file: everything in it by name, where it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    /// The level's name in the catalog.
    pub name: String,
    /// The models it draws. Copies of one share an entry.
    pub models: Vec<LevelModel>,
    /// What stands in it, in the order of the file.
    pub things: Vec<Thing>,
    /// One number for what it was made from, so that it need not be made again.
    pub source: u64,
}

/// One model a level draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelModel {
    /// Its name in the catalog and the store.
    pub name: String,
    /// Least corner of the box it fills.
    pub low: [f32; 3],
    /// Greatest corner of the box it fills.
    pub high: [f32; 3],
    /// Whether a copy of it is drawn. One that is only solid has no picture.
    pub drawn: bool,
}

/// One object of a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// Its name in the modelling program.
    pub name: String,
    /// The names of what it hangs under, outermost first.
    pub under: Vec<String>,
    /// Where it stands.
    pub place: Place,
    /// What it is.
    pub kind: Kind,
    /// The properties its maker gave it.
    pub values: Vec<(String, Value)>,
}

/// Where an object of a level stands, which way it is turned and how large it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Metres from the level's origin.
    pub at: [f32; 3],
    /// A unit quaternion, x, y, z and w.
    pub turn: [f32; 4],
    /// Its size on its own axes, against the model's.
    pub size: [f32; 3],
}

impl Default for Place {
    fn default() -> Self {
        Self {
            at: [0.0; 3],
            turn: [0.0, 0.0, 0.0, 1.0],
            size: [1.0; 3],
        }
    }
}

/// What an object of a level is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    /// A place with a name.
    #[default]
    Mark,
    /// A copy of one of the level's models.
    Model {
        /// Which one.
        model: u32,
        /// How solid the maker wants this copy.
        solid: Wish,
    },
    /// A lamp.
    Lamp(Lamp),
    /// A camera.
    Camera {
        /// The angle it sees from bottom to top, in radians.
        tall: f32,
        /// How near it sees, in metres.
        near: f32,
    },
}

/// How solid a maker wants an object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wish {
    /// As it looks.
    #[default]
    AsItLooks,
    /// The box around it.
    Box,
    /// Not at all.
    Nothing,
    /// Solid, and not drawn.
    Unseen,
}

/// A lamp of a level.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lamp {
    /// Red, green and blue of its light, linear.
    pub color: [f32; 3],
    /// How bright it is towards what it lights, in candela.
    pub candela: f32,
    /// How far it reaches in metres, or nothing where the file sets no end to it.
    pub reach: Option<f32>,
    /// The half angles of a spot where it starts to fade and where it ends, in radians.
    pub cone: Option<[f32; 2]>,
}

/// The value of a property.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// True or false.
    Bool(bool),
    /// A whole number.
    Whole(i64),
    /// A number.
    Number(f64),
    /// Words.
    Words(String),
    /// Several values in order.
    List(Vec<Value>),
    /// Values by name.
    Group(Vec<(String, Value)>),
}

impl Level {
    /// How far an object reaches from the level's origin along any axis, in metres.
    #[must_use]
    pub fn reach(&self, thing: &Thing) -> f32 {
        let Place { at, turn, size } = thing.place;
        let model = match thing.kind {
            Kind::Model { model, .. } => self.models.get(model as usize),
            _ => None,
        };
        let [low, high] = model.map_or([[0.0; 3]; 2], |model| [model.low, model.high]);
        let farthest =
            |place: [f32; 3]| place.iter().fold(0.0_f32, |far, axis| far.max(axis.abs()));
        (0..8).fold(0.0, |far, corner| {
            let own = std::array::from_fn(|axis| {
                let end = if corner >> axis & 1 == 0 { low } else { high };
                end[axis] * size[axis]
            });
            let turned = turned(own, turn);
            far.max(farthest(std::array::from_fn(|axis| {
                at[axis] + turned[axis]
            })))
        })
    }
}

/// A place turned by a unit quaternion.
fn turned(at: [f32; 3], [x, y, z, w]: [f32; 4]) -> [f32; 3] {
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let once = cross([x, y, z], at).map(|axis| axis * 2.0);
    let twice = cross([x, y, z], once);
    std::array::from_fn(|axis| at[axis] + w * once[axis] + twice[axis])
}
