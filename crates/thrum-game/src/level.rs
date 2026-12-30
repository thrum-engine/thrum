use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};

use smallvec::SmallVec;
use thrum_core::noted::{self, Work};
use thrum_sim2d::Shape;

use crate::{
    Collider2d, Data, Error, Layer, Layers, Move2d, Num, Rect, Result, SolidLayer, Swept, Vec2,
    data::DataWriter,
    ids::location::{Made, Origin},
    space::material::Feel,
    space::{
        BodyPath, Geometry,
        fixed::{Builder, Collision, TileSpan, max, min},
        looked::Looked,
        planar,
        query::FixedView,
        requests::Refuse,
    },
    vec2,
};

pub(crate) mod identity;
mod image;
pub(crate) mod layout;
pub(crate) mod placement;
pub(crate) mod tilemap;
pub(crate) mod tiles;

use identity::LevelPiece;
use layout::TileLayout;
use placement::{Placed, PlacementOrder};
use tilemap::{Cell, Mark, Tilemap};

type Tilemaps = BTreeMap<u128, Tilemap>;

/// What a piece is to a body follows the piece, where it is not what every piece is. It is a bit of
/// the byte that says whether a sheet follows.
const FEEL: u8 = 2;

#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::level::SolidPiece", "level")]
enum SolidPiece {
    Map(u128, Vec2),
    Rect(Rect, Layer),
    Segment(Vec2, Vec2, Layer),
}

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    id: LevelPiece,
    solid: SolidPiece,
    sheet: Option<Arc<str>>,
    made: Origin,
    feel: Feel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Recipe {
    next: u64,
    pieces: Vec<Piece>,
}

impl Recipe {
    /// The line that added a piece.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn made(&self, id: LevelPiece) -> Origin {
        let piece = self.pieces.iter().find(|piece| piece.id == id);
        piece.map_or_else(Origin::default, |piece| piece.made.clone())
    }

    /// Every piece, with the line that added it.
    #[cfg(feature = "dev")]
    pub(crate) fn made_by(&self) -> impl Iterator<Item = (u64, &Origin)> {
        self.pieces.iter().map(|piece| (piece.id.0, &piece.made))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn give_makers(&mut self, makers: &std::collections::HashMap<u64, Origin>) {
        for piece in &mut self.pieces {
            if let Some(origin) = makers.get(&piece.id.0) {
                piece.made.clone_from(origin);
            }
        }
    }

    #[cfg(feature = "dev")]
    pub(crate) fn trace_pieces(&self, layers: &crate::ids::layer::LayerNames) -> serde_json::Value {
        self.pieces
            .iter()
            .map(|p| {
                (
                    p.id.0.to_string(),
                    serde_json::json!({"solid":p.solid.dev_read_in(layers),"sheet":p.sheet.as_deref(),"feel":p.feel.dev_read()}),
                )
            })
            .collect()
    }
    #[cfg(any(
        all(test, feature = "multiplayer"),
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(crate) fn drawn_layers<'a>(
        &'a self,
        tiles: &'a TileLayout,
    ) -> impl Iterator<Item = (LevelPiece, DrawnLayer<'a>)> {
        self.pieces.iter().filter_map(|piece| {
            let SolidPiece::Map(map, origin) = piece.solid else {
                return None;
            };
            let sheet = piece.sheet.as_deref().unwrap_or(&tiles.sheet);
            Some((piece.id, DrawnLayer { map, origin, sheet }))
        })
    }
}

#[cfg(any(
    all(test, feature = "multiplayer"),
    all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
pub(crate) struct DrawnLayer<'a> {
    pub(crate) map: u128,
    pub(crate) origin: Vec2,
    pub(crate) sheet: &'a str,
}

#[cfg(any(
    all(test, feature = "multiplayer"),
    all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
impl DrawnLayer<'_> {
    pub(crate) fn visit(
        &self,
        tiles: &TileLayout,
        maps: &Tilemaps,
        mut cell: impl FnMut(&str, &str, Vec2, Num, bool),
    ) {
        let map = &maps[&self.map];
        let mut previous = None;
        for (row, y) in map.rows().zip(0_u32..) {
            let above = previous.replace(row).map(str::chars);
            Self::visit_row(tiles, row, above, |x, tile, top| {
                let at = self.origin + map.centre((x, y)) * tiles.size;
                let name = tile.rsplit('/').next().unwrap_or(tile);
                cell(self.sheet, name, at, tiles.size, top);
            });
        }
    }

    fn visit_row(
        tiles: &TileLayout,
        row: &str,
        above: Option<impl Iterator<Item = char>>,
        mut draw: impl FnMut(u32, &str, bool),
    ) {
        // Both rows advance in Unicode scalar columns. Stop the upper
        // row at the last drawn cell, even on a wide, sparse map.
        let mut above = above.map(|chars| chars.zip(0_u32..));
        for (glyph, x) in row.chars().zip(0_u32..) {
            let Some(tile) = tiles.drawn(glyph) else {
                continue;
            };
            let over = above.as_mut().and_then(|row| {
                let glyph = row.find(|&(_, at)| at == x).map_or(' ', |(glyph, _)| glyph);
                tiles.drawn(glyph)
            });
            draw(x, tile, over != Some(tile));
        }
    }
}

