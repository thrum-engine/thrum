//! What the things of a picture are to the game: whose they are, what they show and which line of
//! the game made them.
//!
//! The renderer tells which of its rows drew a pixel, a few pictures after it was asked. What the
//! rows were is noted while the picture is still at hand, and only for a picture that is asked.

use std::sync::Arc;

use super::picked::{Appearance, Lamp, Named, Names, Slots};
use serde_json::{Value, json};
use thrum_asset_gpu::COPIES;
use thrum_render::{
    error::RenderError,
    pick::{PickAsk, Picked, PickedThing, Thing},
    sprite::SpriteRow,
};

use super::{Source, extraction, props, solids, wheels};
use crate::{
    Entity, TestGame, Vec3,
    dev::pointing::{Asker, By, Mark, Question},
    entity::family::Tree,
    ids::location::Origin,
    level3d::Drawn,
};
use thrum_render::drawn3d;

/// The most lamps an answer names, the strongest first.
const LAMPS: usize = 6;

impl Source {
    fn called(&self, label: Option<&str>, id: u128) -> Option<String> {
        label
            .map(str::to_owned)
            .or_else(|| self.assets.catalog.picture_names.get(&id).cloned())
    }
}

/// The place of a thing in a list of runs.
fn at_row<T>(runs: &[(usize, T)], row: u32) -> Option<&T> {
    let mut row = row as usize;
    for (rows, thing) in runs {
        if row < *rows {
            return Some(thing);
        }
        row -= rows;
    }
    None
}

impl Source {
    /// Note what the picture that was just drawn is made of.
    fn names(
        &self,
        published: crate::game::screen::published::PublishedView<'_>,
        pixel: [u32; 2],
        extent: [u32; 2],
        #[cfg(thrum_ui)] interface: Vec<(usize, super::interface::Painted)>,
    ) -> Names {
        let state = published.state();
        let scene = &published.definition.views()[state.stage.scene];
        let program = published.definition.program();
        let looks = published.presentation.eye().looks.borrow();
        let on = |spot: crate::Spot3d| match spot.0 {
            crate::frame::spot::Spot::On(entity, _) => Some(entity),
            crate::frame::spot::Spot::At(_) => None,
        };
        let particles = looks.particles.as_deref();
        let bursts = particles.map_or(&[][..], |particles| &particles.groups);
        let bursts = bursts.iter().map(|group| Named {
            kind: "particles",
            shape: None,
            asset: self.called(group.effect.label, group.effect.id),
            on: on(group.spot),
            made: group.made,
        });
        let drawn = looks.drawn3d.as_deref();
        let ribbons = drawn.map_or(&[][..], |drawn| &drawn.ribbons);
        let ribbons = ribbons.iter().map(|ribbon| Named {
            made: ribbon.made,
            ..Named::plain(match ribbon.kind {
                crate::DrawnLineKind3d::Tracer => "tracer",
                crate::DrawnLineKind3d::Trail => "trail",
                crate::DrawnLineKind3d::Line => "line",
            })
        });
        let decals = drawn.map_or(&[][..], |drawn| &drawn.shown_decals);
        let decals = decals.iter().map(|decal| Named {
            kind: "decal",
            shape: None,
            asset: self.called(decal.drawn.sprite.label, decal.drawn.sprite.id),
            on: decal.drawn.on,
            made: decal.made,
        });
        let lamps = if self.solids.is_some() {
            let lit = &looks.lamps.lights[..looks.lamps.lit];
            let lamps = lit.iter().map(|lamp| Lamp {
                entity: lamp.entity,
                made: lamp.made,
                at: lamp.at,
                strength: lamp.candela(),
                reach: lamp.reach,
            });
            lamps.collect()
        } else {
            let all = &looks.lights.lights;
            let of = all.len().saturating_sub(looks.lights.made.len());
            let made = |index: usize| Some(looks.lights.made[index.checked_sub(of)?]);
            let lamps = all.iter().enumerate().map(|(index, light)| Lamp {
                entity: light.entity,
                made: made(index).unwrap_or_default(),
                at: [light.at[0], light.at[1], 0.0],
                strength: light.strength,
                reach: light.radius,
            });
            lamps.collect()
        };
        let picture = self.picture.as_ref();
        Names {
            source: super::published_source(published.page()),
            assets: Arc::clone(&self.assets.catalog.picture_names),
            slots: Slots::capture(published.page()),
            tree: Arc::clone(&state.hierarchy.tree),
            solids: self.solids.as_deref().map(solids::Solids::owners),
            sprites: self.retained.borrow().owners(&program.content.tiles),
            scene: scene.label,
            ground: scene
                .ground
                .as_ref()
                .map_or_else(Default::default, |ground| ground.made),
            level: state.environment.level3d.clone(),
            tileset: Arc::clone(program.level(state.stage.scene).0),
            tiles: Arc::clone(&state.environment.level),
            listed: picture.map_or_else(Vec::new, |picture| {
                self.listed(&looks, picture.view, picture.rows.len())
            }),
            bursts: bursts.collect(),
            ribbons: ribbons.collect(),
            decals: decals.collect(),
            #[cfg(thrum_ui)]
            interface,
            lamps,
            flat: picture.map(|picture| {
                let centre = picture.view.centre;
                let density = f64::from(picture.view.pixels_per_unit);
                #[expect(clippy::cast_possible_truncation, reason = "a place in the world")]
                [
                    (centre[0] + (f64::from(pixel[0]) + 0.5 - f64::from(extent[0]) / 2.0) / density)
                        as f32,
                    (centre[1] - (f64::from(pixel[1]) + 0.5 - f64::from(extent[1]) / 2.0) / density)
                        as f32,
                    0.0,
                ]
            }),
        }
    }

