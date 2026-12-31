//! Mutable 3D level edits and edit-loan application.

use super::{
    Arc, Cache, Error, Feel, Held, Level3dEditLoan, LevelMut3d, LevelPiece, Made, Mark, Model,
    Origin, Piece, Placed, Recipe, Refuse, Result, SHARED_HEIGHTS, Solid, SolidLayer, Terrain,
    Transform3d, Vec3, Work, finite, full, noted, refused, refused_with,
};

impl LevelMut3d<'_> {
    pub(super) fn current(&self) -> &Recipe {
        self.edits.recipe.as_ref().unwrap_or(self.prior)
    }

    pub(super) fn coded(&mut self) -> usize {
        if let Some(count) = self.edits.coded {
            return count;
        }
        let count = self
            .current()
            .pieces
            .iter()
            .filter(|piece| piece.coded())
            .count();
        self.edits.coded = Some(count);
        count
    }

    pub(super) fn recipe(&mut self) -> &mut Recipe {
        self.edits.recipe.get_or_insert_with(|| self.prior.clone())
    }

    /// Take another level's place, names and all.
    #[cfg(feature = "dev")]
    pub(crate) fn become_level(&mut self, level: Recipe) {
        self.edits.stages.clear();
        self.edits.recipe = Some(level);
        self.edits.coded = None;
    }

    #[cfg_attr(feature = "dev", track_caller)]
    pub(super) fn refuse(&self, error: Error) {
        self.requests.refuse(error.here());
    }

    #[cfg_attr(feature = "dev", track_caller)]
    pub(super) fn full(&self, what: &str) {
        self.refuse(full(self.limit, what));
    }

    #[cfg_attr(feature = "dev", track_caller)]
    pub(super) fn push(&mut self, solid: Solid, feel: Feel) -> LevelPiece {
        self.insert(solid, feel, false)
    }

    #[cfg_attr(feature = "dev", track_caller)]
    pub(super) fn insert(&mut self, solid: Solid, feel: Feel, replace: bool) -> LevelPiece {
        if let Some(why) = feel.fault() {
            self.refuse(refused_with("piece", why, Feel::FIX));
            return LevelPiece(0);
        }
        let used = if replace { 0 } else { self.coded() };
        if used >= self.limit {
            self.full("piece slots");
            return LevelPiece(0);
        }
        let Some(next) = self.current().next.checked_add(1) else {
            self.refuse(exhausted());
            return LevelPiece(0);
        };
        if replace {
            self.clear();
        }
        self.edits.coded = Some(used + 1);
        let recipe = self.recipe();
        recipe.next = next;
        let id = LevelPiece(next);
        let made = Origin::from(Made::here());
        recipe.pieces.push(Piece {
            id,
            solid,
            made,
            feel,
            from: None,
        });
        id
    }

    /// Add a model that is drawn and solid, by its real shape. The layer says how slippery and how
    /// bouncy it is, as `TRACK.friction(0.02)`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const SOLID: Layer = Layer::new("solid");
    /// fn ramp(mut level: LevelMut3d) -> LevelPiece {
    ///     let slope = Transform3d::at(0, 1, -6).facing(vec3(0, 1, -3));
    ///     level.add(Model::cuboid(3, 0.2, 8).material(Color::GREY), slope, SOLID)
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn add(
        &mut self,
        model: Model,
        pose: impl Into<Transform3d>,
        layer: impl Into<SolidLayer>,
    ) -> LevelPiece {
        let SolidLayer { layer, feel } = layer.into();
        self.push(Solid::Model(model, pose.into(), Some(layer)), feel)
    }

    /// Add a model that is drawn and not solid.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn bush(mut level: LevelMut3d) -> LevelPiece {
    ///     level.place(Model::sphere(0.6).material(Color::hex(0x4f7a3a)), vec3(4, 0.4, 2))
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn place(&mut self, model: Model, pose: impl Into<Transform3d>) -> LevelPiece {
        let pose = pose.into();
        if let Some(fault) = Placed::new(&model, pose).fault() {
            self.refuse(refused("model", fault.to_owned()));
            return LevelPiece(0);
        }
        self.push(Solid::Model(model, pose, None), Feel::default())
    }

    /// Add a box that is solid and not drawn, by its centre and full size.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const EDGE: Layer = Layer::new("edge");
    /// fn fence(mut level: LevelMut3d) -> LevelPiece {
    ///     level.add_box(vec3(0, 5, -20), vec3(40, 10, 1), EDGE)
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn add_box(
        &mut self,
        center: Vec3,
        size: Vec3,
        layer: impl Into<SolidLayer>,
    ) -> LevelPiece {
        let SolidLayer { layer, feel } = layer.into();
        self.push(Solid::Box(center, size, layer), feel)
    }

    /// Replace the level with a terrain, drawn and solid. Pour water and plant after it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// fn hill(mut level: LevelMut3d) {
    ///     level.load(&Terrain::from_heights([[0, 0, 0], [0, 2, 0], [0, 0, 0]], 8), GROUND);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn load(&mut self, terrain: &Terrain, layer: impl Into<SolidLayer>) -> LevelPiece {
        let prior = self.prior.next;
        let mut staged = self.edits.recipe.iter().flat_map(|recipe| &recipe.pieces);
        let laid = staged.find_map(|piece| {
            Some(match &piece.solid {
                _ if piece.id.0 <= prior => return None,
                Solid::Water(_) => (
                    "level water",
                    "load clears the level, and this rule has already poured water into it",
                    "Load the terrain first, and pour after it.",
                ),
                Solid::Plants(_) => (
                    "level plants",
                    "load clears the level, and this rule has already planted on it",
                    "Load the terrain first, and plant after it.",
                ),
                _ => return None,
            })
        });
        if let Some((object, reason, fix)) = laid {
            self.refuse(Error::refused("T0622", object, reason, fix));
            return LevelPiece(0);
        }
        let (width, depth) = terrain.size();
        if self.shared && width * depth > SHARED_HEIGHTS {
            self.refuse(refused_with(
                "terrain",
                format!("heights: {width} by {depth} are too many to send to a player who joins"),
                "Use at most 1,000 by 1,000 heights in a multiplayer game, further apart.",
            ));
            return LevelPiece(0);
        }
        let SolidLayer { layer, feel } = layer.into();
        self.insert(Solid::Terrain(terrain.clone(), layer), feel, true)
    }

    /// Name a place. A mark can name several, and setting one where it already is does nothing.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const SHRINE: Mark = Mark::new("shrine");
    /// fn site(mut level: LevelMut3d) { level.set_mark(SHRINE, vec3(12, 0, -4)); }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn set_mark(&mut self, mark: Mark, point: Vec3) {
        if !finite(point) {
            self.refuse(refused("mark", format!("point: {point:?} is not a place")));
            return;
        }
        let recipe = self.current();
        if recipe.marks.contains(&(mark, point)) {
            return;
        }
        if recipe.marks.len() >= self.limit {
            self.full("mark slots");
            return;
        }
        self.recipe().marks.push((mark, point));
    }

    /// Remove a live piece once. The recipe slot is immediately reusable.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn open(mut level: LevelMut3d, gate: LevelPiece) -> bool { level.remove(gate) }
    /// ```
    pub fn remove(&mut self, piece: LevelPiece) -> bool {
        let Some(index) = self
            .current()
            .pieces
            .iter()
            .position(|entry| entry.id == piece)
        else {
            return false;
        };
        let removed = self.recipe().pieces.remove(index);
        if removed.coded()
            && let Some(count) = &mut self.edits.coded
        {
            *count -= 1;
        }
        self.edits.stages.retain(|(id, _)| *id != piece);
        true
    }

    /// Clear the terrain, pieces and marks from the level. The scene's own ground stays, and what
    /// its level file brought.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn empty(mut level: LevelMut3d) { level.clear(); }
    /// ```
    pub fn clear(&mut self) {
        if let Some(recipe) = &mut self.edits.recipe {
            recipe.pieces.retain(|piece| !piece.coded());
            recipe.marks.clear();
        } else {
            self.edits.recipe = Some(Recipe {
                next: self.prior.next,
                pieces: self
                    .prior
                    .pieces
                    .iter()
                    .filter(|piece| !piece.coded())
                    .cloned()
                    .collect(),
                marks: Vec::new(),
            });
        }
        self.edits.coded = Some(0);
        self.edits.stages.clear();
    }
}

