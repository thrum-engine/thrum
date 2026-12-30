//! What is solid, drawn over one picture: outlines in the scene of a 3D game, plates over the picture of a 2D
//! one, and in both the names of the layers and a key to the colours.
mod nearest;
use nearest::vector;

use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    f32::consts::TAU,
    hash::{Hash as _, Hasher as _},
};

use glam::Vec3;
use thrum_nav_overlay::OverlayMark;
use thrum_sim3d::{FixedPrimitive, Vector3};

use crate::{
    Camera2d, Layer, Num, TestGame,
    dev::seen::{Asked, MOST, Reach, Sketch},
    frame::camera3d::View,
    game::dev::solid::{Does, MARKED, MET, MISSED, Shape, Solid, Thing},
    sketch::{Form, Place, Spot},
};

/// The most shapes that are painted over a 2D picture.
const PAINTED: usize = 5000;
/// The most lines that a 3D level gives, those nearest the middle of the picture.
const LEVEL_LINES: usize = 24_000;
/// How far about the middle of the picture a 3D level is shown, at least and at most.
const LEVEL_REACH: [f32; 2] = [30.0, 90.0];
/// The ground of a terrain is so many cells of lines, and is shown nearer.
const GROUND_REACH: f32 = 14.0;
/// More questions than this are drawn fainter, so that what they are asked about still shows.
const MANY: usize = 40;
/// Half the width of a line of a body, of the level and of a question.
const BODY: f32 = 2.4;
const LEVEL: f32 = 1.6;
const QUESTION: f32 = 2.0;

/// How a picture shows the world.
#[derive(Clone, Copy)]
pub(super) enum Through {
    Flat {
        centre: [f32; 2],
        /// Pixels for each unit.
        density: f32,
        extent: [f32; 2],
    },
    Deep {
        view: View,
        extent: [f32; 2],
    },
    Nothing,
}

impl Through {
    #[expect(clippy::cast_precision_loss, reason = "surface dimensions fit a float")]
    pub(super) fn of(game: &TestGame, extent: [u32; 2]) -> Self {
        let extent = extent.map(|side| side as f32);
        if game.is_3d() {
            let view = game.screens.active().primary().view3d;
            return view.map_or(Self::Nothing, |view| Self::Deep { view, extent });
        }
        let camera = game
            .screens
            .active()
            .primary()
            .value::<Camera2d>()
            .unwrap_or_default();
        Self::Flat {
            centre: camera.shown(),
            density: camera.bounds(extent).0,
            extent,
        }
    }

    const fn extent(self) -> [f32; 2] {
        match self {
            Self::Flat { extent, .. } | Self::Deep { extent, .. } => extent,
            Self::Nothing => [0.0; 2],
        }
    }

    pub(super) fn middle(self) -> [f32; 2] {
        self.extent().map(|side| side / 2.0)
    }

    fn pixel(self, at: Place, height: f32) -> Option<[f32; 2]> {
        match self {
            Self::Flat {
                centre,
                density,
                extent,
            } => {
                let at = match at.0 {
                    Spot::Flat(at) | Spot::Deep([at @ .., _]) => at,
                };
                Some([
                    (at[0] - centre[0]).mul_add(density, extent[0] / 2.0),
                    (centre[1] - at[1]).mul_add(density, extent[1] / 2.0),
                ])
            }
            Self::Deep { view, extent } => view.pixel(raised(at, height).into(), extent),
            Self::Nothing => None,
        }
    }

    /// Where the picture has a place, if it does.
    pub(super) fn pixel_in_sight(self, at: Place, height: f32) -> Option<[f32; 2]> {
        let extent = self.extent();
        let at = self.pixel(at, height)?;
        let inside = (0..2).all(|axis| (0.0..extent[axis]).contains(&at[axis]));
        inside.then_some(at)
    }
}

/// A place in a 3D world. One of the plane lies on the ground, so high.
fn raised(at: Place, height: f32) -> Vec3 {
    match at.0 {
        Spot::Flat([x, z]) => Vec3::new(x, height, z),
        Spot::Deep(at) => at.into(),
    }
}

