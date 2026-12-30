use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use thrum_core::sim::{PublicationPage, SnapshotId};
use thrum_render::{
    extract::SourceTick,
    sprite::{SpritePose, SpriteRow, SpriteSink},
};

use super::super::hosted_assets::{AssetReader, sprite_pose};
use super::shapes::shape_row;
use crate::{
    ClipAsset, Entity, LevelPiece, Shape2d, Sprite, Transform2d,
    data::Stored,
    entity::family::{Climb, Tree},
    frame::{
        dressing::Dressing,
        look::Looks,
        standing::{Showing, Standing},
    },
    level::{DrawnLayer, Recipe},
};

pub(super) struct Retained {
    endpoint: Option<(SnapshotId, u64)>,
    tree: Arc<Tree>,
    cuts: Vec<Entity>,
    /// Entities attached or let go in the last extracted tick, whose last place now settles.
    moved: Vec<Entity>,
    changed: Vec<u32>,
    /// World slots already in `changed`, by the extraction that put them there.
    seen: Vec<u32>,
    pass: u32,
    sprites: Vec<Option<PictureSprite>>,
    clips: BTreeSet<u32>,
    /// Slots of attached entities whose parent turned or grew in the tick, so that they swing
    /// between its ends. The renderer blends a row in a straight line, so each picture places them.
    swinging: BTreeSet<u32>,
    parts: Parts,
    sprite_slot_start: u32,
    tiles: TileRows,
    #[cfg(all(test, target_os = "macos"))]
    pub(super) work: [usize; 3],
    #[cfg(all(test, target_os = "macos"))]
    pub(super) patch: bool,
}

#[derive(Clone, Copy)]
pub(super) struct PictureSprite {
    pub(super) slot: u32,
    pub(super) generation: u64,
    pub(super) entity: Entity,
    pub(super) clip: Option<ClipAsset>,
    /// The world's colour, which a picture's alpha multiplies when it sets no tint.
    pub(super) tint: crate::Color,
}

impl Retained {
    pub(super) fn new(shapes: u32, sprites: u32, tiles: u32) -> Self {
        Self {
            endpoint: None,
            tree: Arc::default(),
            cuts: Vec::new(),
            moved: Vec::new(),
            changed: Vec::new(),
            seen: Vec::new(),
            pass: 0,
            sprites: vec![None; sprites as usize],
            clips: BTreeSet::new(),
            swinging: BTreeSet::new(),
            parts: Parts::default(),
            sprite_slot_start: shapes,
            tiles: TileRows::new(shapes + sprites, tiles),
            #[cfg(all(test, target_os = "macos"))]
            work: [0; 3],
            #[cfg(all(test, target_os = "macos"))]
            patch: false,
        }
    }

    /// The same prepared rows with nothing in them, for another game to fill.
    #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
    pub(super) fn emptied(&self) -> Self {
        let sprites = u32::try_from(self.sprites.len()).unwrap_or(u32::MAX);
        Self::new(self.sprite_slot_start, sprites, self.tiles.capacity)
    }