    #[cfg(thrum_ui)]
    fn interface_of(&self, game: &TestGame) -> Vec<(usize, super::interface::Painted)> {
        let Some(interface) = &self.interface else {
            return Vec::new();
        };
        let said = game.screens.active().eye().interface.borrow();
        // A replay that stands still shows what its own display laid out.
        match game.trace_display().filter(|_| game.frozen_trace()) {
            Some(display) => display.painted(&said.submitted),
            None => interface.borrow_mut().painted(&said.draft),
        }
    }

    /// What the rows of a 2D picture are, in the order [`Source::picture`] lists them.
    fn listed(
        &self,
        looks: &crate::frame::look::Looks,
        view: thrum_render::sprite::SpriteView,
        all: usize,
    ) -> Vec<(usize, Named)> {
        let mut runs = Vec::new();
        for sprite in &looks.sprites {
            let frame = self.assets.catalog.frames.get(&sprite.asset.id);
            let row = frame.and_then(|frame| self.assets.frame(frame, [0.0; 2]));
            if row.is_some() {
                let named = Named {
                    kind: "sprite",
                    shape: None,
                    asset: self.called(sprite.asset.label, sprite.asset.id),
                    on: None,
                    made: sprite.made,
                };
                runs.push((1, named));
            }
        }
        runs.extend(looks.bursts.iter().map(|burst| {
            let named = Named {
                kind: "particles",
                shape: None,
                asset: self.called(burst.effect.label, burst.effect.id),
                on: None,
                made: burst.made,
            };
            (1, named)
        }));
        let camera = crate::Camera2d::default();
        for (shape, &made) in looks.shapes.settled.iter().zip(&looks.shapes.made) {
            // The rows a shape is cut into depend on the picture's scale and not on its place.
            let mut rows: Vec<SpriteRow> = Vec::new();
            let one = std::slice::from_ref(shape);
            super::push_drawn_shapes(&mut rows, one, camera, [1.0; 2], view.pixels_per_unit);
            let (kind, called) = match shape.kind {
                crate::DrawnShapeKind::Rect => ("shape", Some("rect")),
                crate::DrawnShapeKind::Line { .. } | crate::DrawnShapeKind::Polyline { .. } => {
                    ("line", None)
                }
                crate::DrawnShapeKind::Circle => ("shape", Some("circle")),
                crate::DrawnShapeKind::Ring => ("shape", Some("ring")),
                crate::DrawnShapeKind::Shape(_) => ("shape", None),
            };
            let named = Named {
                shape: called,
                made,
                ..Named::plain(kind)
            };
            runs.push((rows.len(), named));
        }
        if let Some(particles) = looks.particles.as_deref() {
            for (particle, &made) in particles.settled.iter().zip(&particles.settled_made) {
                let named = Named {
                    kind: "particles",
                    shape: None,
                    asset: self.called(particle.effect.label, particle.effect.id),
                    on: None,
                    made,
                };
                runs.push((1, named));
            }
        }
        // What stands before them is the background and the bars beside a fixed region.
        let first = all.saturating_sub(runs.iter().map(|(rows, _)| rows).sum());
        let mut before = vec![(1, Named::plain("background"))];
        if let Some(bars) = first.checked_sub(1).filter(|bars| *bars > 0) {
            before.push((bars, Named::plain("bars beside the picture")));
        }
        before.extend(runs);
        before
    }

