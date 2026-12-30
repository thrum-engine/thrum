use crate::{Mark, Placed};
use std::sync::Arc;

use crate::level::layout::TileLayout;

#[cfg(feature = "multiplayer")]
use crate::{Data, Layer, space::material::Feel};
use crate::{
    Num, Prefab, Result, SolidLayer, Spawn,
    execution::{Invocation, ReadFunction},
    ids::location::Made,
    rule::{RuleNames, RuleOrigin},
};

#[cfg(feature = "multiplayer")]
#[derive(Data)]
#[thrum_schema("thrum::__internal::level::MatchGlyph", "level::tiles")]
pub(crate) struct MatchGlyph {
    code: u32,
    solid: Option<(Layer, bool, Feel)>,
    mark: Option<Mark>,
    spawn_prefab: Option<u128>,
}

/// The scene's meaning for each glyph, with its default drawing sheet.
///
/// ```
/// use thrum::prelude::*;
/// let set = Tileset::new("stone").solid('#', Layer::new("terrain")).marks('@', Mark::new("start"));
/// Scene::<()>::default().tiles(set);
/// ```
#[derive(Default)]
pub struct Tileset {
    layout: Arc<TileLayout>,
    callbacks: Vec<GlyphSpawn>,
}

impl Tileset {
    pub(crate) fn layout(&self) -> &Arc<TileLayout> {
        &self.layout
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.layout.is_empty()
    }