    pub(super) fn extract(
        &mut self,
        sink: &mut SpriteSink<'_>,
        page: &PublicationPage,
        game: crate::game::screen::published::PublishedView<'_>,
        assets: &AssetReader,
    ) {
        let patch = self.endpoint.is_some_and(|(id, timeline)| {
            Some((id, timeline)) == page.source_endpoint()
                && sink.retain_unchanged(SourceTick {
                    epoch: id.epoch.0,
                    tick: id.tick,
                    timeline,
                })
        });
        let state = game.state();
        debug_assert!(std::ptr::eq(game.page(), page));
        let standing = game.standing();
        self.parts.0.values_mut().for_each(Climb::clear);
        let mut changed = std::mem::take(&mut self.changed);
        changed.clear();
        if patch {
            let dirt = page.dirty();
            for slots in [
                dirt.structural(),
                dirt.component::<Stored<Transform2d>>(),
                dirt.temporal::<Stored<Transform2d>>(),
                dirt.component::<Stored<Shape2d>>(),
                dirt.component::<Stored<Sprite>>(),
            ] {
                changed.extend_from_slice(slots);
            }
            if !Arc::ptr_eq(&self.tree, &state.hierarchy.tree) {
                changed.extend(
                    self.tree
                        .hidden_entities()
                        .chain(state.hierarchy.tree.hidden_entities())
                        .filter(|&entity| {
                            self.tree.is_disabled(entity)
                                != state.hierarchy.tree.is_disabled(entity)
                        })
                        .filter_map(|entity| {
                            game.presentation
                                .published()
                                .slots()
                                .handle(entity.stable())
                                .map(|handle| handle.slot)
                        }),
                );
                changed.extend(
                    self.tree
                        .attached_entities()
                        .chain(state.hierarchy.tree.attached_entities())
                        .filter(|&entity| {
                            self.tree.parent(entity) != state.hierarchy.tree.parent(entity)
                        })
                        .filter_map(|entity| {
                            let handle = game
                                .presentation
                                .published()
                                .slots()
                                .handle(entity.stable())?;
                            Some(handle.slot)
                        }),
                );
            }
            changed.extend(
                self.cuts
                    .iter()
                    .chain(state.hierarchy.cuts.identities())
                    .filter_map(|entity| {
                        game.presentation
                            .published()
                            .slots()
                            .handle(entity.stable())
                            .map(|handle| handle.slot)
                    }),
            );
            // What was let go last still settles once nothing is attached to anything.
            if standing.families() || self.tree.attached() || !self.moved.is_empty() {
                self.add_attached(page, game, &mut changed);
            }
            changed.sort_unstable();
            changed.dedup();
            for &slot in &changed {
                self.update_slot(sink, page, game, assets, standing, slot);
            }
        } else {
            self.moved.clear();
            state
                .hierarchy
                .tree
                .moved_since(standing.trees()[1], |entity| self.moved.push(entity));
            self.sprites.fill(None);
            self.clips.clear();
            self.swinging.clear();
            page.visit(|handle, _| {
                self.update_slot(sink, page, game, assets, standing, handle.slot);
            });
        }
        self.changed = changed;
        self.tree = Arc::clone(&state.hierarchy.tree);
        state.hierarchy.cuts.identities().clone_into(&mut self.cuts);
        self.endpoint = Some((page.id(), page.timeline()));
        self.tiles.extract(sink, game, assets, patch);
        #[cfg(all(test, target_os = "macos"))]
        {
            self.patch = patch;
            self.work = [
                if patch {
                    self.changed.len()
                } else {
                    page.len()
                },
                self.tiles.layers.len(),
                self.tiles.built,
            ];
        }
    }

    /// Add what is attached to anything that changed, and what was just attached or let go.
    fn add_attached(
        &mut self,
        page: &PublicationPage,
        game: crate::game::screen::published::PublishedView<'_>,
        changed: &mut Vec<u32>,
    ) {
        let state = game.state();
        let slot = |entity: Entity| {
            Some(
                game.presentation
                    .published()
                    .slots()
                    .handle(entity.stable())?
                    .slot,
            )
        };
        // A thing's last place is told by the tree of the last tick, so it also changes in the
        // tick after the tree did.
        changed.extend(self.moved.drain(..).filter_map(slot));
        if !Arc::ptr_eq(&self.tree, &state.hierarchy.tree) {
            state
                .hierarchy
                .tree
                .moved_since(&self.tree, |entity| self.moved.push(entity));
            changed.extend(self.moved.iter().copied().filter_map(slot));
        }
        self.seen.resize(page.slot_capacity(), 0);
        self.pass = self.pass.checked_add(1).unwrap_or_else(|| {
            self.seen.fill(0);
            1
        });
        for &slot in &*changed {
            self.seen[slot as usize] = self.pass;
        }
        let mut next = 0;
        while let Some(&carrier) = changed.get(next) {
            next += 1;
            let Some(carrier) = page.stable_id(carrier) else {
                continue;
            };
            for slot in state
                .hierarchy
                .tree
                .children(Entity(carrier.0))
                .iter()
                .copied()
                .filter_map(slot)
            {
                if std::mem::replace(&mut self.seen[slot as usize], self.pass) != self.pass {
                    changed.push(slot);
                }
            }
        }
    }