impl Recipe {
    #[cfg(feature = "multiplayer")]
    pub(crate) fn same_recipe(&self, other: &Self) -> bool {
        self.next == other.next
            && self.pieces.len() == other.pieces.len()
            && self.pieces.iter().zip(&other.pieces).all(|(left, right)| {
                left.id == right.id
                    && left.sheet == right.sheet
                    && left.solid.same_encoding(&right.solid)
                    && left.feel.same_encoding(&right.feel)
            })
    }

    pub(crate) fn encode(&self, writer: &mut DataWriter<'_, '_>) {
        self.next.write(writer);
        (self.pieces.len() as u64).write(writer);
        for piece in &self.pieces {
            piece.id.write(writer);
            piece.solid.write(writer);
            let (sheet, felt) = (piece.sheet.is_some(), !piece.feel.is_plain());
            (u8::from(sheet) | (u8::from(felt) * FEEL)).write(writer);
            if let Some(sheet) = &piece.sheet {
                (sheet.len() as u64).write(writer);
                writer.digest.bytes(sheet.as_bytes());
            }
            if felt {
                piece.feel.write(writer);
            }
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.pieces.len()
    }

    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn describe_pieces(&self) -> Vec<String> {
        self.pieces
            .iter()
            .map(|piece| format!("{:?}", piece.id))
            .collect()
    }

    pub(crate) fn identity_count(&self) -> u64 {
        self.next
    }

    pub(crate) fn restore_identity_count(&mut self, next: u64) {
        self.next = next;
    }

    pub(crate) fn used(&self) -> bool {
        self.next != 0
    }

    pub(crate) fn leave(&mut self) {
        self.pieces.clear();
    }
}

type PointKey = (u32, u32);
/// A friction and a bounce, as their bits.
type FeelKey = (u32, u32);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SolidKey {
    Map(u128, PointKey),
    Rect(PointKey, PointKey, Layer, FeelKey),
    Segment(PointKey, PointKey, Layer, FeelKey),
}

// History retains this reference beside the recipe. Equality and state
// encoding are owned by the recipe, so rebuilding never changes the world.
#[derive(Clone, Default)]
pub(crate) struct Derived(pub(crate) Arc<Built>);

impl PartialEq for Derived {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    entries: BTreeMap<(usize, Vec<SolidKey>), Weak<Built>>,
    pins: BTreeMap<u64, Vec<Arc<Built>>>,
    builds: u64,
}

impl Cache {
    pub(crate) fn builds(&self) -> u64 {
        self.builds
    }

    pub(crate) fn retain_tick(&mut self, tick: u64, built: &Arc<Built>) {
        let retained = self.pins.entry(tick).or_default();
        if !retained.iter().any(|prior| Arc::ptr_eq(prior, built)) {
            retained.push(Arc::clone(built));
        }
    }

    pub(crate) fn discard_before(&mut self, oldest: u64) {
        while self
            .pins
            .first_key_value()
            .is_some_and(|(&tick, _)| tick < oldest)
        {
            self.pins.pop_first();
        }
    }

    fn build(
        &mut self,
        scene: usize,
        recipe: &Recipe,
        tiles: &TileLayout,
        maps: &Tilemaps,
    ) -> Result<Arc<Built>> {
        let point = |p: Vec2| (p.x.0.to_bits(), p.y.0.to_bits());
        let felt = |feel: Feel| (feel.friction.0.to_bits(), feel.bounce.0.to_bits());
        let key = (
            scene,
            recipe
                .pieces
                .iter()
                .map(|piece| match piece.solid {
                    SolidPiece::Map(id, origin) => SolidKey::Map(id, point(origin)),
                    SolidPiece::Rect(rect, layer) => {
                        SolidKey::Rect(point(rect.min), point(rect.max), layer, felt(piece.feel))
                    }
                    SolidPiece::Segment(from, to, layer) => {
                        SolidKey::Segment(point(from), point(to), layer, felt(piece.feel))
                    }
                })
                .collect(),
        );
        if let Some(built) = self.entries.get(&key).and_then(Weak::upgrade) {
            return Ok(built);
        }
        let built = Arc::new(Built::compile(recipe, tiles, maps)?);
        self.builds += 1;
        self.entries.retain(|_, cached| cached.strong_count() != 0);
        self.entries.insert(key, Arc::downgrade(&built));
        Ok(built)
    }
}

#[derive(Default)]
pub(crate) struct Built {
    collision: Collision,
    /// How many spans each piece in the recipe contributed to `solids`. Purely geometric,
    /// so geometry-keyed cache entries can be shared while authoritative piece IDs come
    /// from the world's `Recipe`.
    piece_span_counts: Vec<usize>,
    marks: BTreeMap<Mark, Vec<Vec2>>,
    bounds: Rect,
}

impl Built {
    pub(crate) fn collision(&self) -> Collision {
        self.collision.clone()
    }