/// A box with round corners that is painted over a picture, in its pixels.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    not(thrum_ui),
    expect(dead_code, reason = "the UI alone paints this measured stroke")
)]
pub(in crate::game::play::hosted) struct Stroke {
    pub(in crate::game::play::hosted) middle: [f32; 2],
    pub(in crate::game::play::hosted) size: [f32; 2],
    pub(in crate::game::play::hosted) round: f32,
    pub(in crate::game::play::hosted) turned: f32,
    pub(in crate::game::play::hosted) fill: [f32; 4],
    pub(in crate::game::play::hosted) edge: [f32; 4],
}

/// What the interface paints over one picture of what is solid.
#[derive(Default)]
pub(in crate::game::play::hosted) struct Shown {
    pub(in crate::game::play::hosted) strokes: Vec<Stroke>,
    /// The names of layers and marks, those that matter most first. One that has no room is left out.
    pub(in crate::game::play::hosted) names: Vec<([f32; 2], String, [f32; 3])>,
    /// What each colour says.
    pub(in crate::game::play::hosted) key: Vec<(String, [f32; 3])>,
    /// How many shapes, and how many edges of a 3D level, there was no room for.
    left_out: [usize; 2],
    /// The lines of a 3D level as they were last worked out, and what they were worked out for.
    level: Option<(u64, LevelLines)>,
}

#[derive(Default)]
struct LevelLines {
    marks: Vec<OverlayMark>,
    /// The place of each piece that is nearest the middle of the picture.
    names: Vec<(Layer, Vec3)>,
    /// How many more lines the level has there.
    left_out: usize,
}

fn paint([red, green, blue]: [f32; 3], alpha: f32) -> [f32; 4] {
    [red, green, blue, alpha]
}

impl Shown {
    pub(super) fn clear(&mut self) {
        if !self.key.is_empty() {
            *self = Self::default();
        }
    }

    /// Show this. In a 3D game the lines are marks in the scene.
    pub(super) fn show(
        &mut self,
        game: &TestGame,
        solid: &Solid,
        through: Through,
        marks: Option<&mut Vec<OverlayMark>>,
    ) {
        self.strokes.clear();
        self.names.clear();
        self.left_out = [0; 2];
        let mut names = Names::new(solid, through);
        for thing in solid.things.iter().chain(&solid.level) {
            names.thing(thing);
        }
        if let (Some(marks), Through::Deep { view, extent }) = (marks, through) {
            let things = solid.things.iter().chain(&solid.level);
            let shapes = outlines(things, view, extent, marks);
            let level = self.level_of(game, view);
            let left_out = [shapes, level.left_out];
            marks.extend(&level.marks);
            for &(layer, at) in &level.names {
                names.add(at.to_array().into(), 0.0, Does::Stands, layer);
            }
            questions(solid, marks);
            self.left_out = left_out;
        } else {
            self.plates(solid, through);
        }
        self.names = names.chosen(&solid.layers);
        self.name_sketches(solid, through);
        self.key = key(solid, self.left_out);
    }

    /// Say in words too how many there was no room for.
    pub(super) fn tell_left_out(&self, told: &mut serde_json::Value) {
        let names = ["shapes_left_out", "level_edges_left_out"];
        for (name, count) in names.into_iter().zip(self.left_out) {
            if count > 0 {
                told[name] = count.into();
            }
        }
    }

    fn name_sketches(&mut self, solid: &Solid, through: Through) {
        let sketches = solid.left.iter().flat_map(|left| &left.sketches);
        let own = sketches.filter_map(|(_, Sketch { at, form, name })| {
            let middle = match form {
                Form::Line(to) => between(*at, *to),
                _ => *at,
            };
            let pixel = through.pixel_in_sight(middle, 0.0)?;
            Some((pixel, name.clone(), MARKED))
        });
        // The game's own say most, because somebody asked for them by name.
        let own: Vec<_> = own.collect();
        self.names.splice(..0, own);
    }

    /// The shapes of a 2D game as plates, the level under what moves on it.
    fn plates(&mut self, solid: &Solid, through: Through) {
        let Through::Flat {
            density, extent, ..
        } = through
        else {
            return;
        };
        let mut brush = Brush {
            strokes: &mut self.strokes,
            through,
            density,
            extent,
            most: PAINTED,
            left_out: 0,
        };
        for thing in solid.level.iter().chain(&solid.things) {
            let colour = thing.does.colour();
            for shape in &thing.shapes {
                let before = brush.left_out;
                brush.shape(shape, colour);
                // One with several sides is still one.
                brush.left_out = brush.left_out.min(before + 1);
            }
        }
        // Few of these are kept, and a tick that asks about a crowd is what somebody looks at.
        brush.most = usize::MAX;
        let [of_tick, _] = &solid.left;
        let many = of_tick.asked.len() > MANY;
        for (_, asked) in &of_tick.asked {
            brush.question(asked, many);
        }
        for (_, sketch) in solid.left.iter().flat_map(|left| &left.sketches) {
            brush.sketch(sketch);
        }
        self.left_out = [brush.left_out, 0];
    }