    fn update_slot(
        &mut self,
        sink: &mut SpriteSink<'_>,
        page: &PublicationPage,
        game: crate::game::screen::published::PublishedView<'_>,
        assets: &AssetReader,
        standing: Standing<'_>,
        slot: u32,
    ) {
        let state = game.state();
        let sample = page.handle(slot).and_then(|handle| {
            let entity = Entity(page.stable_id(slot)?.0);
            page.component::<Stored<Transform2d>>(handle)?;
            if state.hierarchy.tree.is_disabled(entity) {
                return None;
            }
            let ends = standing.ends::<Transform2d>(handle, entity);
            Some((handle, entity, standing.parent(entity), ends))
        });
        if sample.is_some_and(|(.., ends)| ends.swings) {
            self.swinging.insert(slot);
        } else {
            self.swinging.remove(&slot);
        }
        let parts = &mut self.parts;
        let shape = sample.and_then(|(handle, entity, parent, ends)| {
            let shape = page.component::<Stored<Shape2d>>(handle)?.0;
            sink.push_pair(
                slot,
                handle.generation,
                entity.0,
                shape_row(shape, ends.now),
                Some(SpritePose::from(shape_row(shape, ends.from))),
            );
            if let Some(part) = parts.of(page, game, standing, parent, SHAPES) {
                sink.draw_as_part(slot, part.whole.0, part.sort, part.depth);
            }
            // A picture can move what an attached shape is attached to.
            #[cfg(feature = "multiplayer")]
            let predicted = state
                .players
                .roster
                .characters()
                .any(|(_, who)| who == entity);
            #[cfg(not(feature = "multiplayer"))]
            let predicted = false;
            if predicted || parent.is_some() {
                sink.allow_picture_transform(slot);
            }
            Some(())
        });
        if shape.is_none() {
            sink.remove(slot);
        }
        let Some(picture) = self.sprites.get_mut(slot as usize) else {
            return;
        };
        let draw_slot = self.sprite_slot_start + slot;
        *picture = sample.and_then(|(handle, entity, parent, ends)| {
            let sprite = page.component::<Stored<Sprite>>(handle)?.0;
            let row = assets.sprite(sprite, ends.now)?;
            sink.push_pair(
                draw_slot,
                handle.generation,
                entity.0,
                row,
                Some(sprite_pose(ends.from)),
            );
            if let Some(part) = parts.of(page, game, standing, parent, sprite.layer) {
                sink.draw_as_part(draw_slot, part.whole.0, part.sort, part.depth);
            }
            sink.allow_picture_transform(draw_slot);
            Some(PictureSprite {
                slot: draw_slot,
                generation: handle.generation,
                entity,
                clip: sprite.clip,
                tint: sprite.tint,
            })
        });
        if picture.is_none() {
            sink.remove(draw_slot);
        }
        if picture.is_some_and(|sprite| sprite.clip.is_some()) {
            self.clips.insert(slot);
        } else {
            self.clips.remove(&slot);
        }
    }

    /// The entities this picture shows elsewhere than the tick has them, in order, before a frame
    /// function dresses them alone: the player's predicted character, what is attached to it or to
    /// a sprite dressed elsewhere, and what swings on a turning parent.
    pub(super) fn picture_places(
        &self,
        page: &PublicationPage,
        tree: &Tree,
        showing: Showing<'_>,
    ) -> Vec<Entity> {
        let standing = showing.standing;
        let mut places: Vec<Entity> = standing.predicted().collect();
        if standing.families() {
            let dressing = showing.poses.map(|poses| &poses.dressing);
            let dressed = dressing.into_iter().flat_map(|dressing| {
                let carries =
                    |entity: &&Entity| dressing.get(entity).is_some_and(Dressing::carries);
                dressing.keys().filter(carries).copied()
            });
            places.extend(standing.carried_by(dressed.chain(standing.predicted())));
            let swinging = self.swinging.iter();
            places.extend(swinging.filter_map(|&slot| Some(Entity(page.stable_id(slot)?.0))));
        }
        places.retain(|&entity| !tree.is_disabled(entity));
        places.sort_unstable();
        places.dedup();
        places
    }