    /// The question for the picture that was just drawn.
    pub(super) fn next_pick(&mut self) -> Option<PickAsk> {
        let mut game = self.game.borrow_mut();
        let pointing = &mut game.tools.link_mut().as_mut()?.pointing;
        let loading = self.assets.loading.as_ref();
        let ask = pointing.next(loading.is_none_or(|loading| !loading.borrow_mut().waits()))?;
        // A timed-out request may have lost its reply with a retired
        // device. Its rows cannot answer this new question, even if the
        // new pixel turns out to be outside all panes.
        self.asked = None;
        Some(PickAsk {
            id: ask.id,
            pixel: ask.pixel,
            interface: None,
        })
    }

    /// The selected player has just drawn this pane. Another player may
    /// replace its rows and camera before the GPU returns the answer.
    pub(super) fn name_pick(&mut self, pixel: [u32; 2], extent: [u32; 2]) -> Option<u32> {
        let game = self.game.borrow_mut();
        self.asked = Some(self.names(
            game.published_view(),
            pixel,
            extent,
            #[cfg(thrum_ui)]
            self.interface_of(&game),
        ));
        self.asked.as_ref().and_then(Names::interface_rows)
    }

    /// Say what a pixel's things are to the game, and give the answer to whoever asked.
    pub(super) fn answer_pick(
        &mut self,
        id: u64,
        answer: Result<Picked, RenderError>,
    ) -> Option<Result<Picked, RenderError>> {
        // Compare with the pane that took the question. The picture now
        // on screen may be many ticks, or an entire branch, ahead of it.
        if let Ok(picked) = &answer
            && (picked.ask.id != id
                || self
                    .asked
                    .as_ref()
                    .is_some_and(|names| names.source != picked.source))
        {
            return Some(answer);
        }
        let mut game = self.game.borrow_mut();
        let Some(question) = game
            .tools
            .link_mut()
            .as_mut()
            .and_then(|link| link.pointing.answered(id))
        else {
            return Some(answer);
        };
        // An answer from a retired device must leave the current lookup intact.
        let told = match (answer, self.asked.take()) {
            (Ok(picked), Some(names)) => {
                let identify = |entity| entity_at(&game, &names.tree, entity);
                let answer = names.told(&identify, &picked);
                let mark = self.mark_of(&game, &names, &picked, &answer);
                Ok((answer, mark))
            }
            (Err(error), _) => Err(crate::Error::invalid("pixel", error.to_string())),
            (Ok(_), None) => Err(crate::Error::invalid("pixel", "no picture was drawn")),
        };
        game.pointed(&question, told);
        None
    }
}