    /// The lines of the 3D level about the middle of the picture. They are kept while it looks about the same
    /// place, because the triangles of a model are many.
    fn level_of(&mut self, game: &TestGame, view: View) -> &LevelLines {
        let level = game.level3d();
        let eye = Vec3::from(view.eye);
        let ahead = Vec3::from(view.forward());
        let far = eye + ahead * LEVEL_REACH[1];
        let [from, to] = [eye, far].map(|at| crate::vec3(at.x, at.y, at.z));
        // An eye outside the world has nothing ahead.
        let share = level.clear_way(from, to, Num::ZERO).float();
        let away = if share < 1.0 {
            share * LEVEL_REACH[1]
        } else {
            15.0
        };
        // It is worked out again after each few metres and no sooner.
        let step = 4.0;
        let focus = ((eye + ahead * away) / step).round() * step;
        let reach = ((away / step).ceil() * step).clamp(LEVEL_REACH[0], LEVEL_REACH[1]);
        let mut key = DefaultHasher::new();
        focus.to_array().map(f32::to_bits).hash(&mut key);
        reach.to_bits().hash(&mut key);
        level.serial().hash(&mut key);
        let key = key.finish();
        if self.level.as_ref().is_none_or(|(known, _)| *known != key) {
            self.level = Some((key, LevelLines::about(&level, focus, reach)));
        }
        let (_, lines) = self.level.get_or_insert_default();
        lines
    }
}

/// Where the way of a question ends that it had to go, and where the rest of it begins. A ray ends at the first
/// thing that it met.
fn parts(asked: &Asked, to: Place) -> (Place, Option<Place>) {
    let first = asked.met.first().map(|met| met.at);
    match first.filter(|_| asked.reach == Reach::Thin && asked.call == "ray") {
        Some(met) => (met, Some(met)),
        None => (to, None),
    }
}

fn between(from: Place, to: Place) -> Place {
    let [from, to] = [from, to].map(|at| match at.0 {
        Spot::Flat([x, y]) => [x, y, 0.0],
        Spot::Deep(at) => at,
    });
    let middle: [f32; 3] = std::array::from_fn(|axis| f32::midpoint(from[axis], to[axis]));
    middle.into()
}

fn key(solid: &Solid, [shapes, edges]: [usize; 2]) -> Vec<(String, [f32; 3])> {
    let mut rows: BTreeMap<Does, Vec<String>> = BTreeMap::new();
    for ((does, layer), count) in &solid.kinds {
        let row = rows.entry(*does).or_default();
        row.push(format!("{} ({count})", layer.word(&solid.layers)));
    }
    let mut key: Vec<_> = rows
        .into_iter()
        .map(|(does, layers)| {
            (
                format!("{}: {}", does.words(), layers.join(", ")),
                does.colour(),
            )
        })
        .collect();
    let [of_tick, of_picture] = &solid.left;
    let met = of_tick.asked.iter().filter(|(_, asked)| asked.count > 0);
    let met = met.count();
    let missed = of_tick.asked.len() - met;
    for (count, words, colour) in [
        (met, "asked, and met something", MET),
        (missed, "asked, and met nothing", MISSED),
    ] {
        if count > 0 {
            key.push((format!("{words} ({count})"), colour));
        }
    }
    let own: usize = solid.left.iter().map(|left| left.sketches.len()).sum();
    if own > 0 {
        key.push((format!("the game's own marks ({own})"), MARKED));
    }
    let rest = [
        (shapes, "shapes"),
        (edges, "edges of the level"),
        (of_tick.more[0], "questions"),
        (of_tick.more[1] + of_picture.more[1], "marks"),
    ];
    let rest = rest.into_iter().filter(|(count, _)| *count > 0);
    let rest: Vec<_> = rest
        .map(|(count, what)| format!("{count} more {what}"))
        .collect();
    if !rest.is_empty() {
        let words = format!("too many to draw: {}", rest.join(", "));
        key.push((words, Does::Stands.colour()));
    }
    if key.is_empty() {
        key.push(("nothing here is solid".to_owned(), Does::Stands.colour()));
    }
    key
}