    /// The sprites this picture shows unlike the tick: animated, dressed, or among `places`.
    pub(super) fn picture_sprites<'a>(
        &'a self,
        game: crate::game::screen::published::PublishedView<'a>,
        looks: &'a Looks,
        places: &'a [Entity],
    ) -> impl Iterator<Item = PictureSprite> + 'a {
        let placed = places
            .iter()
            .copied()
            .filter(|entity| looks.poses.dressing.get(entity).is_none());
        self.clips
            .iter()
            .filter_map(|&slot| self.sprites[slot as usize])
            .chain(
                looks
                    .poses
                    .dressing
                    .keys()
                    .copied()
                    .chain(placed)
                    .filter_map(|entity| {
                        let handle = game
                            .presentation
                            .published()
                            .slots()
                            .handle(entity.stable())?;
                        self.sprites
                            .get(handle.slot as usize)
                            .copied()
                            .flatten()
                            .filter(|sprite| sprite.clip.is_none())
                    }),
            )
    }
}

/// What has a slot of the scene's sprite table.
#[cfg(feature = "dev")]
pub(super) enum Owner<'a> {
    /// The world slot of an entity's shape.
    Shape(u32),
    Sprite(u32),
    Tile {
        piece: LevelPiece,
        map: Option<&'a crate::Tilemap>,
        sheet: &'a str,
        /// Its cell of the map, across and down.
        cell: [i64; 2],
    },
}

#[cfg(feature = "dev")]
impl Retained {
    /// The slots that the entity in a world slot may be drawn in: its shape's and its sprite's.
    pub(super) fn slots_of(&self, slot: u32) -> Vec<u32> {
        let sprite = self.sprites.get(slot as usize).copied().flatten();
        let sprite = sprite.map(|_| self.sprite_slot_start + slot);
        std::iter::once(slot).chain(sprite).collect()
    }

    /// Each tile layer's addresses are fixed until that layer is replaced.
    /// A delayed answer needs the cell for an address, never its sprite data.
    pub(super) fn owners(&self, maps: &BTreeMap<u128, crate::Tilemap>) -> Owners {
        let layers = self
            .tiles
            .layers
            .iter()
            .map(|(&piece, layer)| {
                let map = maps.get(&layer.map).cloned();
                let cells = layer.cells.get_or_init(|| {
                    let origin = layer.origin.map(|word| f64::from(f32::from_bits(word)));
                    let rows = map.as_ref().map_or(0, |map| i64::from(map.size().1));
                    layer
                        .rows
                        .iter()
                        .map(|(slot, row)| {
                            let size = f64::from(row.scale[0]).max(f64::EPSILON);
                            #[expect(clippy::cast_possible_truncation, reason = "a cell of a map")]
                            let [across, up] = [0, 1].map(|axis| {
                                ((row.position[axis] - origin[axis]) / size).floor() as i64
                            });
                            (*slot, [across, rows - 1 - up])
                        })
                        .collect()
                });
                TileOwners {
                    piece,
                    map,
                    sheet: layer.sheet.clone(),
                    cells: Arc::clone(cells),
                }
            })
            .collect();
        Owners {
            sprite_slot_start: self.sprite_slot_start,
            sprites: self.sprites.len(),
            layers,
        }
    }
}

#[cfg(feature = "dev")]
type Cells = Arc<[(u32, [i64; 2])]>;

#[cfg(feature = "dev")]
struct TileOwners {
    piece: LevelPiece,
    map: Option<crate::Tilemap>,
    sheet: String,
    cells: Cells,
}