impl Names {
    fn told(&self, identify: &dyn Fn(Entity) -> Value, picked: &Picked) -> Value {
        let mut things: Vec<Value> = Vec::with_capacity(picked.things.len());
        for thing in &picked.things {
            let mut told = self.named(identify, thing, picked);
            told["covers"] = share(thing.covers);
            told["shows"] = share(thing.shows);
            if let Some(bounds) = thing.bounds {
                told["box"] = json!(bounds.map(f32::round));
            }
            // The two passes of one thing, such as a model with a clear part, stay apart: each says
            // its own part.
            things.push(told);
        }
        let mut answer = json!({
            "known": !things.is_empty(),
            "things": things,
            "tick": picked.source.tick,
            "extent": picked.extent,
        });
        if let Some(at) = picked.at {
            answer["at"] = json!(at.map(|axis| (axis * 1e3).round() / 1e3));
        }
        if picked.cut {
            answer["more"] = "more things lie over one another here than are looked at".into();
        }
        let at = picked.at.map(|at| {
            #[expect(clippy::cast_possible_truncation, reason = "a place in the world")]
            at.map(|axis| axis as f32)
        });
        let flat = self.flat;
        if let Some([x, y, _]) = flat {
            answer["at"] = json!([x, y]);
        }
        if let Some(at) = at.or(flat) {
            let lamps = lit_by(identify, self, at);
            if !lamps.is_empty() {
                answer["lit_by"] = lamps.into();
            }
        }
        answer
    }

    fn named(&self, identify: &dyn Fn(Entity) -> Value, thing: &PickedThing, of: &Picked) -> Value {
        match &thing.thing {
            Thing::Sky if self.solids.is_some() => json!({"kind": "sky"}),
            Thing::Sky => json!({"kind": "nothing"}),
            Thing::Instance(row) => {
                let solids = self.solids.as_ref();
                match solids.and_then(|solids| solids.owner(*row)) {
                    Some(solids::Owner::Ground) => ground(self, of),
                    Some(solids::Owner::Slot(slot)) => slot_told(identify, self, slot),
                    Some(solids::Owner::Piece(piece)) => piece_told(self, piece, of),
                    Some(solids::Owner::Wheel(car)) => wheel(identify(car)),
                    None => json!({"kind": "model"}),
                }
            }
            Thing::Piece { system, key, .. }
                if *system == COPIES && wheels::slot_of(*key).is_some() =>
            {
                let slot = wheels::slot_of(*key).unwrap_or(u32::MAX);
                wheel(slot_told(identify, self, slot))
            }
            Thing::Piece { system, key, part } if *system == COPIES => {
                let mut told = props::piece_of(*key).map_or_else(
                    || slot_told(identify, self, u32::try_from(*key).unwrap_or(u32::MAX)),
                    |piece| piece_told(self, piece, of),
                );
                told["part"] = (*part).into();
                told
            }
            Thing::Piece { system, key, .. } if *system == drawn3d::DRAWN => {
                let (list, index) = match drawn3d::Source::from_key(*key) {
                    drawn3d::Source::Thrown(index) => (&self.bursts, index),
                    drawn3d::Source::Ribbon(index) => (&self.ribbons, index),
                    drawn3d::Source::Decal(index) => (&self.decals, index),
                };
                drawn_told(identify, list.get(index as usize))
            }
            Thing::Piece { system, key, .. } if *system == thrum_asset_gpu::wood::OWNER => {
                piece_told(self, *key, of)
            }
            Thing::Piece { system, .. } => json!({"kind": "scenery", "system": system}),
            Thing::System(system) if **system == *thrum_land_gpu::OWNER => ground(self, of),
            Thing::System(system) if **system == *thrum_land_gpu::GRASS => {
                let mut told = ground(self, of);
                told["kind"] = "grass".into();
                told
            }
            Thing::System(system) => {
                let mut told = json!({"kind": "scenery", "system": &**system});
                let poured = of.at.filter(|_| **system == *"water");
                if let Some((piece, called, line)) =
                    poured.and_then(|[x, _, z]| self.level.recipe.water_at([x, z]))
                {
                    told = json!({"kind": "water", "water": called, "piece": piece.0});
                    made(&mut told, line);
                }
                told
            }
            Thing::Sprite(slot) => self.sprite_told(identify, *slot),
            Thing::Listed(row) => drawn_told(identify, at_row(&self.listed, *row)),
            Thing::Interface(row) => interface_told(self, *row),
        }
    }

