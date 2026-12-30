//! What is solid in one picture: every collider where the picture has it, the pieces of the level, what the last
//! tick asked of them and the marks of the game's own. The picture draws it, and an agent reads it in words.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use thrum_core::sim::PublicationPage;

use super::{TestGame, lives};
use crate::{
    Body2d, Body3d, Collider2d, Collider3d, Entity, Layer, Num, Transform2d, Transform3d,
    dev::seen::{Asked, From, Left, Listens, Reach, Sketch},
    frame::standing::{Showing, Stood},
    physics::Resting,
    sketch::{Form, Place, Spot},
    space::Geometry,
    vec2, vec3,
};

/// The most things and the most questions that an answer names.
const NAMED: usize = 24;

/// What a solid thing does, which is its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Does {
    /// A piece of the level, or a body that never moves.
    Stands,
    /// A piece of a 2D level that holds what comes from above alone.
    OneWay,
    /// A rule moves it, or nothing does.
    Rules,
    /// The physics move it.
    Body,
    /// The physics would, and it has come to rest.
    Asleep,
    /// It reports what it overlaps and stops nothing.
    Sensor,
}

impl Does {
    pub(in crate::game) const fn words(self) -> &'static str {
        match self {
            Self::Stands => "stands still",
            Self::OneWay => "from above only",
            Self::Rules => "moved by rules",
            Self::Body => "moved by physics",
            Self::Asleep => "at rest",
            Self::Sensor => "sensor",
        }
    }

    pub(in crate::game) const fn colour(self) -> [f32; 3] {
        match self {
            Self::Stands => [0.22, 0.32, 0.48],
            Self::OneWay => [0.06, 0.75, 0.7],
            Self::Rules => [0.1, 0.38, 1.0],
            Self::Body => [1.0, 0.3, 0.03],
            Self::Asleep => [0.42, 0.18, 0.07],
            Self::Sensor => [0.12, 0.85, 0.16],
        }
    }

    const fn colour_name(self) -> &'static str {
        match self {
            Self::Stands => "grey blue",
            Self::OneWay => "teal",
            Self::Rules => "blue",
            Self::Body => "orange",
            Self::Asleep => "brown",
            Self::Sensor => "green",
        }
    }
}

/// The colours of a question that met something, of one that met nothing and of the game's own marks.
pub(in crate::game) const MET: [f32; 3] = [1.0, 0.03, 0.42];
pub(in crate::game) const MISSED: [f32; 3] = [0.5, 0.36, 0.85];
pub(in crate::game) const MARKED: [f32; 3] = [1.0, 0.8, 0.03];

/// A shape as the engine tests it.
#[derive(Clone, Debug)]
pub(crate) enum Shape {
    /// A box in the plane with rounded corners: a circle, a capsule or a rectangle.
    Flat {
        at: [f32; 2],
        turn: f32,
        half: [f32; 2],
        round: f32,
    },
    /// The corners of a shape in the plane.
    Corners(Vec<[f32; 2]>),
    Deep(thrum_sim3d::Shape),
}

/// One solid thing.
#[derive(Clone, Debug)]
pub(crate) struct Thing {
    pub(crate) who: Option<Entity>,
    pub(crate) layer: Layer,
    pub(crate) does: Does,
    pub(crate) shapes: Vec<Shape>,
    /// How high a flat shape lies in a 3D game.
    pub(crate) height: f32,
}

/// Everything solid in one picture.
#[derive(Clone, Debug, Default)]
pub(in crate::game) struct Solid {
    pub(in crate::game) layers: crate::ids::layer::LayerNames,
    /// The colliders, in the order of their entities.
    pub(in crate::game) things: Vec<Thing>,
    /// The pieces of a 2D level.
    pub(in crate::game) level: Vec<Thing>,
    /// How many there are of each kind on each layer, the pieces of a 3D level too.
    pub(in crate::game) kinds: BTreeMap<(Does, Layer), usize>,
    /// What the last tick left, and what the last picture did.
    pub(in crate::game) left: [Left; 2],
}