/// Which layers are named where: those nearest the middle of the picture, and few of a kind that has many.
struct Names {
    through: Through,
    rows: Vec<(f32, [f32; 2], Does, Layer)>,
    few: bool,
}

impl Names {
    fn new(solid: &Solid, through: Through) -> Self {
        Self {
            through,
            rows: Vec::new(),
            few: solid.things.len() <= 24,
        }
    }

    fn thing(&mut self, thing: &Thing) {
        // Under it, so that the name covers little of the thing itself. The level is large enough.
        let still = matches!(thing.does, Does::Stands | Does::OneWay);
        let deep = matches!(self.through, Through::Deep { .. });
        let at = thing.shapes.iter().map(|shape| match shape {
            &Shape::Flat {
                at: [x, y], half, ..
            } if !still && !deep => [x, y - half[1]].into(),
            Shape::Flat { at, .. } => (*at).into(),
            Shape::Corners(corners) => corners.first().copied().unwrap_or_default().into(),
            Shape::Deep(shape) => {
                let (middle, half) = shape.boxed();
                let low: f32 = half.iter().map(|edge| vector(*edge).y.abs()).sum();
                (vector(middle) - Vec3::Y * low).to_array().into()
            }
        });
        if let Some(at) = at.into_iter().next() {
            self.add(at, thing.height, thing.does, thing.layer);
        }
    }

    fn add(&mut self, at: Place, height: f32, does: Does, layer: Layer) {
        if let Some(at) = self.through.pixel_in_sight(at, height) {
            let extent = self.through.extent();
            let away = (at[0] - extent[0] / 2.0).hypot(at[1] - extent[1] / 2.0);
            // What moves is asked about more than what it stands on.
            let still = matches!(does, Does::Stands | Does::OneWay);
            let away = if still { away * 2.0 } else { away };
            self.rows.push((away, at, does, layer));
        }
    }

    fn chosen(
        mut self,
        layers: &crate::ids::layer::LayerNames,
    ) -> Vec<([f32; 2], String, [f32; 3])> {
        const LEVEL: usize = 3;
        const CROWD: usize = 4;
        self.rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut given: BTreeMap<(Does, Layer), Vec<[f32; 2]>> = BTreeMap::new();
        let apart = self.through.extent()[0] / 5.0;
        let mut chosen = Vec::new();
        for (_, at, does, layer) in self.rows {
            // One that came to rest is still one of the bodies about it.
            let does = if does == Does::Asleep {
                Does::Body
            } else {
                does
            };
            let most = match does {
                Does::Stands | Does::OneWay => LEVEL,
                _ if self.few => usize::MAX,
                _ => CROWD,
            };
            let given = given.entry((does, layer)).or_default();
            // The same name twice in one place says nothing.
            let clear = |other: &[f32; 2]| (at[0] - other[0]).hypot(at[1] - other[1]) > apart;
            if given.len() < most && (most == usize::MAX || given.iter().all(clear)) {
                given.push(at);
                chosen.push((at, layer.word(layers), does.colour()));
            }
        }
        chosen
    }
}

/// Paints the shapes of a 2D world over its picture.
struct Brush<'a> {
    strokes: &'a mut Vec<Stroke>,
    through: Through,
    density: f32,
    extent: [f32; 2],
    /// The most that it paints, and how many more the picture has in sight.
    most: usize,
    left_out: usize,
}