    fn compile(recipe: &Recipe, tiles: &TileLayout, maps: &Tilemaps) -> Result<Self> {
        let mut out = Self::default();
        let mut collision = Builder::default();
        let mut bounds = None;
        let mut cover = |rect: Rect| {
            bounds = Some(bounds.map_or(rect, |existing: Rect| {
                Rect::new(min(existing.min, rect.min), max(existing.max, rect.max))
            }));
        };
        for piece in &recipe.pieces {
            let first = collision.len();
            match piece.solid {
                SolidPiece::Rect(rect, layer) => {
                    let feel = piece.feel;
                    collision.rectangle(rect, SolidLayer { layer, feel }, false, None);
                    cover(rect);
                }
                SolidPiece::Segment(from, to, layer) => {
                    collision.segment(
                        from,
                        to,
                        SolidLayer {
                            layer,
                            feel: piece.feel,
                        },
                    );
                    cover(Rect::new(min(from, to), max(from, to)));
                }
                SolidPiece::Map(key, origin) => {
                    let map = &maps[&key];
                    let (width, height) = map.size();
                    cover(Rect::new(origin, origin + vec2(width, height) * tiles.size));
                    out.map(map, origin, tiles, &mut collision);
                }
            }
            // Record only how many spans this piece contributed; the authoritative
            // piece identity comes from the world's Recipe, never the geometry cache.
            out.piece_span_counts.push(collision.len() - first);
        }
        out.bounds = bounds.unwrap_or_default();
        let invalid_collision = |error: thrum_sim2d::QueryError| {
            Error::refused(
                "T0609",
                "level collision",
                error.to_string(),
                "Use finite fixed shapes within the 2D query domain.",
            )
        };
        out.collision = Collision::compile(collision).map_err(invalid_collision)?;
        Ok(out)
    }

    fn map(&mut self, map: &Tilemap, origin: Vec2, tiles: &TileLayout, collision: &mut Builder) {
        // Coalesce a contiguous horizontal face for the solver. Exact tile
        // overlap results can still map the span back to its original cells.
        let mut run: Option<(Cell, Cell, SolidLayer, bool)> = None;
        let finish =
            |out: &mut Builder, (first, last, layer, one_way): (Cell, Cell, SolidLayer, bool)| {
                let top = map.size().1 - first.1;
                let lower = origin + vec2(first.0, top - 1) * tiles.size;
                let upper = origin + vec2(last.0 + 1, top) * tiles.size;
                out.rectangle(
                    Rect::new(lower, upper),
                    layer,
                    one_way,
                    Some(TileSpan {
                        first,
                        count: last.0 - first.0 + 1,
                        size: tiles.size,
                        origin_x: origin.x,
                    }),
                );
            };
        for (cell, glyph) in map.cells() {
            let meaning = tiles.glyphs.get(&glyph);
            if let Some(mark) = meaning.and_then(|glyph| glyph.mark) {
                self.marks
                    .entry(mark)
                    .or_default()
                    .push(origin + map.centre(cell) * tiles.size);
            }
            let solid = meaning.and_then(|glyph| glyph.solid);
            if let Some((_, last, layer, one_way)) = &mut run
                && last.1 == cell.1
                && last.0 + 1 == cell.0
                && solid == Some((*layer, *one_way))
            {
                *last = cell;
                continue;
            }
            if let Some(run) = run.take() {
                finish(collision, run);
            }
            if let Some((layer, one_way)) = solid {
                run = Some((cell, cell, layer, one_way));
            }
        }
        if let Some(run) = run {
            finish(collision, run);
        }
    }
}

/// Read-only queries of a scene's fixed collision.
///
/// ```
/// use thrum::prelude::*;
/// fn can_see(level: Level2d, end: Vec2) -> bool {
///     level.ray(Vec2::ZERO, end).first_hit().is_none()
/// }
/// ```
#[derive(Clone, Copy)]
pub struct Level2d<'t> {
    built: &'t Arc<Built>,
    recipe: &'t Arc<Recipe>,
    // The const accessors can read these without dereferencing an Arc.
    bounds: &'t Rect,
    count: usize,
    requests: Option<&'t dyn Refuse>,
    dt: Num,
    looked: Option<&'t Looked>,
}