    fn sprite_told(&self, identify: &dyn Fn(Entity) -> Value, slot: u32) -> Value {
        match self.sprites.owner(slot) {
            Some(extraction::Owner::Shape(slot)) => slot_told(identify, self, slot),
            Some(extraction::Owner::Sprite(index)) => {
                let Some(row) = self.slots.get(index) else {
                    return json!({"kind":"sprite","gone":true});
                };
                let mut told = identify(row.entity);
                told["kind"] = "sprite".into();
                let label = self.slots.sprite(index).and_then(|asset| {
                    asset
                        .label
                        .or_else(|| self.assets.get(&asset.id).map(String::as_str))
                });
                if let Some(asset) = label {
                    told["asset"] = asset.into();
                }
                told
            }
            Some(extraction::Owner::Tile {
                piece,
                map,
                sheet,
                cell,
            }) => {
                let tile = map.and_then(|map| {
                    let [across, down] = cell.map(u32::try_from);
                    self.tileset.drawn(map.glyph_at((across.ok()?, down.ok()?)))
                });
                let name = |tile: &str| tile.rsplit('/').next().unwrap_or(tile).to_owned();
                let asset = tile.map_or_else(
                    || sheet.to_owned(),
                    |tile| format!("{sheet}/{}", name(tile)),
                );
                let mut told = json!({
                    "kind": "tile", "cell": cell, "asset": asset, "piece": piece.0,
                });
                made(&mut told, self.tiles.made(piece));
                told
            }
            None => json!({"kind": "sprite"}),
        }
    }
}

impl Source {
    /// The frame for whoever points: round everything that the front thing is drawn as.
    fn mark_of(
        &self,
        game: &TestGame,
        names: &Names,
        picked: &Picked,
        answer: &Value,
    ) -> Option<Mark<Thing>> {
        // What hides nothing, such as a glow, is pointed through.
        let solid = |thing: &&PickedThing| thing.shows > 0.25;
        let index = picked
            .things
            .iter()
            .position(|thing| solid(&thing))
            .unwrap_or(0);
        let front = picked.things.get(index)?;
        let whole = matches!(front.thing, Thing::Sky | Thing::System(_));
        let told = &answer["things"][index];
        let entity = told["entity"].as_str();
        let entity = entity
            .and_then(|id| u128::from_str_radix(id, 16).ok())
            .map(Entity);
        // Never put this entity's mark on a replacement that inherited its row.
        let slots = game.published_view().presentation.published().slots();
        let handle = match entity {
            Some(entity) => Some(slots.handle(entity.stable())?),
            None => None,
        };
        let things = match (&front.thing, handle) {
            _ if whole => Vec::new(),
            (Thing::Instance(_), Some(handle)) => self.rows_of(handle.slot),
            (Thing::Interface(row), _) => interface_rows(names, *row),
            (thing, _) => vec![thing.clone()],
        };
        Some(Mark {
            things,
            entity,
            label: label(told),
            by: By::Hover,
            at: Some(picked.ask.pixel),
            bounds: front.bounds.filter(|_| !whole),
            placed: true,
        })
    }

    fn rows_of(&self, slot: u32) -> Vec<Thing> {
        self.solids.as_deref().map_or_else(Vec::new, |solids| {
            solids.layout().rows_of(slot).map(Thing::Instance).collect()
        })
    }

    /// Everything that an entity is drawn as.
    pub(super) fn things_of(&self, game: &TestGame, entity: Entity) -> Vec<Thing> {
        let slots = game.published_view().presentation.published().slots();
        let Some(handle) = slots.handle(entity.stable()) else {
            return Vec::new();
        };
        if self.solids.is_some() {
            let mut things = self.rows_of(handle.slot);
            things.push(Thing::Piece {
                system: COPIES,
                key: u64::from(handle.slot),
                part: 0,
            });
            things
        } else {
            let retained = self.retained.borrow();
            let slots = retained.slots_of(handle.slot);
            slots.into_iter().map(Thing::Sprite).collect()
        }
    }