impl Brush<'_> {
    fn push(&mut self, stroke: Stroke) {
        // Only what the picture has, whichever way it is turned.
        let reach = stroke.size[0].hypot(stroke.size[1]) / 2.0;
        let seen = (0..2).all(|axis| {
            let at = stroke.middle[axis];
            at + reach > 0.0 && at - reach < self.extent[axis]
        });
        if seen && self.strokes.len() < self.most {
            self.strokes.push(stroke);
        } else if seen {
            self.left_out += 1;
        }
    }

    fn boxed(&mut self, at: Place, half: [f32; 2], round: f32, turned: f32, look: ([f32; 3], f32)) {
        let Some(middle) = self.through.pixel(at, 0.0) else {
            return;
        };
        let (colour, fill) = look;
        self.push(Stroke {
            middle,
            // Something thinner than its own outline still shows.
            size: half.map(|half| (half * 2.0 * self.density).max(3.0)),
            round: round * self.density,
            turned,
            fill: paint(colour, fill),
            edge: paint(colour, 1.0),
        });
    }

    fn line(&mut self, from: Place, to: Place, width: f32, colour: [f32; 4]) {
        let ends = [from, to].map(|at| self.through.pixel(at, 0.0).unwrap_or_default());
        let Some([from, to]) = self.clipped(ends) else {
            return;
        };
        let way = [to[0] - from[0], to[1] - from[1]];
        self.push(Stroke {
            middle: std::array::from_fn(|axis| f32::midpoint(from[axis], to[axis])),
            size: [way[0].hypot(way[1]) + width, width],
            round: width / 2.0,
            turned: (-way[1]).atan2(way[0]),
            fill: colour,
            edge: [0.0; 4],
        });
    }

    /// The part of a line that the picture has, with a little about it.
    fn clipped(&self, [from, to]: [[f32; 2]; 2]) -> Option<[[f32; 2]; 2]> {
        const ABOUT: f32 = 8.0;
        let (mut enters, mut leaves) = (0.0_f32, 1.0_f32);
        for axis in 0..2 {
            let way = to[axis] - from[axis];
            let edges = [-ABOUT, self.extent[axis] + ABOUT].map(|edge| edge - from[axis]);
            if way.abs() < 1.0e-6 {
                if edges[0] > 0.0 || edges[1] < 0.0 {
                    return None;
                }
                continue;
            }
            let [a, b] = edges.map(|edge| edge / way);
            enters = enters.max(a.min(b));
            leaves = leaves.min(a.max(b));
        }
        let at = |share: f32| {
            std::array::from_fn(|axis| (to[axis] - from[axis]).mul_add(share, from[axis]))
        };
        (enters <= leaves).then(|| [at(enters), at(leaves)])
    }

    fn dot(&mut self, at: Place, colour: [f32; 3]) {
        let half = 4.5 / self.density.max(1.0e-6);
        self.boxed(at, [half; 2], half, 0.0, (colour, 1.0));
    }

    fn shape(&mut self, shape: &Shape, colour: [f32; 3]) {
        match shape {
            &Shape::Flat {
                at,
                turn,
                half,
                round,
            } => self.boxed(at.into(), half, round, turn, (colour, 0.16)),
            Shape::Corners(corners) => {
                let next = corners.iter().cycle().skip(1);
                for (from, to) in corners.iter().zip(next) {
                    self.line((*from).into(), (*to).into(), 3.0, paint(colour, 1.0));
                }
            }
            Shape::Deep(_) => {}
        }
    }

    fn question(&mut self, asked: &Asked, many: bool) {
        let colour = if asked.count > 0 { MET } else { MISSED };
        let alpha = if many { 0.35 } else { 0.9 };
        let first = asked.met.first().map(|met| met.at);
        if let Some(to) = asked.to {
            let (bright, faint) = parts(asked, to);
            self.line(asked.from, bright, 2.0, paint(colour, alpha));
            if let Some(from) = faint {
                self.line(from, to, 2.0, paint(colour, alpha * 0.3));
            }
        } else if let Some(met) = first.filter(|_| asked.count == 1) {
            self.line(asked.from, met, 1.5, paint(colour, alpha * 0.7));
        }
        let end = asked.to.unwrap_or(asked.from);
        let edge = |half: [f32; 2], round: f32, brush: &mut Self| {
            if let Some(middle) = brush.through.pixel(end, 0.0) {
                let size = half.map(|half| (half * 2.0 * brush.density).max(3.0));
                // What asks with its own shape where it stands is not painted over.
                let same =
                    |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < 2.5;
                let known =
                    |stroke: &Stroke| same(stroke.middle, middle) && same(stroke.size, size);
                if brush.strokes.iter().any(known) {
                    return;
                }
                brush.push(Stroke {
                    middle,
                    size,
                    round: round * brush.density,
                    turned: 0.0,
                    fill: [0.0; 4],
                    edge: paint(colour, alpha),
                });
            }
        };
        match asked.reach {
            Reach::Thin => {}
            Reach::Ball(radius) => edge([radius; 2], radius, self),
            Reach::Box(half) => edge(half, 0.0, self),
        }
        if !many || asked.to.is_some() {
            for met in &asked.met {
                self.dot(met.at, colour);
            }
        }
    }

    fn sketch(&mut self, sketch: &Sketch) {
        match sketch.form {
            Form::Point => self.dot(sketch.at, MARKED),
            Form::Line(to) => self.line(sketch.at, to, 3.0, paint(MARKED, 1.0)),
            Form::Ball(radius) => self.boxed(sketch.at, [radius; 2], radius, 0.0, (MARKED, 0.05)),
            Form::Area(size) => {
                let half = match size.0 {
                    Spot::Flat(size) | Spot::Deep([size @ .., _]) => size.map(|side| side / 2.0),
                };
                self.boxed(sketch.at, half, 0.0, 0.0, (MARKED, 0.05));
            }
        }
    }
}