impl<'t> Level2d<'t> {
    pub(crate) fn count_with(mut self, looked: &'t Looked) -> Self {
        self.looked = Some(looked);
        self
    }

    /// Say that a rule looked at this many pieces one by one.
    pub(crate) fn look_at(&self, pieces: usize) {
        if let Some(looked) = self.looked {
            looked.at(pieces);
        }
    }

    /// Every solid piece on every layer, in the level's built order, with whether it is
    /// one-way: what the rigid-body step meets as static shapes. Each span's identity
    /// combines its authoritative `LevelPiece` ID from the world's recipe with its local
    /// span ordinal.
    pub(crate) fn fixed_shapes(&self) -> impl Iterator<Item = (u128, Shape, Feel, bool)> + 't {
        let ids = self
            .recipe
            .pieces
            .iter()
            .zip(&self.built.piece_span_counts)
            .flat_map(|(piece, &spans)| {
                let piece_id = piece.id.0;
                (0..spans).map(move |span| (u128::from(piece_id) << 63) | span as u128)
            });
        self.built
            .collision
            .solids()
            .iter()
            .zip(ids)
            .map(|(fixed, id)| (id, fixed.shape, fixed.feel, fixed.one_way))
    }

    pub(crate) fn view(
        built: &'t Arc<Built>,
        recipe: &'t Arc<Recipe>,
        requests: Option<&'t dyn Refuse>,
        dt: Num,
    ) -> Self {
        Self {
            built,
            recipe,
            bounds: &built.bounds,
            count: recipe.count(),
            requests,
            dt,
            looked: None,
        }
    }

    /// Sweep a point against the level.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn clear(tiles: Level2d, to: Vec2) -> bool { tiles.ray(Vec2::ZERO, to).first_hit().is_none() }
    /// ```
    pub fn ray(&self, from: Vec2, to: Vec2) -> Swept<'t> {
        self.sweep_circle(from, to, 0)
    }

    /// Sweep a circle against the level.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn blocked(tiles: Level2d, to: Vec2) -> bool { tiles.sweep_circle(Vec2::ZERO, to, 0.25).first_hit().is_some() }
    /// ```
    pub fn sweep_circle(&self, from: Vec2, to: Vec2, radius: impl Into<Num>) -> Swept<'t> {
        Swept::fixed(
            self.collision(),
            BodyPath::straight(from, to, Geometry::Circle(radius.into())),
        )
    }

    /// Advance a character's own collider against the level.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn walk(tiles: Level2d, from: Vec2, body: &Collider2d, step: Vec2) -> Vec2 {
    ///     tiles.move_shape(from, body, step).on(Layer::new("floor")).position
    /// }
    /// ```
    pub fn move_shape(&self, from: Vec2, shape: &Collider2d, step: Vec2) -> Move2d<'t> {
        Move2d::fixed(self.collision(), from, *shape, step)
    }

    /// Find fixed tiles touching the given shape.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn hurt(tiles: Level2d, at: Vec2, body: &Collider2d) -> bool {
    ///     tiles.touching(at, body).on(Layer::new("spikes")).any()
    /// }
    /// ```
    pub fn touching(&self, at: Vec2, shape: &Collider2d) -> FoundTiles<'t> {
        FoundTiles {
            level: *self,
            body: *shape,
            at,
            layers: None,
        }
    }

    /// Find the first solid layer at a point in recipe order.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn occupied(tiles: Level2d, at: Vec2) -> bool { tiles.solid_at(at).is_some() }
    /// ```
    pub fn solid_at(&self, point: Vec2) -> Option<Layer> {
        self.touching(point, &Collider2d::circle(0))
            .first()
            .map(|tile| tile.layer)
    }

    /// Locate the only occurrence of a mark. If it is missing or repeated, the tick is refused.
    ///
    /// # Panics
    /// A mark is missing or repeated when called outside a rule.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn start(tiles: Level2d) -> Vec2 { tiles.mark(Mark::new("start")) }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn mark(&self, mark: Mark) -> Vec2 {
        let marks = self.built.marks.get(&mark).map_or(&[][..], Vec::as_slice);
        if let &[one] = marks {
            return one;
        }
        let error = Error::refused(
            "T0608",
            format!("mark {mark:?}"),
            format!(
                "found {} occurrences where exactly one is required",
                marks.len()
            ),
            "Give this level exactly one such mark, or read Level2d::marks.",
        );
        assert!(self.requests.is_some(), "{error}");
        self.refuse(error);
        Vec2::ZERO
    }

    /// Visit occurrences of a mark in map and row order.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn flags(tiles: Level2d) -> usize { tiles.marks(Mark::new("flag")).count() }
    /// ```
    pub fn marks(&self, mark: Mark) -> impl Iterator<Item = Vec2> + '_ {
        self.built.marks.get(&mark).into_iter().flatten().copied()
    }

    /// What is solid here, for a look at the whole level: the box round each shape, on its layer.
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(crate) fn solids(&self) -> impl Iterator<Item = (Layer, Rect)> + 't {
        let point = |at: thrum_core::profile::Vector| vec2(Num(at.x), Num(at.y));
        self.solid_shapes().map(move |(layer, shape, _)| {
            let (low, high) = match shape {
                Shape::Circle { centre, radius } => {
                    let reach = vec2(Num(radius), Num(radius));
                    (point(centre) - reach, point(centre) + reach)
                }
                Shape::Box { minimum, maximum } => (point(minimum), point(maximum)),
                Shape::Capsule { start, end, .. } => {
                    (min(point(start), point(end)), max(point(start), point(end)))
                }
            };
            (layer, Rect::new(low, high))
        })
    }

    /// The fixed geometry, its layer and its direction of contact in build order.
    #[cfg(feature = "dev")]
    pub(crate) fn solid_shapes(&self) -> impl Iterator<Item = (Layer, Shape, bool)> + 't {
        self.built
            .collision
            .solids()
            .iter()
            .map(|fixed| (fixed.layer, fixed.shape, fixed.one_way))
    }

    /// Every mark, with the name it was made with.
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(crate) fn every_mark(&self) -> impl Iterator<Item = (Mark, Vec2)> + 't {
        let marks = self.built.marks.iter();
        marks.flat_map(|(mark, places)| places.iter().map(|at| (*mark, *at)))
    }

    /// Bounds of the maps and fixed shapes in world space.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn far_edge(tiles: Level2d) -> Num { tiles.bounds().max.x }
    /// ```
    pub const fn bounds(&self) -> Rect {
        *self.bounds
    }

    /// Number of current map and shape pieces in the recipe.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn empty(tiles: Level2d) -> bool { tiles.piece_count() == 0 }
    /// ```
    pub const fn piece_count(&self) -> usize {
        self.count
    }

    #[cfg_attr(feature = "dev", track_caller)]
    fn refuse(&self, error: Error) {
        if let Some(requests) = self.requests {
            requests.refuse(error.here());
        }
    }

    fn collision(&self) -> FixedView<'t> {
        FixedView::new(&self.built.collision, self.requests, self.dt)
    }
}