    /// Paint what is marked over the game's own interface.
    #[cfg(thrum_ui)]
    pub(super) fn paint_marks(
        &self,
        paint: Option<thrum_ui::PaintList>,
        extent: [u32; 2],
    ) -> Option<thrum_ui::PaintList> {
        let Some(interface) = &self.interface else {
            return paint;
        };
        let game = self.game.borrow_mut();
        let Some(link) = game.tools.link() else {
            return paint;
        };
        let pointing = &link.pointing;
        let mut interface = interface.borrow_mut();
        let solid = self.overlay.as_ref().map(super::overlay::Overlay::painted);
        let on = pointing.on().is_some();
        interface.mark(paint, extent, &pointing.marks, on, solid.as_deref())
    }

    /// Everything that is marked in the window, in the order of [`Self::place_marks`].
    pub(super) fn list_marks(&self) -> Vec<Thing> {
        let mut game = self.game.borrow_mut();
        let Some(link) = game.tools.link_mut() else {
            return Vec::new();
        };
        link.pointing.forget_words();
        let mut marks = std::mem::take(&mut link.pointing.marks);
        let mut things = Vec::new();
        for mark in &mut marks {
            // An agent's entity is found in whatever draws it now, which a reload may have changed.
            if let Some(entity) = mark.entity.filter(|_| mark.by == By::Agent) {
                mark.things = self.things_of(&game, entity);
            }
            mark.placed = true;
            things.extend(mark.things.iter().cloned());
        }
        if let Some(link) = game.tools.link_mut() {
            link.pointing.marks = marks;
        }
        things
    }

    pub(super) fn place_marks(&mut self, boxes: &[Option<[f32; 4]>]) {
        let mut game = self.game.borrow_mut();
        let Some(link) = game.tools.link_mut() else {
            return;
        };
        let mut boxes = boxes.iter();
        for mark in &mut link.pointing.marks {
            if mark.things.is_empty() {
                continue;
            }
            let found = boxes.by_ref().take(mark.things.len()).copied().flatten();
            let found = found.reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            // What a frame function drew is no thing of the next picture, so its frame stays put.
            if found.is_some() || mark.entity.is_some() {
                mark.bounds = found;
            }
        }
    }
}

fn share(value: f32) -> Value {
    json!((f64::from(value) * 100.0).round() / 100.0)
}

fn made(told: &mut Value, made: impl Into<Origin>) {
    if let Some(line) = made.into().json() {
        told["made"] = line;
    }
}

/// An entity as every answer names it: itself, its prefab and the line that spawned it.
pub(in crate::game) fn entity_told(game: &TestGame, entity: Entity) -> Value {
    entity_at(game, &game.session.world().state().hierarchy.tree, entity)
}

/// Only the tool's current liveness and spawn provenance come from the
/// running game. A reused slot is never the identity of its old occupant.
fn entity_at(game: &TestGame, tree: &Tree, entity: Entity) -> Value {
    let mut told = json!({"kind": "entity", "entity": format!("{:032x}", entity.0)});
    let Some(run) = game.session.local() else {
        return told;
    };
    let Some(handle) = run.read().handle(entity.stable()) else {
        told["gone"] = true.into();
        return told;
    };
    if let Some(name) = game.inspect_entities().prefab_name(handle) {
        told["prefab"] = name.into();
    }
    // A part of a prefab was made with the whole.
    let pool = run.candidate().edit_pool.lock();
    let makers = &pool.expect("structural edit pool").makers;
    if let Some(parent) = tree.parent(entity) {
        told["part_of"] = format!("{:032x}", parent.0).into();
    }
    let maker = std::iter::successors(Some(entity), |entity| tree.parent(*entity))
        .take(64)
        .find_map(|entity| makers.of(entity)?.json());
    if let Some(line) = maker {
        told["made"] = line;
    }
    told
}

fn slot_told(identify: &dyn Fn(Entity) -> Value, names: &Names, slot: u32) -> Value {
    let Some(row) = names.slots.get(slot) else {
        return json!({"kind": "entity", "gone": true});
    };
    let mut told = identify(row.entity);
    if let Some(model) = names.slots.model(slot) {
        model_told(names, &mut told, model);
    } else if let Some(shape) = row.shape {
        told["kind"] = "shape".into();
        told["shape"] = format!("{shape:?}").to_lowercase().into();
    }
    if row.lamp {
        told["lamp"] = true.into();
    }
    if row.player {
        told["player"] = true.into();
    }
    told
}