/// Draws shapes in a 3D scene as lines of one colour.
struct Pen<'a> {
    marks: &'a mut Vec<OverlayMark>,
    colour: [f32; 4],
    half_px: f32,
}

impl Pen<'_> {
    fn line(&mut self, from: Vec3, to: Vec3) {
        self.marks.push(OverlayMark::Line {
            ends: [from.into(), to.into()],
            colour: self.colour,
            half_px: self.half_px,
        });
    }

    fn dot(&mut self, at: Vec3) {
        self.marks.push(OverlayMark::Dot {
            at: at.into(),
            colour: self.colour,
            half_px: self.half_px * 2.2,
        });
    }

    /// So much of a turn about a middle, from one arm to the other.
    fn arc(&mut self, middle: Vec3, [a, b]: [Vec3; 2], turn: f32) {
        const WHOLE: f32 = 20.0;
        let steps = (turn / TAU * WHOLE).round().max(1.0);
        let mut from = middle + a;
        let mut step = 1.0;
        while step <= steps {
            let (sin, cos) = (turn * step / steps).sin_cos();
            let to = middle + a * cos + b * sin;
            self.line(from, to);
            from = to;
            step += 1.0;
        }
    }

    fn ball(&mut self, at: Vec3, radius: f32) {
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * radius);
        for pair in [[x, y], [y, z], [z, x]] {
            self.arc(at, pair, TAU);
        }
    }

    fn cuboid(&mut self, at: Vec3, half: [Vec3; 3]) {
        for along in 0..3 {
            let [a, b] = [half[(along + 1) % 3], half[(along + 2) % 3]];
            for (left, up) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let edge = at + a * left + b * up;
                self.line(edge - half[along], edge + half[along]);
            }
        }
    }

    fn capsule(&mut self, [low, high]: [Vec3; 2], radius: f32) {
        let up = (high - low).normalize_or(Vec3::Y);
        let (a, b) = up.any_orthonormal_pair();
        let [a, b, up] = [a, b, up].map(|axis| axis * radius);
        for (end, out) in [(low, -up), (high, up)] {
            self.arc(end, [a, b], TAU);
            self.arc(end, [a, out], TAU / 2.0);
            self.arc(end, [b, out], TAU / 2.0);
        }
        for side in [a, b, -a, -b] {
            self.line(low + side, high + side);
        }
    }

    fn deep(&mut self, shape: thrum_sim3d::Shape) {
        use thrum_sim3d::Shape as Deep;
        match shape {
            Deep::Sphere { center, radius } => self.ball(vector(center), Num(radius).float()),
            Deep::Capsule { ends, radius } => self.capsule(ends.map(vector), Num(radius).float()),
            Deep::Cuboid { center, half_edges } => {
                self.cuboid(vector(center), half_edges.map(vector));
            }
            Deep::Hull { hull, center, axes } => {
                let corners: Vec<_> = hull
                    .corners()
                    .iter()
                    .map(|at| vector(center + axes[0] * at.x + axes[1] * at.y + axes[2] * at.z))
                    .collect();
                for face in hull.faces() {
                    let next = face.iter().cycle().skip(1);
                    for (from, to) in face.iter().zip(next) {
                        // Two faces share an edge, and each goes round it the other way.
                        if from < to {
                            self.line(corners[usize::from(*from)], corners[usize::from(*to)]);
                        }
                    }
                }
            }
            Deep::Triangle { corners } => {
                let [a, b, c] = corners.map(vector);
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    self.line(from, to);
                }
            }
        }
    }

    /// A shape of the plane, on the ground.
    fn flat(&mut self, shape: &Shape, height: f32) {
        let on = |[x, z]: [f32; 2]| Vec3::new(x, height, z);
        match shape {
            &Shape::Flat {
                at,
                turn,
                half,
                round,
            } => {
                let (sin, cos) = turn.sin_cos();
                let [across, up] = [Vec3::new(cos, 0.0, sin), Vec3::new(-sin, 0.0, cos)];
                let middle = on(at);
                let core = half.map(|half| (half - round).max(0.0));
                let sides = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
                let corner =
                    |(x, y): (f32, f32)| middle + across * (core[0] * x) + up * (core[1] * y);
                for (at, (x, y)) in sides.into_iter().enumerate() {
                    let next = sides[(at + 1) % 4];
                    let turns = x * y > 0.0;
                    let [a, b] = if turns {
                        [across * x, up * y]
                    } else {
                        [up * y, across * x]
                    };
                    if round > 0.0 {
                        self.arc(corner((x, y)), [a * round, b * round], TAU / 4.0);
                    }
                    let out = b * round;
                    self.line(corner((x, y)) + out, corner(next) + out);
                }
            }
            Shape::Corners(corners) => {
                let next = corners.iter().cycle().skip(1);
                for (from, to) in corners.iter().zip(next) {
                    self.line(on(*from), on(*to));
                }
            }
            Shape::Deep(shape) => self.deep(*shape),
        }
    }
}