/// A fixed shape touched by an overlap.
#[derive(Clone, Copy, Debug)]
///
/// ```
/// use thrum::prelude::*;
/// fn is_spike(tile: thrum::Tile) -> bool { tile.layer == Layer::new("spikes") }
/// ```
pub struct Tile {
    /// Cell of the map, if this shape came from a map.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn cell(tile: thrum::Tile) -> Option<thrum::Cell> { tile.cell }
    /// ```
    pub cell: Option<Cell>,
    /// The solid layer.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn layer(tile: thrum::Tile) -> Layer { tile.layer }
    /// ```
    pub layer: Layer,
}

/// Fixed tiles covered by an overlap, optionally filtered by layer.
///
/// ```
/// use thrum::prelude::*;
/// fn count(found: thrum::FoundTiles) -> usize { found.iter().count() }
/// ```
pub struct FoundTiles<'t> {
    level: Level2d<'t>,
    body: Collider2d,
    at: Vec2,
    layers: Option<Layers>,
}

impl FoundTiles<'_> {
    /// Search the selected layers.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn danger(tiles: thrum::FoundTiles) -> bool { tiles.on(Layer::new("spikes")).any() }
    /// ```
    pub fn on(mut self, layers: impl Into<Layers>) -> Self {
        self.layers = Some(layers.into());
        self
    }

    /// Whether the shape touches any matching fixed collision.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn blocked(found: thrum::FoundTiles) -> bool { found.any() }
    /// ```
    pub fn any(&self) -> bool {
        self.first().is_some()
    }

    /// First matching tile in recipe order.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn first(found: thrum::FoundTiles) -> Option<thrum::Tile> { found.first() }
    /// ```
    pub fn first(&self) -> Option<Tile> {
        self.iter().next()
    }

    /// Visit matching tiles in recipe order.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn count(found: thrum::FoundTiles) -> usize { found.iter().count() }
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = Tile> + use<> {
        let mut result = SmallVec::<[(usize, Tile); 8]>::new();
        let at = self.body.centre_at(self.at);
        let path = BodyPath::straight(at, at, self.body.geometry());
        let (lower, upper) = path.bounds();
        let shape = self.body.shape(at);
        self.level
            .built
            .collision
            .index()
            .visit(planar(lower), planar(upper), |index| {
                let fixed = self.level.built.collision.solids()[index];
                if self
                    .layers
                    .as_ref()
                    .is_some_and(|layers| !layers.contains(fixed.layer))
                    || !shape.intersects_shape(fixed.shape)
                {
                    return;
                }
                let mut push = |cell| {
                    result.push((
                        index,
                        Tile {
                            cell,
                            layer: fixed.layer,
                        },
                    ));
                };
                if let Some(span) = fixed.tiles
                    && let Shape::Box { minimum, maximum } = fixed.shape
                {
                    let size = span.size.0;
                    let from = ((lower.x.0 - minimum.x) / size)
                        .floor()
                        .to_i32()
                        .saturating_sub(1);
                    let to = ((upper.x.0 - minimum.x) / size)
                        .ceil()
                        .to_i32()
                        .saturating_add(1);
                    let first = u32::try_from(from).unwrap_or(0);
                    let end = u32::try_from(to).unwrap_or(0).min(span.count);
                    for offset in first..end {
                        let mut cell_min = minimum;
                        let mut cell_max = maximum;
                        let column = span.first.0 + offset;
                        cell_min.x = span.origin_x.0 + Num::from(column).0 * size;
                        cell_max.x = span.origin_x.0 + Num::from(column + 1).0 * size;
                        if shape.intersects_shape(Shape::Box {
                            minimum: cell_min,
                            maximum: cell_max,
                        }) {
                            push(Some((span.first.0 + offset, span.first.1)));
                        }
                    }
                } else {
                    push(None);
                }
            });
        result.sort_unstable_by_key(|&(index, tile)| (index, tile.cell));
        result.into_iter().map(|(_, tile)| tile)
    }
}