#[cfg_attr(feature = "dev", track_caller)]
pub(super) fn exhausted() -> Error {
    Error::invalid("level piece", "piece handles are exhausted")
}

impl Level3dEditLoan {
    pub(crate) fn prepare(&mut self, tick: u64, executor: thrum_core::sim::Executor) {
        self.executor = executor;
        self.edits.recipe = None;
        self.edits.coded = None;
        self.edits.stages.clear();
        self.tick = tick;
    }

    pub(crate) fn view<'t>(
        &'t mut self,
        held: &'t Held,
        limit: usize,
        shared: bool,
        requests: &'t dyn Refuse,
    ) -> LevelMut3d<'t> {
        LevelMut3d {
            edits: &mut self.edits,
            prior: &held.recipe,
            limit,
            shared,
            requests,
        }
    }

    pub(crate) fn replacement(
        &mut self,
        before: &Held,
        cache: &mut Cache,
        notes: &noted::Notes,
    ) -> Result<Option<Held>> {
        let Some(recipe) = self.edits.recipe.take() else {
            return Ok(None);
        };
        if recipe == *before.recipe {
            return Ok(None);
        }
        let held = &before.recipe;
        let prior = &before.built;
        let built = if recipe.pieces == held.pieces {
            Arc::clone(prior)
        } else {
            notes.time(
                Work::Load,
                || noted::LEVEL.into(),
                || {
                    if let Some(terrain) = recipe.loaded() {
                        terrain.check()?;
                        terrain.land().prepare(self.executor);
                    }
                    cache.build(&recipe, prior)
                },
            )?
        };
        let recipe = Arc::new(recipe);
        if !Arc::ptr_eq(&built, prior) {
            if held.used() {
                cache.retain_tick(self.tick, held, prior);
            }
            cache.retain_tick(self.tick, &recipe, &built);
        }
        let mut after = Held {
            recipe,
            built,
            stages: None,
        };
        after.carry_stages(before)?;
        Ok(Some(after))
    }

    pub(crate) fn apply_stages(&mut self, held: &mut Held) -> Result {
        for (lake, stage) in self.edits.stages.drain(..) {
            held.move_lake(lake, stage)?;
        }
        Ok(())
    }
}