/// The most lines that colliders give one picture, which is what four thousand balls take.
const OUTLINES: usize = 240_000;

/// Outline what the picture has in sight. Returns how many of those things there was no room for, which are
/// the farthest off.
fn outlines<'t>(
    things: impl Iterator<Item = &'t Thing>,
    view: View,
    extent: [f32; 2],
    marks: &mut Vec<OverlayMark>,
) -> usize {
    let first = marks.len();
    let mut left_out = 0;
    for thing in nearest::seen(things, view, extent) {
        if marks.len() - first < OUTLINES {
            outline(thing, marks);
        } else {
            left_out += 1;
        }
    }
    // What is nearest is drawn last, over the rest.
    marks[first..].reverse();
    left_out
}

fn outline(thing: &Thing, marks: &mut Vec<OverlayMark>) {
    let mut pen = Pen {
        marks,
        colour: paint(thing.does.colour(), 0.95),
        half_px: BODY,
    };
    for shape in &thing.shapes {
        pen.flat(shape, thing.height);
    }
}

/// What the last tick asked, and the game's own marks, in the scene.
fn questions(solid: &Solid, marks: &mut Vec<OverlayMark>) {
    let [of_tick, _] = &solid.left;
    let many = of_tick.asked.len() > MANY;
    let alpha = if many { 0.4 } else { 0.95 };
    for (_, asked) in of_tick.asked.iter().take(MOST) {
        let colour = if asked.count > 0 { MET } else { MISSED };
        let mut pen = Pen {
            marks,
            colour: paint(colour, alpha),
            half_px: QUESTION,
        };
        let from = raised(asked.from, 0.0);
        if let Some(to) = asked.to {
            let (bright, faint) = parts(asked, to);
            pen.line(from, raised(bright, 0.0));
            let to = raised(to, 0.0);
            if let Some(met) = faint {
                pen.colour[3] *= 0.4;
                pen.line(raised(met, 0.0), to);
                pen.colour[3] = alpha;
            }
            if let Reach::Ball(radius) = asked.reach
                && !many
            {
                pen.ball(to, radius);
            }
        } else {
            match asked.reach {
                Reach::Thin => {}
                Reach::Ball(radius) => {
                    pen.arc(from, [Vec3::X * radius, Vec3::Z * radius], TAU);
                }
                Reach::Box([x, z]) => {
                    pen.cuboid(from, [Vec3::X * x, Vec3::ZERO, Vec3::Z * z]);
                }
            }
        }
        for met in &asked.met {
            let at = raised(met.at, from.y);
            if asked.to.is_some() {
                pen.dot(at);
            } else {
                pen.line(from, at);
            }
        }
    }
    for (_, sketch) in solid.left.iter().flat_map(|left| &left.sketches) {
        let mut pen = Pen {
            marks,
            colour: paint(MARKED, 1.0),
            half_px: BODY,
        };
        let at = raised(sketch.at, 0.0);
        match sketch.form {
            Form::Point => pen.dot(at),
            Form::Line(to) => pen.line(at, raised(to, 0.0)),
            Form::Ball(radius) => pen.ball(at, radius),
            Form::Area(size) => {
                let [x, y, z] = (raised(size, 0.0) / 2.0).to_array();
                pen.cuboid(at, [Vec3::X * x, Vec3::Y * y, Vec3::Z * z]);
            }
        }
    }
}