impl IntoIterator for FoundTiles<'_> {
    type Item = Tile;
    type IntoIter = std::vec::IntoIter<Tile>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter().collect::<Vec<_>>().into_iter()
    }
}

/// What the static bodies were built from. Geometry can be shared by
/// recipes with different piece IDs. Weak references pin each allocation's
/// identity without keeping its geometry or pieces alive.
#[derive(Default)]
pub(crate) struct FixedKey {
    built: Weak<Built>,
    recipe: Weak<Recipe>,
    ids: Vec<u64>,
}

impl FixedKey {
    pub(crate) fn matches(&mut self, level: &Level2d<'_>) -> bool {
        let same_build = std::ptr::eq(self.built.as_ptr(), Arc::as_ptr(level.built));
        if same_build && std::ptr::eq(self.recipe.as_ptr(), Arc::as_ptr(level.recipe)) {
            return true;
        }

        let pieces = &level.recipe.pieces;
        if self.ids.is_empty() && pieces.is_empty() {
            return true;
        }
        // A change of drawing sheet can leave every body in place.
        if same_build
            && self.ids.len() == pieces.len()
            && self
                .ids
                .iter()
                .zip(pieces)
                .all(|(&id, piece)| id == piece.id.0)
        {
            self.recipe = Arc::downgrade(level.recipe);
            return true;
        }
        false
    }

    pub(crate) fn remember(&mut self, level: &Level2d<'_>) {
        self.built = Arc::downgrade(level.built);
        self.recipe = Arc::downgrade(level.recipe);
        let pieces = &level.recipe.pieces;
        self.ids.clear();
        self.ids.extend(pieces.iter().map(|piece| piece.id.0));
    }
}

#[doc(hidden)]
#[derive(Default)]
struct LevelEdits {
    recipe: Option<Recipe>,
    spawns: Vec<(LevelPiece, Placed, u64)>,
}

#[doc(hidden)]
#[derive(Default)]
///
/// ```
/// use thrum::prelude::*;
/// let _scratch = <LevelMut2d as thrum::__derive::Param>::State::default();
/// ```
pub struct LevelEditLoan {
    edits: LevelEdits,
    tick: u64,
}

/// Edit a scene's level at the rule barrier.
///
/// ```
/// use thrum::prelude::*;
/// fn add_gate(mut level: LevelMut2d) {
///     level.add_rect(Rect::centered(vec2(5, 3), 1, 4), Layer::new("walls"));
/// }
/// ```
pub struct LevelMut2d<'t> {
    edits: &'t mut LevelEdits,
    prior: &'t Recipe,
    tiles: &'t TileLayout,
    maps: &'t Tilemaps,
    limit: usize,
    requests: &'t dyn Refuse,
    order: &'t PlacementOrder,
}

#[derive(Clone, Copy)]
enum MapPlacement {
    Replace,
    Beside(Vec2),
}