/// Tiles that form a solid block share one outline. One-way tops
/// stay distinct even on consecutive rows.
fn outlines(shapes: impl Iterator<Item = (Layer, thrum_sim2d::Shape, bool)>) -> Vec<Thing> {
    use thrum_sim2d::Shape as Fixed;
    let side = |at: Num| at.float();
    let mut boxes: BTreeMap<_, Vec<[f32; 2]>> = BTreeMap::new();
    let mut things = Vec::new();
    for (layer, shape, one_way) in shapes {
        let does = if one_way { Does::OneWay } else { Does::Stands };
        let mut push = |at, turn, half, round| {
            things.push(Thing {
                who: None,
                layer,
                does,
                shapes: vec![Shape::Flat {
                    at,
                    turn,
                    half,
                    round,
                }],
                height: 0.0,
            });
        };
        match shape {
            Fixed::Box { minimum, maximum } => {
                let [low, high] = [minimum, maximum].map(|at| vec2(Num(at.x), Num(at.y)));
                let across = [low.x, high.x].map(|x| side(x).to_bits());
                let column = boxes.entry((does, layer, across)).or_default();
                column.push([side(low.y), side(high.y)]);
            }
            Fixed::Circle { centre, radius } => {
                let radius = side(Num(radius));
                let at = [side(Num(centre.x)), side(Num(centre.y))];
                push(at, 0.0, [radius; 2], radius);
            }
            Fixed::Capsule { start, end, radius } => {
                let radius = side(Num(radius));
                let [from, to] = [start, end].map(|at| [Num(at.x), Num(at.y)].map(side));
                let way = [to[0] - from[0], to[1] - from[1]];
                let long = way[0].hypot(way[1]) / 2.0;
                let at = std::array::from_fn(|axis| f32::midpoint(from[axis], to[axis]));
                // A segment has no width of its own, and still shows.
                let round = radius.max(0.01);
                push(at, way[1].atan2(way[0]), [long + round, round], round);
            }
        }
    }
    for ((does, layer, across), mut spans) in boxes {
        let across = across.map(f32::from_bits);
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut joined: Vec<[f32; 2]> = Vec::new();
        for [low, high] in spans {
            match joined.last_mut() {
                Some(last) if does == Does::Stands && low <= last[1] + 1.0e-3 => {
                    last[1] = last[1].max(high);
                }
                _ => joined.push([low, high]),
            }
        }
        things.extend(joined.into_iter().map(|[low, high]| Thing {
            who: None,
            layer,
            does,
            shapes: vec![Shape::Flat {
                at: [
                    f32::midpoint(across[0], across[1]),
                    f32::midpoint(low, high),
                ],
                turn: 0.0,
                half: [(across[1] - across[0]) / 2.0, (high - low) / 2.0],
                round: 0.0,
            }],
            height: 0.0,
        }));
    }
    things
}

fn metres(shape: Geometry, scale: f32) -> Shape {
    let [half, round] = match shape {
        Geometry::Circle(radius) => [[0.0; 2], [radius.float(); 2]],
        Geometry::Rect(half) => [half.f32(), [0.0; 2]],
        Geometry::Capsule(radius, half) => [[0.0, half.float()], [radius.float(); 2]],
        Geometry::Polygon(points, count) => {
            let points = points.iter().take(usize::from(count));
            return Shape::Corners(points.map(|at| at.f32().map(|axis| axis * scale)).collect());
        }
    };
    let round = round.map(|side| side * scale.abs());
    Shape::Flat {
        at: [0.0; 2],
        turn: 0.0,
        half: std::array::from_fn(|axis| half[axis] * scale.abs() + round[axis]),
        round: round[0],
    }
}