impl LevelLines {
    /// The edges of the level within reach of a place: boxes whole, models where their surface turns a corner,
    /// and the ground in cells.
    fn about(level: &crate::Level3d<'_>, focus: Vec3, reach: f32) -> Self {
        let mut lines = Vec::new();
        let mut nearest: BTreeMap<usize, (f32, Vec3)> = BTreeMap::new();
        let mut edges: BTreeMap<[[u32; 3]; 2], Edge> = BTreeMap::new();
        let corner = |sign: f32| {
            let at = focus + Vec3::splat(reach) * sign;
            Vector3 {
                x: Num::from(at.x).0,
                y: Num::from(at.y).0,
                z: Num::from(at.z).0,
            }
        };
        let (index, _) = level.pieces();
        index.visit_primitives(corner(-1.0), corner(1.0), u64::MAX, |id, primitive| {
            let mut near = |at: Vec3| {
                let away = at.distance_squared(focus);
                let known = nearest.entry(id.piece).or_insert((away, at));
                if away < known.0 {
                    *known = (away, at);
                }
                away
            };
            match primitive {
                FixedPrimitive::Box { center, half_edges } => {
                    let at = vector(center);
                    near(at);
                    pen(&mut lines).cuboid(at, half_edges.map(vector));
                }
                FixedPrimitive::TerrainCell(corners) => {
                    let [a, b, _, d] = corners.map(vector);
                    if near(a) < GROUND_REACH * GROUND_REACH {
                        let mut pen = pen(&mut lines);
                        pen.line(a, b);
                        pen.line(a, d);
                    }
                }
                FixedPrimitive::Triangle(corners) => {
                    let corners = corners.map(vector);
                    let [a, b, c] = corners;
                    near((a + b + c) / 3.0);
                    let normal = (b - a).cross(c - a).normalize_or_zero();
                    for (from, to) in [(a, b), (b, c), (c, a)] {
                        let mut ends = [from, to].map(|at| at.to_array().map(f32::to_bits));
                        ends.sort_unstable();
                        let edge = edges.entry(ends).or_insert(Edge {
                            ends: [from, to],
                            normal,
                            turns: true,
                        });
                        // The first of the two leaves it to the second to say whether they lie flat.
                        if edge.normal != normal {
                            edge.turns = edge.normal.dot(normal) < 0.985;
                        } else if edge.ends != [from, to] {
                            edge.turns = false;
                        }
                    }
                }
            }
        });
        let mut pen = pen(&mut lines);
        for edge in edges.values().filter(|edge| edge.turns) {
            pen.line(edge.ends[0], edge.ends[1]);
        }
        let left_out = lines.len().saturating_sub(LEVEL_LINES);
        if left_out > 0 {
            let away = |mark: &OverlayMark| match mark {
                OverlayMark::Line { ends, .. } => ends
                    .map(|at| Vec3::from(at).distance_squared(focus))
                    .into_iter()
                    .fold(f32::MAX, f32::min),
                OverlayMark::Dot { .. } => f32::MAX,
            };
            lines.select_nth_unstable_by(LEVEL_LINES, |a, b| away(a).total_cmp(&away(b)));
            lines.truncate(LEVEL_LINES);
        }
        let names = nearest.into_iter();
        let names = names.map(|(piece, (_, at))| (level.layer_of(piece), at));
        Self {
            marks: lines,
            names: names.collect(),
            left_out,
        }
    }
}

/// An edge of a level's model.
struct Edge {
    ends: [Vec3; 2],
    normal: Vec3,
    /// Only one side has it, or the surface turns here.
    turns: bool,
}

const fn pen(marks: &mut Vec<OverlayMark>) -> Pen<'_> {
    let [red, green, blue] = Does::Stands.colour();
    Pen {
        marks,
        colour: [red, green, blue, 0.7],
        half_px: LEVEL,
    }
}