impl LevelMut2d<'_> {
    fn recipe(&mut self) -> &mut Recipe {
        self.edits.recipe.get_or_insert_with(|| self.prior.clone())
    }

    #[cfg_attr(feature = "dev", track_caller)]
    fn refuse(&self, error: Error) {
        self.requests.refuse(error.here());
    }

    #[cfg_attr(feature = "dev", track_caller)]
    fn add(&mut self, solid: SolidPiece, map: Option<MapPlacement>, feel: Feel) -> LevelPiece {
        if let Some(why) = feel.fault() {
            self.refuse(Error::refused("T0609", "level piece", why, Feel::FIX));
            return LevelPiece(0);
        }
        let limit = self.limit;
        let prior = self.edits.recipe.as_ref().unwrap_or(self.prior);
        let replace = matches!(map, Some(MapPlacement::Replace));
        let used = if replace { 0 } else { prior.pieces.len() };
        if used >= limit {
            self.refuse(Error::refused(
                "T0607",
                "level recipe",
                format!("all {limit} piece slots are in use"),
                "Remove a piece or raise the scene's level_shapes limit.",
            ));
            return LevelPiece(0);
        }
        let Some(next) = prior.next.checked_add(1) else {
            self.refuse(Error::invalid("level piece", "piece handles are exhausted"));
            return LevelPiece(0);
        };
        let sheet = map.map(|_| Arc::from(self.tiles.sheet.as_str()));
        if replace {
            self.clear();
        }
        let recipe = self.recipe();
        recipe.next = next;
        let id = LevelPiece(next);
        let made = Origin::from(Made::here());
        recipe.pieces.push(Piece {
            id,
            solid,
            sheet,
            made,
            feel,
        });
        id
    }

    /// Replace the recipe with a map at the origin, staging its glyph spawns.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn start(mut level: LevelMut2d, map: &Tilemap) { level.load(map); }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn load(&mut self, map: &Tilemap) -> TileLoad<'_> {
        self.stage_map(map, MapPlacement::Replace)
    }

    /// Add a map beside the existing pieces.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn extend(mut level: LevelMut2d, map: &Tilemap) -> LevelPiece {
    ///     level.add_tiles(map, vec2(16, 0)).piece()
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn add_tiles(&mut self, map: &Tilemap, origin: Vec2) -> TileLoad<'_> {
        self.stage_map(map, MapPlacement::Beside(origin))
    }

    #[cfg_attr(feature = "dev", track_caller)]
    fn stage_map(&mut self, map: &Tilemap, placement: MapPlacement) -> TileLoad<'_> {
        let Some(key) = map.key.filter(|key| self.maps.contains_key(key)) else {
            self.refuse(Error::refused(
                "T0606",
                "tile map",
                "this map has no identity in the game's content",
                "Keep the map in a Content record or register it with TestSetup::with_content.",
            ));
            return TileLoad::refused();
        };
        let origin = match placement {
            MapPlacement::Replace => Vec2::ZERO,
            MapPlacement::Beside(at) => at,
        };
        let mut placements = SmallVec::<[Placed; 8]>::new();
        for (cell, glyph) in map.cells() {
            if glyph == ' ' {
                continue;
            }
            let Some(meaning) = self.tiles.glyphs.get(&glyph) else {
                self.refuse(Error::refused(
                    "T0604",
                    "tile map",
                    format!("unknown glyph {glyph:?} at {cell:?}"),
                    "Declare it in the scene's Tileset.",
                ));
                return TileLoad::refused();
            };
            if meaning.spawn.is_some() {
                placements.push(Placed {
                    at: origin + map.centre(cell) * self.tiles.size,
                    cell,
                    glyph,
                });
            }
        }

        // A refused map must neither replace earlier placements nor
        // reserve an order for a valid prefix of its glyphs.
        let piece = self.add(
            SolidPiece::Map(key, origin),
            Some(placement),
            Feel::default(),
        );
        if piece.0 == 0 {
            return TileLoad::refused();
        }
        let order = self.order.take();
        self.edits
            .spawns
            .extend(placements.into_iter().map(|placed| (piece, placed, order)));
        TileLoad {
            piece,
            sheet: self
                .recipe()
                .pieces
                .last_mut()
                .and_then(|entry| entry.sheet.as_mut()),
        }
    }

    /// Draw a map that stands with another sheet, whose tiles have the same names. Its walls and what
    /// it spawned stay, so dusk falls without a second set of coins. Gives whether the piece is a map
    /// that stands.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn nightfall(mut level: LevelMut2d, streets: LevelPiece) -> bool {
    ///     level.redraw(streets, "night")
    /// }
    /// ```
    pub fn redraw(&mut self, piece: LevelPiece, sheet: impl Into<Arc<str>>) -> bool {
        let mut pieces = self.recipe().pieces.iter_mut();
        let entry = pieces.find(|entry| entry.id == piece);
        let Some(drawn) = entry.and_then(|entry| entry.sheet.as_mut()) else {
            return false;
        };
        *drawn = sheet.into();
        true
    }

    /// Add a solid rectangle. The layer says how slippery and how bouncy it is, as
    /// `WALLS.bounce(0.8)`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn gate(mut level: LevelMut2d) -> LevelPiece {
    ///     level.add_rect(Rect::centered(vec2(2, 2), 1, 2), Layer::new("walls"))
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn add_rect(&mut self, rect: Rect, layer: impl Into<SolidLayer>) -> LevelPiece {
        let SolidLayer { layer, feel } = layer.into();
        self.add(SolidPiece::Rect(rect, layer), None, feel)
    }

    /// Add a solid segment.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn ramp(mut level: LevelMut2d) -> LevelPiece {
    ///     level.add_segment(vec2(0, 0), vec2(4, 2), Layer::new("ramps"))
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn add_segment(
        &mut self,
        from: Vec2,
        to: Vec2,
        layer: impl Into<SolidLayer>,
    ) -> LevelPiece {
        let SolidLayer { layer, feel } = layer.into();
        self.add(SolidPiece::Segment(from, to, layer), None, feel)
    }

    /// Remove a live piece once. The recipe slot is immediately reusable.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn open(mut level: LevelMut2d, gate: LevelPiece) -> bool { level.remove(gate) }
    /// ```
    pub fn remove(&mut self, piece: LevelPiece) -> bool {
        let recipe = self.recipe();
        let Some(index) = recipe.pieces.iter().position(|entry| entry.id == piece) else {
            return false;
        };
        recipe.pieces.remove(index);
        self.edits.spawns.retain(|(entry, ..)| *entry != piece);
        true
    }

    /// Clear the maps, marks and fixed collision from the recipe.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn empty(mut level: LevelMut2d) { level.clear(); }
    /// ```
    pub fn clear(&mut self) {
        // The next handle survives a clear. An untouched recipe need
        // not copy the pieces and drawing sheets it is about to drop.
        let recipe = self.edits.recipe.get_or_insert_with(|| Recipe {
            next: self.prior.next,
            pieces: Vec::new(),
        });
        recipe.leave();
        self.edits.spawns.clear();
    }
}

