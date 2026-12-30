use super::{placement::Placed, tilemap::Mark};
use std::sync::Arc;

use super::layout::{Glyph, TileLayout};

#[cfg(feature = "multiplayer")]
use crate::{Data, Layer, space::material::Feel};
use crate::{
    Error, Num, Prefab, Result, SolidLayer, Spawn,
    ids::location::Made,
    rule::{Invocation, ReadFunction, RuleNames, RuleOrigin},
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

    fn glyph(&mut self, glyph: char) -> &mut Glyph {
        Arc::make_mut(&mut self.layout)
            .glyphs
            .entry(glyph)
            .or_default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.layout.glyphs.is_empty()
    }

    // The ordered glyph recipe includes what rules can encounter, not the
    // chosen sheet or picture used to draw it.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_glyphs(
        &self,
    ) -> impl ExactSizeIterator<Item = (MatchGlyph, Option<&'static str>)> + '_ {
        self.layout.glyphs.iter().map(|(&code, glyph)| {
            let callback = glyph.spawn.map(|at| &self.callbacks[at]);
            (
                MatchGlyph {
                    code: u32::from(code),
                    solid: glyph
                        .solid
                        .map(|(solid, one_way)| (solid.layer, one_way, solid.feel)),
                    mark: glyph.mark,
                    spawn_prefab: callback.and_then(|spawn| spawn.prefab),
                },
                callback.map(|spawn| spawn.invoke.name),
            )
        })
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_tile_size(&self) -> Num {
        self.layout.size
    }

    /// Select the default drawing sheet by its stable asset name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _set = Tileset::new("stone");
    /// ```
    pub fn new(sheet: impl Into<String>) -> Self {
        Self {
            layout: Arc::new(TileLayout {
                sheet: sheet.into(),
                ..TileLayout::default()
            }),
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
        Arc::make_mut(&mut self.layout).size = size.into();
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
        self.glyph(glyph).solid = Some((layer.into(), false));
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
        self.glyph(glyph).solid = Some((layer.into(), true));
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
        self.glyph(glyph).mark = Some(mark);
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
        self.glyph(glyph).tile = Some(tile.into());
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
        let meaning = self.glyph(glyph);
        if let Some(at) = meaning.spawn {
            self.callbacks[at] = callback;
        } else {
            meaning.spawn = Some(next);
            self.callbacks.push(callback);
        }
        self
    }

    pub(crate) fn names(&self, glyph: char) -> bool {
        self.layout.glyphs.contains_key(&glyph)
    }

    pub(crate) fn validate(&self) -> Result {
        if self.layout.size <= 0
            || !thrum_core::profile::StateEncode::is_finite(&self.layout.size.0)
        {
            return Err(Error::invalid(
                "tile size",
                "use a finite positive tile size",
            ));
        }
        if self.layout.glyphs.contains_key(&' ') {
            return Err(Error::invalid("tileset", "a space must stay empty"));
        }
        Ok(())
    }

    pub(crate) fn callbacks(&self) -> impl Iterator<Item = &GlyphSpawn> {
        // Registration order follows the glyphs even when declarations
        // arrive out of order or a later declaration replaces a callback.
        self.layout
            .glyphs
            .values()
            .filter_map(|glyph| glyph.spawn.map(|at| &self.callbacks[at]))
    }

    pub(crate) fn callback(&self, glyph: char) -> &GlyphSpawn {
        let at = self.layout.glyphs[&glyph]
            .spawn
            .expect("glyph spawn was staged");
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
        use crate::__derive::ScheduledFunction;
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
            signature,
            stream,
            identity,
            invoke,
        } = source;
        let invoke = Invocation {
            name,
            signature,
            stream,
            identity,
            invoke: Box::new(move |context, parts| {
                let spawn = invoke(context, parts)?;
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
        names.register(function, origin)
    }
}

#[cfg(test)]
mod tests;