#[cfg(feature = "dev")]
pub(super) struct Owners {
    sprite_slot_start: u32,
    sprites: usize,
    layers: Vec<TileOwners>,
}

#[cfg(feature = "dev")]
impl Owners {
    pub(super) fn owner(&self, slot: u32) -> Option<Owner<'_>> {
        let Some(index) = slot.checked_sub(self.sprite_slot_start) else {
            return Some(Owner::Shape(slot));
        };
        if (index as usize) < self.sprites {
            return Some(Owner::Sprite(index));
        }
        self.layers.iter().find_map(|layer| {
            let &(_, cell) = layer.cells.iter().find(|(known, _)| *known == slot)?;
            Some(Owner::Tile {
                piece: layer.piece,
                map: layer.map.as_ref(),
                sheet: &layer.sheet,
                cell,
            })
        })
    }
}

/// The layer entity shapes are drawn on.
const SHAPES: i32 = 0;

/// What a thing is drawn as part of: the topmost thing it hangs from that is drawn on its layer,
/// that one's place in the order, and how many attachments lie between them.
#[derive(Clone, Copy)]
struct Part {
    whole: Entity,
    sort: f64,
    depth: u32,
}

/// What things on a layer that are attached to an entity are drawn as part of, for the entities
/// this extraction has asked about. Under parents that draw nothing on the layer, things sort by
/// their own places.
#[derive(Default)]
struct Parts(BTreeMap<i32, Climb<Option<Part>>>);

impl Parts {
    fn of(
        &mut self,
        page: &PublicationPage,
        game: crate::game::screen::published::PublishedView<'_>,
        standing: Standing<'_>,
        parent: Option<Entity>,
        layer: i32,
    ) -> Option<Part> {
        let tree = &game.state().hierarchy.tree;
        let part = |entity: Entity, above: Option<Option<Part>>| {
            if let Some(part) = above.flatten() {
                let depth = part.depth + 1;
                return Some(Part { depth, ..part });
            }
            let handle = game
                .presentation
                .published()
                .slots()
                .handle(entity.stable())?;
            let sprite = page.component::<Stored<Sprite>>(handle);
            let drawn = sprite.is_some_and(|sprite| sprite.0.layer == layer)
                || layer == SHAPES && page.component::<Stored<Shape2d>>(handle).is_some();
            drawn.then(|| Part {
                whole: entity,
                sort: -f64::from(
                    standing
                        .ends::<Transform2d>(handle, entity)
                        .now
                        .position
                        .y
                        .float(),
                ),
                depth: 1,
            })
        };
        self.0.entry(layer).or_default().answer(tree, parent?, part)
    }
}

struct TileRows {
    recipe: Option<(usize, Arc<Recipe>)>,
    layers: BTreeMap<LevelPiece, TileLayer>,
    revision: u64,
    free: Vec<u32>,
    capacity: u32,
    /// What to say of tiles that could not be drawn, once until all can be.
    notice: Option<String>,
    noticed: bool,
    #[cfg(all(test, target_os = "macos"))]
    built: usize,
}

struct TileLayer {
    #[cfg(feature = "dev")]
    cells: std::cell::OnceCell<Cells>,
    scene: usize,
    map: u128,
    origin: [u32; 2],
    sheet: String,
    revision: u64,
    rows: Vec<(u32, SpriteRow)>,
    /// Tiles left out because every slot was taken.
    refused: usize,
}

impl TileLayer {
    fn matches(&self, scene: usize, layer: &DrawnLayer<'_>) -> bool {
        self.scene == scene
            && self.map == layer.map
            && self.origin == layer.origin.f32().map(f32::to_bits)
            && self.sheet == layer.sheet
    }
}

impl Retained {
    pub(super) fn take_tile_notice(&mut self) -> Option<String> {
        self.tiles.notice.take()
    }
}