    // The ordered glyph recipe includes what rules can encounter, not the
    // chosen sheet or picture used to draw it.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_glyphs(
        &self,
    ) -> impl ExactSizeIterator<Item = (MatchGlyph, Option<&'static str>)> + '_ {
        use crate::level::layout::Declaration;
        self.layout.declarations().map(
            |Declaration {
                 code,
                 solid,
                 mark,
                 slot,
             }| {
                let callback = slot.map(|at| &self.callbacks[at]);
                (
                    MatchGlyph {
                        code: u32::from(code),
                        solid: solid.map(|(solid, one_way)| (solid.layer, one_way, solid.feel)),
                        mark,
                        spawn_prefab: callback.and_then(|spawn| spawn.prefab),
                    },
                    callback.map(|spawn| spawn.invoke.name),
                )
            },
        )
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_tile_size(&self) -> Num {
        self.layout.tile_size()
    }

    /// Select the default drawing sheet by its stable asset name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone");
    /// ```
    pub fn new(sheet: impl Into<String>) -> Self {
        Self {
            layout: Arc::new(TileLayout::new(sheet.into())),
            callbacks: Vec::new(),
        }
    }

    /// Set the side length of a tile in world units.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone").tile_size(2);
    /// ```
    pub fn tile_size(mut self, size: impl Into<Num>) -> Self {
        Arc::make_mut(&mut self.layout).set_size(size.into());
        self
    }

    /// Put a solid tile on the given layer, which says how slippery and how bouncy it is, as
    /// `WALLS.friction(0.02)`.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone").solid('#', Layer::new("walls"));
    /// ```
    pub fn solid(mut self, glyph: char, layer: impl Into<SolidLayer>) -> Self {
        Arc::make_mut(&mut self.layout).set_solid(glyph, layer.into(), false);
        self
    }

    /// Put a platform on the given layer that only blocks from above.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone").one_way('=', Layer::new("platforms"));
    /// ```
    pub fn one_way(mut self, glyph: char, layer: impl Into<SolidLayer>) -> Self {
        Arc::make_mut(&mut self.layout).set_solid(glyph, layer.into(), true);
        self
    }

    /// Name the centre of each occurrence of this glyph.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone").marks('@', Mark::new("start"));
    /// ```
    pub fn marks(mut self, glyph: char, mark: Mark) -> Self {
        Arc::make_mut(&mut self.layout).set_mark(glyph, mark);
        self
    }

    /// Draw the named tile at each occurrence of this glyph.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone").draws(':', "vine");
    /// ```
    pub fn draws(mut self, glyph: char, tile: impl Into<String>) -> Self {
        Arc::make_mut(&mut self.layout).set_tile(glyph, tile.into());
        self
    }

    /// Spawn a prefab or call a read-only spawn function at each occurrence.
    #[must_use]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn coin(placed: Placed) -> impl Spawn { (Transform2d::at(placed.at.x, placed.at.y),) }
    /// let _set = Tileset::new("stone").spawns('o', coin);
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn spawns<M>(mut self, glyph: char, spawn: impl TileSpawn<M>) -> Self {
        let callback = GlyphSpawn {
            made: Made::here(),
            ..spawn.prepare()
        };
        let next = self.callbacks.len();
        let at = Arc::make_mut(&mut self.layout).assign(glyph, next);
        if at == next {
            self.callbacks.push(callback);
        } else {
            self.callbacks[at] = callback;
        }
        self
    }

    pub(crate) fn names(&self, glyph: char) -> bool {
        self.layout.names(glyph)
    }

    pub(crate) fn validate(&self) -> Result {
        self.layout.validate()
    }

    pub(crate) fn callbacks(&self) -> impl Iterator<Item = &GlyphSpawn> {
        // Registration order follows the glyphs even when declarations
        // arrive out of order or a later declaration replaces a callback.
        self.layout.spawns().map(|at| &self.callbacks[at])
    }

    pub(crate) fn callback(&self, glyph: char) -> &GlyphSpawn {
        let at = self.layout.spawn(glyph).expect("glyph spawn was staged");
        &self.callbacks[at]
    }
}

#[doc(hidden)]
///
/// ```
/// use thrum::__derive::{GlyphSpawn, TileSpawn};
/// let _: GlyphSpawn = (|| ()).prepare();
/// ```
pub trait TileSpawn<M> {
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::{GlyphSpawn, TileSpawn};
    /// let _: GlyphSpawn = (|| ()).prepare();
    /// ```
    fn prepare(self) -> GlyphSpawn;
}

impl<F, M, O: Spawn> TileSpawn<(M, O)> for F
where
    F: ReadFunction<M, O>,
{
    fn prepare(self) -> GlyphSpawn {
        GlyphSpawn::new(self.schedule(), None)
    }
}

impl TileSpawn<()> for Prefab {
    fn prepare(self) -> GlyphSpawn {
        use super::ScheduledFunction;
        GlyphSpawn::new(
            (move |placed: Placed| self.at_point(placed.at)).schedule(),
            Some(self.kept_key()),
        )
    }
}

#[doc(hidden)]
///
/// ```
/// use thrum::__derive::{GlyphSpawn, TileSpawn};
/// let _: GlyphSpawn = (|| ()).prepare();
/// ```
pub struct GlyphSpawn {
    pub(crate) invoke: Invocation<()>,
    prefab: Option<u128>,
    /// Where the tile set was given it.
    #[cfg_attr(
        not(feature = "dev"),
        expect(dead_code, reason = "a dev build names it")
    )]
    pub(crate) made: Made,
}

impl GlyphSpawn {
    fn new<O: Spawn>(source: Invocation<O>, prefab: Option<u128>) -> Self {
        let Invocation {
            name,
            mut signature,
            stream,
            identity,
            invoke,
        } = source;
        signature.include_spatial(O::needs_spatial_set());
        let invoke = Invocation {
            name,
            signature,
            stream,
            identity,
            invoke: Box::new(move |context, parts, mode| {
                let spawn = invoke(context, parts, mode)?;
                context.changes.spawn(spawn);
                Ok(())
            }),
        };
        Self {
            invoke,
            prefab,
            made: Made::default(),
        }
    }

    pub(crate) fn register(
        &self,
        names: &mut RuleNames,
        origin: RuleOrigin,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        let function = &self.invoke;
        function
            .signature
            .validate_route(function.name, "glyph spawn")?;
        if let Some(module) = module
            && self.prefab.is_none()
        {
            function.check_module(module, "Tileset::spawns")?;
        }
        function.register(names, origin)
    }
}

#[cfg(test)]
mod tests;