fn model_told(names: &Names, told: &mut Value, model: Appearance) {
    match model {
        Appearance::Asset(asset) => {
            told["kind"] = "model".into();
            told["asset"] = json!(
                asset
                    .label()
                    .or_else(|| names.assets.get(&asset.id()).map(String::as_str))
            );
        }
        Appearance::Shape(shape, surface) => {
            told["kind"] = "shape".into();
            told["shape"] = shape.into();
            if let Some(pattern) = surface {
                told["surface"] = format!("{pattern:?}").to_lowercase().into();
            }
        }
    }
}

fn piece_told(names: &Names, piece: u64, of: &Picked) -> Value {
    let mut told = json!({"kind": "level", "piece": piece});
    let Some((line, drawn)) = names.level.recipe.piece(piece) else {
        told["gone"] = true.into();
        return told;
    };
    match drawn {
        Some(Drawn::Model(model, _)) => model_told(names, &mut told, model.into()),
        Some(Drawn::Terrain(_)) => {
            told["kind"] = "ground".into();
            soil(&mut told, names, of);
        }
        None => {
            if let Some(model) = names.level.recipe.planted(piece) {
                model_told(names, &mut told, model.into());
                told["kind"] = "plant".into();
            }
        }
    }
    made(&mut told, line);
    told
}

/// A wheel, by the car that it is under.
fn wheel(mut car: Value) -> Value {
    car["kind"] = "wheel".into();
    car
}

/// The soil at the place that was picked.
fn soil(told: &mut Value, names: &Names, of: &Picked) {
    let Some(at) = of.at else {
        return;
    };
    let level = names.level.view(None, crate::Num::ZERO);
    #[expect(clippy::cast_possible_truncation, reason = "a place in the world")]
    let [x, y, z] = at.map(|axis| crate::num(axis as f32));
    if let Some(soil) = level.soil_at(Vec3 { x, y, z }) {
        told["soil"] = soil.to_string().into();
    }
}

/// The ground of the scene, which its rules did not put there.
fn ground(names: &Names, of: &Picked) -> Value {
    let mut told = json!({"kind": "ground"});
    // A game with one scene need not name it.
    if names.scene != "()" {
        told["scene"] = names.scene.into();
    }
    soil(&mut told, names, of);
    // A terrain that a rule loaded lies in place of the scene's own.
    let line = names
        .level
        .recipe
        .terrain()
        .unwrap_or_else(|| names.ground.into());
    made(&mut told, line);
    told
}

fn drawn_told(identify: &dyn Fn(Entity) -> Value, named: Option<&Named>) -> Value {
    let Some(named) = named else {
        return json!({"kind": "drawing"});
    };
    let mut told = json!({"kind": named.kind});
    if let Some(shape) = named.shape {
        told["shape"] = shape.into();
    }
    if let Some(asset) = &named.asset {
        told["asset"] = asset.as_str().into();
    }
    if let Some(on) = named.on {
        told["on"] = identify(on);
    }
    made(&mut told, named.made);
    told
}

#[cfg(thrum_ui)]
fn interface_told(names: &Names, row: u32) -> Value {
    let Some(painted) = at_row(&names.interface, row) else {
        return json!({"kind": "interface"});
    };
    let mut told = json!({"kind": "interface", "what": painted.what, "place": painted.place});
    if let Some(text) = &painted.text {
        told["text"] = text.as_str().into();
    }
    made(&mut told, painted.made);
    told
}

#[cfg(not(thrum_ui))]
fn interface_told(_: &Names, _: u32) -> Value {
    json!({"kind": "interface"})
}

/// The rows of the interface that belong together with one.
#[cfg(thrum_ui)]
fn interface_rows(names: &Names, row: u32) -> Vec<Thing> {
    let mut first = 0;
    for (rows, _) in &names.interface {
        if (row as usize) < first + rows {
            let rows = u32::try_from(first).unwrap_or(0)..;
            return rows
                .take(names_len(names, first))
                .map(Thing::Interface)
                .collect();
        }
        first += rows;
    }
    Vec::new()
}