impl TileRows {
    fn new(start: u32, capacity: u32) -> Self {
        Self {
            recipe: None,
            layers: BTreeMap::new(),
            revision: 0,
            free: (start..start + capacity).rev().collect(),
            capacity,
            notice: None,
            noticed: false,
            #[cfg(all(test, target_os = "macos"))]
            built: 0,
        }
    }

    fn extract(
        &mut self,
        sink: &mut SpriteSink<'_>,
        game: crate::game::screen::published::PublishedView<'_>,
        assets: &AssetReader,
        patch: bool,
    ) {
        let state = game.state();
        #[cfg(all(test, target_os = "macos"))]
        {
            self.built = 0;
        }
        let unchanged = self.recipe.as_ref().is_some_and(|(scene, recipe)| {
            *scene == state.stage.scene && Arc::ptr_eq(recipe, &state.environment.level)
        });
        if !unchanged {
            self.refresh(sink, game, assets, patch);
            self.recipe = Some((state.stage.scene, Arc::clone(&state.environment.level)));
        }
        if !patch {
            for layer in self.layers.values() {
                for &(slot, row) in &layer.rows {
                    push_tile(sink, slot, row);
                }
            }
        }
    }

    fn refresh(
        &mut self,
        sink: &mut SpriteSink<'_>,
        game: crate::game::screen::published::PublishedView<'_>,
        assets: &AssetReader,
        patch: bool,
    ) {
        let state = game.state();
        let (set, _) = game.definition.program().level(state.stage.scene);
        let content = &game.definition.program().content;
        self.revision += 1;
        for (id, layer) in state.environment.level.drawn_layers(set) {
            if let Some(old) = self
                .layers
                .get_mut(&id)
                .filter(|old| old.refused == 0 && old.matches(state.stage.scene, &layer))
            {
                old.revision = self.revision;
            }
        }
        self.layers.retain(|_, layer| {
            if layer.revision == self.revision {
                return true;
            }
            for &(slot, _) in &layer.rows {
                sink.remove(slot);
                self.free.push(slot);
            }
            false
        });
        for (id, layer) in state.environment.level.drawn_layers(set) {
            self.layers.entry(id).or_insert_with(|| {
                #[cfg(all(test, target_os = "macos"))]
                {
                    self.built += 1;
                }
                let mut rows = Vec::new();
                let mut refused = 0;
                layer.visit(set, &content.tiles, |sheet, tile, at, size, top| {
                    let Some(tile) = assets
                        .catalog
                        .tiles
                        .get(sheet)
                        .and_then(|tiles| tiles.get(tile))
                    else {
                        return;
                    };
                    let frame = if top {
                        tile.top.as_ref().unwrap_or(&tile.fill)
                    } else {
                        &tile.fill
                    };
                    let pos = [f64::from(at.x.float()), f64::from(at.y.float())];
                    if let Some(mut row) = assets.frame(frame, pos) {
                        let Some(slot) = self.free.pop() else {
                            refused += 1;
                            return;
                        };
                        row.layer = -5;
                        row.scale = [size.float(); 2];
                        rows.push((slot, row));
                        if patch {
                            push_tile(sink, slot, row);
                        }
                    }
                });
                TileLayer {
                    #[cfg(feature = "dev")]
                    cells: std::cell::OnceCell::new(),
                    scene: state.stage.scene,
                    map: layer.map,
                    origin: layer.origin.f32().map(f32::to_bits),
                    sheet: layer.sheet.to_owned(),
                    revision: self.revision,
                    rows,
                    refused,
                }
            });
        }
        let refused: usize = self.layers.values().map(|layer| layer.refused).sum();
        if refused > 0 && !self.noticed {
            self.notice = Some(format!(
                "T0317: {refused} tiles past the scene's limit of {} were not drawn. Show fewer tiles at once, or increase Game::max_entities(..).",
                self.capacity
            ));
        }
        self.noticed = refused > 0;
    }
}

fn push_tile(sink: &mut SpriteSink<'_>, slot: u32, row: SpriteRow) {
    sink.push_pair(slot, 0, u128::from(slot), row, None);
}