/// A staged tile map and its optional drawing sheet override.
///
/// ```
/// use thrum::prelude::*;
/// fn handle(load: thrum::TileLoad) -> LevelPiece { load.piece() }
/// ```
pub struct TileLoad<'t> {
    piece: LevelPiece,
    sheet: Option<&'t mut Arc<str>>,
}

impl TileLoad<'_> {
    const fn refused() -> Self {
        Self {
            piece: LevelPiece(0),
            sheet: None,
        }
    }

    /// Change the map's drawing sheet by its stable asset name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn build(mut level: LevelMut2d, map: &Tilemap) { level.load(map).drawn_with("snow"); }
    /// ```
    pub fn drawn_with(self, sheet: impl Into<Arc<str>>) -> LevelPiece {
        if let Some(current) = self.sheet {
            *current = sheet.into();
        }
        self.piece
    }

    /// The recipe piece this map added.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn handle(load: thrum::TileLoad) -> LevelPiece { load.piece() }
    /// ```
    pub const fn piece(&self) -> LevelPiece {
        self.piece
    }
}

impl LevelEditLoan {
    pub(crate) fn prepare(&mut self, tick: u64) {
        self.edits.recipe = None;
        self.edits.spawns.clear();
        self.tick = tick;
    }

    pub(crate) fn view<'t>(
        &'t mut self,
        prior: &'t Recipe,
        tiles: &'t TileLayout,
        maps: &'t Tilemaps,
        limit: usize,
        requests: &'t dyn Refuse,
        order: &'t PlacementOrder,
    ) -> LevelMut2d<'t> {
        LevelMut2d {
            edits: &mut self.edits,
            prior,
            tiles,
            maps,
            limit,
            requests,
            order,
        }
    }

    pub(crate) fn apply(
        &mut self,
        current: &mut Arc<Recipe>,
        derived: &mut Derived,
        cache: &mut Cache,
        scene: usize,
        tiles: &TileLayout,
        maps: &Tilemaps,
        notes: &noted::Notes,
    ) -> Result {
        if let Some(recipe) = self.edits.recipe.take()
            && recipe != **current
        {
            let built = notes.time(
                Work::Load,
                || noted::LEVEL.into(),
                || cache.build(scene, &recipe, tiles, maps),
            )?;
            if !Arc::ptr_eq(&built, &derived.0) {
                if current.used() {
                    cache.retain_tick(self.tick, &derived.0);
                }
                cache.retain_tick(self.tick, &built);
                derived.0 = built;
            }
            *current = Arc::new(recipe);
        }
        Ok(())
    }

    pub(crate) fn placements(&mut self) -> impl Iterator<Item = (Placed, u64)> + '_ {
        self.edits
            .spawns
            .drain(..)
            .map(|(_, placed, order)| (placed, order))
    }
}

#[cfg(test)]
mod tests;