fn turned([x, y]: [f32; 2], by: f32) -> [f32; 2] {
    let (sin, cos) = by.sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

impl Shape {
    /// The shape about this place, turned by so much.
    fn placed(self, to: [f32; 2], by: f32) -> Self {
        match self {
            Self::Flat { half, round, .. } => Self::Flat {
                at: to,
                turn: by,
                half,
                round,
            },
            Self::Corners(corners) => Self::Corners(
                corners
                    .into_iter()
                    .map(|corner| {
                        let [x, y] = turned(corner, by);
                        [x + to[0], y + to[1]]
                    })
                    .collect(),
            ),
            Self::Deep(_) => self,
        }
    }

    /// Its middle, and its size along its own axes in words that a tool reads.
    fn told(&self) -> (Place, Value) {
        let twice = |side: f32| number(side * 2.0);
        match self {
            &Self::Flat {
                at, half, round, ..
            } => {
                let round_all = round > 0.0;
                let size = if !round_all {
                    json!({"rect": half.map(twice)})
                } else if half[0].max(half[1]) - round < 1.0e-4 {
                    json!({"circle": twice(round / 2.0)})
                } else {
                    json!({"capsule": [twice(round / 2.0), twice(half[1])]})
                };
                (at.into(), size)
            }
            Self::Corners(corners) => {
                let count = f32::from(u8::try_from(corners.len().max(1)).unwrap_or(u8::MAX));
                let sum = |axis: usize| corners.iter().map(|at| at[axis]).sum::<f32>() / count;
                let size = json!({"polygon": corners.len()});
                ([sum(0), sum(1)].into(), size)
            }
            Self::Deep(shape) => {
                let length = |edge: thrum_sim3d::Vector3| twice(Num(edge.length()).float());
                let (middle, half) = shape.boxed();
                let size = match shape {
                    thrum_sim3d::Shape::Sphere { radius, .. } => {
                        json!({"sphere": twice(Num(*radius).float() / 2.0)})
                    }
                    thrum_sim3d::Shape::Capsule { ends, radius } => {
                        let radius = Num(*radius).float();
                        let along = Num((ends[1] - ends[0]).length()).float();
                        json!({"capsule": [twice(radius / 2.0), twice(along / 2.0 + radius)]})
                    }
                    thrum_sim3d::Shape::Cuboid { half_edges, .. } => {
                        json!({"cuboid": half_edges.map(length)})
                    }
                    thrum_sim3d::Shape::Hull { .. } => json!({"hull_within": half.map(length)}),
                    thrum_sim3d::Shape::Triangle { .. } => json!("triangle"),
                };
                (crate::space3d::from_point(middle).into(), size)
            }
        }
    }
}

impl TestGame {
    /// Keep what the next picture's frame functions mark, for a tool.
    pub(in crate::game) fn listen_to_picture(&self) -> Option<Listens> {
        let link = self.session.link()?;
        Some(link.seen.listen_to_picture())
    }

    /// Everything that is solid in a picture of this page.
    pub(in crate::game) fn dev_solid(&self, page: &PublicationPage, showing: Showing<'_>) -> Solid {
        let mut solid = Solid {
            layers: self.session.world().authority().layers.clone(),
            ..Solid::default()
        };
        if let Some(link) = self.session.link() {
            solid.left = link.seen.left(page.id().tick);
        }
        let world = self.session.world().read();
        let tree = &self.session.world().state().hierarchy.tree;
        let deep = self.is_3d();
        for (who, handle) in lives(&world) {
            if tree.is_disabled(who) {
                continue;
            }
            // Only what the page has stands anywhere in this picture.
            if let Ok(collider) = self.get::<Collider2d>(who) {
                let body = self.get::<Body2d>(who).ok();
                let (to, shift, turn, scale, height) =
                    if let Some(stood) = showing.place::<Transform2d>(handle, who) {
                        let (pose, scale) = (stood.pose, stood.scale[0]);
                        let offset = collider.offset_now().f32().map(|axis| axis * scale);
                        let shift = turned(offset, pose.turn);
                        (pose.position, shift, pose.turn, scale, 0.0)
                    } else if let Some(stood) = showing.place::<Transform3d>(handle, who) {
                        let [x, y, z] = stood.pose.position;
                        let shift = collider.shift_on(transform(stood)).f32();
                        ([x, z], shift, 0.0, stood.scale[0], y)
                    } else {
                        continue;
                    };
                let to = [to[0] + shift[0], to[1] + shift[1]];
                // Only the physics turn a shape. For `Space2d` a box stands square however its entity is
                // turned.
                let turn = body.map_or(0.0, |_| turn);
                solid.things.push(Thing {
                    who: Some(who),
                    layer: collider.layer_now(),
                    does: body.map_or(Does::Rules, |body| {
                        moves(body.is_dynamic(), body.is_kinematic(), body.asleep())
                    }),
                    shapes: vec![metres(collider.geometry(), scale).placed(to, turn)],
                    height,
                });
            }
            if deep && let Ok(collider) = self.get::<Collider3d>(who) {
                let Some(stood) = showing.place::<Transform3d>(handle, who) else {
                    continue;
                };
                let pose = transform(stood);
                let body = self.get::<Body3d>(who).ok();
                let does = if collider.is_sensor() {
                    Does::Sensor
                } else {
                    body.map_or(Does::Rules, |body| {
                        moves(body.is_dynamic(), body.is_kinematic(), body.asleep())
                    })
                };
                let parts = collider.parts().iter();
                solid.things.push(Thing {
                    who: Some(who),
                    layer: collider.layer(),
                    does,
                    shapes: parts.map(|part| Shape::Deep(part.placed(pose))).collect(),
                    height: 0.0,
                });
            }
        }
        solid.things.sort_by_key(|thing| thing.who);
        solid.level = outlines(self.level2d().solid_shapes());
        for thing in solid.things.iter().chain(&solid.level) {
            *solid.kinds.entry((thing.does, thing.layer)).or_default() += 1;
        }
        if deep {
            let level = self.level3d();
            for piece in 0..level.pieces().0.pieces().len() {
                let kind = (Does::Stands, level.layer_of(piece));
                *solid.kinds.entry(kind).or_default() += 1;
            }
        }
        solid
    }

    /// The same in words, for whoever asked for the picture, whose middle this is. `pixel` says where the
    /// picture has a place.
    pub(in crate::game) fn dev_solid_told(
        &self,
        solid: &Solid,
        middle: [f32; 2],
        pixel: impl Fn(Place, f32) -> Option<[f32; 2]>,
    ) -> Value {
        let names = self.dev_names(&self.session.world().read());
        let whole = |at: [f32; 2]| at.map(f32::round);
        let mut near: Vec<_> = solid
            .things
            .iter()
            .filter_map(|thing| {
                let first = thing.shapes.first()?;
                let (at, _) = first.told();
                Some((pixel(at, thing.height)?, thing))
            })
            .collect();
        let in_sight = near.len();
        // Those nearest the middle, which is where somebody who asks has turned the picture.
        let away = |at: [f32; 2]| (at[0] - middle[0]).hypot(at[1] - middle[1]);
        near.sort_by(|a, b| away(a.0).total_cmp(&away(b.0)));
        near.truncate(NAMED);
        let rows = near.into_iter().map(|(at, thing)| {
            let shapes: Vec<_> = thing.shapes.iter().map(|shape| shape.told().1).collect();
            row([
                ("entity", json!(thing.who.map(Resting::id))),
                ("name", json!(thing.who.and_then(|who| names.get(&who)))),
                ("layer", thing.layer.word(&solid.layers).into()),
                ("does", thing.does.words().into()),
                (
                    "shape",
                    if let [one] = shapes.as_slice() {
                        one.clone()
                    } else {
                        shapes.into()
                    },
                ),
                ("pixel", json!(whole(at))),
            ])
        });
        let rows: Vec<_> = rows.collect();
        let kinds = solid.kinds.iter().map(|((does, layer), count)| {
            json!({
                "layer": layer.word(&solid.layers),
                "does": does.words(),
                "colour": does.colour_name(),
                "count": count,
            })
        });
        let [of_tick, of_picture] = &solid.left;
        let marks = of_tick.sketches.iter().chain(&of_picture.sketches);
        let mut told = json!({
            "layers": kinds.collect::<Vec<_>>(),
            "colliders": solid.things.len(),
            "colliders_in_sight": in_sight,
            "in_sight": rows,
            "asked": self.asked_told(&of_tick.asked, &names, &solid.layers),
            "asked_in_the_tick": of_tick.asked.len() + of_tick.more[0],
            "marks": marks.take(NAMED).map(marked).collect::<Vec<_>>(),
        });
        let missed = of_tick.more[1] + of_picture.more[1];
        if missed > 0 {
            told["marks_left_out"] = missed.into();
        }
        told
    }

    /// The questions of a tick: one row for each line of the game that asked, with what its first one met.
    fn asked_told(
        &self,
        asked: &[(From, Asked)],
        names: &HashMap<Entity, String>,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<Value> {
        let mut rows: Vec<(&From, &Asked, usize, usize)> = Vec::new();
        for (from, asked) in asked {
            let met = usize::from(asked.count > 0);
            let known = rows.iter_mut().find(|(other, first, ..)| {
                (other.name, other.line(), first.call) == (from.name, from.line(), asked.call)
            });
            if let Some((_, first, times, hits)) = known {
                *times += 1;
                *hits += met;
                // One that met something says more.
                if first.count == 0 && met > 0 {
                    *first = asked;
                }
            } else {
                rows.push((from, asked, 1, met));
            }
        }
        let rows = rows.into_iter().take(NAMED);
        rows.map(|(from, asked, times, hits)| {
            let met = asked.met.iter().map(|met| {
                let entity = met.entity;
                let layer = met
                    .layer
                    .or_else(|| self.layer_of(entity?).map(Layer::label_key));
                row([
                    ("entity", json!(entity.map(Resting::id))),
                    ("name", json!(entity.and_then(|who| names.get(&who)))),
                    ("layer", json!(layer.map(|key| layers.word(key)))),
                    ("at", numbers(met.at)),
                ])
            });
            let mut met: Vec<_> = met.collect();
            met.dedup();
            let mut row = row([
                (
                    "rule",
                    crate::names::presented(from.name).into_owned().into(),
                ),
                ("line", json!(from.line())),
                ("call", asked.call.into()),
                ("from", numbers(asked.from)),
                ("to", json!(asked.to.map(numbers))),
                ("met", met.into()),
                ("times", times.into()),
                ("times_met", hits.into()),
            ]);
            match asked.reach {
                Reach::Thin => {}
                Reach::Ball(radius) => row["radius"] = number(radius).into(),
                Reach::Box(half) => row["size"] = json!(half.map(|side| number(side * 2.0))),
            }
            row
        })
        .collect()
    }

    fn layer_of(&self, who: Entity) -> Option<Layer> {
        let flat = self.get::<Collider2d>(who).ok();
        let deep = || self.get::<Collider3d>(who).ok();
        flat.map(Collider2d::layer_now)
            .or_else(|| deep().map(|collider| collider.layer()))
    }
}

const fn moves(dynamic: bool, kinematic: bool, asleep: bool) -> Does {
    match (dynamic, kinematic, asleep) {
        (true, _, true) => Does::Asleep,
        (true, ..) => Does::Body,
        (_, true, _) => Does::Rules,
        _ => Does::Stands,
    }
}

/// Where a picture has an entity, as rules write it, for the shapes that are worked out from it.
fn transform(stood: Stood<Transform3d>) -> Transform3d {
    let [x, y, z] = stood.pose.position.map(Num::from);
    Transform3d {
        position: vec3(x, y, z),
        rotation: stood.pose.rotation,
        scale: Num::from(stood.scale[0]),
    }
}

/// Millimetres are as near as anybody reads.
fn number(value: f32) -> f64 {
    (f64::from(value) * 1000.0).round() / 1000.0
}

fn numbers(at: Place) -> Value {
    match at.0 {
        Spot::Flat(at) => json!(at.map(number)),
        Spot::Deep(at) => json!(at.map(number)),
    }
}

/// A row without what nobody knows.
fn row<const N: usize>(fields: [(&'static str, Value); N]) -> Value {
    let known = fields.into_iter().filter(|(_, value)| !value.is_null());
    Value::Object(
        known
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

fn marked((from, sketch): &(From, Sketch)) -> Value {
    let mut told = row([
        ("name", sketch.name.as_str().into()),
        (
            "rule",
            crate::names::presented(from.name).into_owned().into(),
        ),
        ("line", json!(from.line())),
        ("at", numbers(sketch.at)),
    ]);
    match sketch.form {
        Form::Point => {}
        Form::Line(to) => told["to"] = numbers(to),
        Form::Ball(radius) => told["radius"] = number(radius).into(),
        Form::Area(size) => told["size"] = numbers(size),
    }
    told
}

#[cfg(test)]
mod tests;