#[cfg(thrum_ui)]
fn names_len(names: &Names, first: usize) -> usize {
    let mut at = 0;
    for (rows, _) in &names.interface {
        if at == first && *rows > 0 {
            return *rows;
        }
        at += rows;
    }
    0
}

#[cfg(not(thrum_ui))]
fn interface_rows(_: &Names, row: u32) -> Vec<Thing> {
    vec![Thing::Interface(row)]
}

/// The lamps whose light reaches a place, the strongest there first. They are not things of the
/// picture, so a glow on a wall is known by them.
fn lit_by(identify: &dyn Fn(Entity) -> Value, names: &Names, at: [f32; 3]) -> Vec<Value> {
    let away = |lamp: &Lamp| {
        let squared: f32 = (0..3).map(|axis| (lamp.at[axis] - at[axis]).powi(2)).sum();
        squared.sqrt()
    };
    let mut near: Vec<_> = names
        .lamps
        .iter()
        .map(|lamp| (away(lamp), lamp))
        .filter(|(away, lamp)| *away < lamp.reach)
        .collect();
    let strength = |(away, lamp): &(f32, &Lamp)| lamp.strength / away.mul_add(*away, 0.01);
    near.sort_by(|a, b| strength(b).total_cmp(&strength(a)));
    let near = near.into_iter().take(LAMPS).map(|(away, lamp)| {
        let mut told = lamp.entity.map_or_else(
            || {
                let mut told = json!({});
                made(&mut told, lamp.made);
                told
            },
            identify,
        );
        told["kind"] = "lamp".into();
        told["away"] = share(away);
        told
    });
    near.collect()
}

/// A short name for the window: what a person would call the thing.
pub(in crate::game) fn label(told: &Value) -> String {
    let word = |key: &str| told[key].as_str();
    let what = word("prefab")
        .or_else(|| word("asset"))
        .or_else(|| word("text"))
        .or_else(|| word("shape"))
        .or_else(|| word("what"))
        .or_else(|| word("system"))
        .or_else(|| word("kind"))
        .unwrap_or("thing");
    let mut label: String = what.chars().take(40).collect();
    if let (Some(file), Some(line)) = (told["made"]["file"].as_str(), told["made"]["line"].as_u64())
    {
        let file = file.rsplit('/').next().unwrap_or(file);
        label = format!("{label}  {file}:{line}");
    }
    label
}

impl TestGame {
    /// Give an answer to whoever asked.
    fn pointed(&mut self, question: &Question, told: crate::Result<(Value, Option<Mark<Thing>>)>) {
        let Some(link) = self.tools.link_mut() else {
            return;
        };
        let pixel = question.ask.pixel;
        match question.by {
            Asker::Person { pressed } => {
                // A pointer outside the picture is over nothing.
                let Ok((mut answer, mark)) = told else {
                    return;
                };
                answer["pixel"] = json!(pixel);
                let by = if pressed { By::Person } else { By::Hover };
                let mark = mark.map(|mark| Mark { by, ..mark });
                let known = link.pointing.read();
                let known = if pressed {
                    &known["chosen"]
                } else {
                    &known["under_pointer"]
                };
                // The page beside the game hears of another thing, and not of every look.
                let same = |answer: &Value| label(&answer["things"][0]);
                let news = pressed || known.is_null() || same(known) != same(&answer);
                link.pointing.found(pressed, answer.clone(), mark);
                if let Some(watcher) = link.pointing.on().filter(|_| news) {
                    link.send(&json!({
                        "id": watcher, "event": "pointed", "chosen": pressed, "answer": answer,
                    }));
                    link.flush();
                }
            }
            Asker::Tool { id, show, light } => {
                let told = told.map(|(answer, mark)| {
                    if show {
                        let mark = mark.map(|mark| Mark {
                            by: By::Agent,
                            ..mark
                        });
                        link.pointing.show(mark);
                    }
                    answer
                });
                self.answer_pixel(id, pixel, told, light);
            }
        }
    }
}

#[cfg(test)]
mod tests;
