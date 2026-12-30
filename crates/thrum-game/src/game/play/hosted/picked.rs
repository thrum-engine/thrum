//! What an outstanding pixel query has to retain. The answer may arrive
//! after the presentation has advanced to another publication.
use super::{extraction, solids};
use crate::{
    Entity, Model, Shape2d, Sprite, SpriteAsset,
    data::Stored,
    definition::{material::Pattern, model::Solid, picture::Shape},
    ids::{location::Made, model::Name},
};
use std::sync::Arc;
use thrum_core::sim::PublicationPage;

/// What one thing that a frame function drew is.
#[derive(Clone, Debug)]
pub(super) struct Named {
    pub(super) kind: &'static str,
    /// Which shape, of those that a frame function draws in 2D.
    pub(super) shape: Option<&'static str>,
    pub(super) asset: Option<String>,
    /// The entity it was drawn on.
    pub(super) on: Option<Entity>,
    pub(super) made: Made,
}

impl Named {
    pub(super) fn plain(kind: &'static str) -> Self {
        Self {
            kind,
            shape: None,
            asset: None,
            on: None,
            made: Made::default(),
        }
    }
}

/// A light of the picture, in its own scene's units.
pub(super) struct Lamp {
    pub(super) entity: Option<Entity>,
    pub(super) made: Made,
    pub(super) at: [f32; 3],
    /// How strong it is where it stands, for an order among them.
    pub(super) strength: f32,
    pub(super) reach: f32,
}

/// Only the attributes named by a solid pick. Geometry, materials and
/// animation state can go back to their owners as soon as the pane is drawn.
#[derive(Clone, Copy)]
pub(super) enum Appearance {
    Asset(Name),
    Shape(&'static str, Option<Pattern>),
}

impl From<&Model> for Appearance {
    fn from(model: &Model) -> Self {
        let shape = match model.solid {
            Solid::Asset(asset) => return Self::Asset(asset.name),
            Solid::Cuboid => "cuboid",
            Solid::Sphere => "sphere",
            Solid::Capsule => "capsule",
            Solid::Cylinder => "cylinder",
            Solid::Cone => "cone",
            Solid::Made(ref made) => made.0.called(),
        };
        Self::Shape(shape, model.material.cover.laid().map(|laid| laid.pattern))
    }
}

pub(super) struct Slot {
    index: u32,
    pub(super) entity: Entity,
    pub(super) shape: Option<Shape>,
    pub(super) lamp: bool,
    pub(super) player: bool,
}

/// Store identities in the page's live slot order. No allocation depends on
/// the highest slot, and only slots with a model or sprite need an asset name.
#[derive(Default)]
pub(super) struct Slots {
    live: Vec<Slot>,
    models: Vec<(u32, Appearance)>,
    sprites: Vec<(u32, SpriteAsset)>,
}

fn at<T>(rows: &[(u32, T)], slot: u32) -> Option<&T> {
    let index = rows.binary_search_by_key(&slot, |&(index, _)| index).ok()?;
    Some(&rows[index].1)
}

impl Slots {
    pub(super) fn capture(page: &PublicationPage) -> Self {
        let models = page.bind::<Stored<Model>>();
        let sprites = page.bind::<Stored<Sprite>>();
        let shapes = page.bind::<Stored<Shape2d>>();
        let lamps = page.bind::<Stored<crate::Light3d>>();
        let players = page.bind::<Stored<crate::Player>>();
        let mut slots = Self {
            live: Vec::with_capacity(page.len()),
            ..Self::default()
        };
        page.visit(|handle, id| {
            let slot = handle.slot;
            slots.live.push(Slot {
                index: slot,
                entity: Entity(id.0),
                shape: shapes.current(handle).map(|shape| shape.0.shape),
                lamp: lamps.current(handle).is_some(),
                player: players.current(handle).is_some(),
            });
            if let Some(model) = models.current(handle) {
                slots.models.push((slot, Appearance::from(&model.0)));
            }
            if let Some(sprite) = sprites.current(handle) {
                slots.sprites.push((slot, sprite.0.asset));
            }
        });
        slots
    }

    pub(super) fn get(&self, slot: u32) -> Option<&Slot> {
        let index = self
            .live
            .binary_search_by_key(&slot, |row| row.index)
            .ok()?;
        self.live.get(index)
    }
    pub(super) fn model(&self, slot: u32) -> Option<Appearance> {
        at(&self.models, slot).copied()
    }
    pub(super) fn sprite(&self, slot: u32) -> Option<SpriteAsset> {
        at(&self.sprites, slot).copied()
    }
}

/// What a picture was drawn from, while a question about it is out.
pub(super) struct Names {
    pub(super) source: thrum_render::extract::SourceTick,
    pub(super) assets: Arc<std::collections::BTreeMap<u128, String>>,
    pub(super) slots: Slots,
    pub(super) tree: Arc<crate::entity::family::Tree>,
    pub(super) solids: Option<solids::Owners>,
    pub(super) sprites: extraction::Owners,
    pub(super) scene: &'static str,
    pub(super) ground: Made,
    pub(super) level: crate::level3d::Held,
    pub(super) tileset: Arc<crate::level::layout::TileLayout>,
    pub(super) tiles: Arc<crate::level::Recipe>,
    /// The rows of a 2D picture that are drawn anew for every picture: how many, and what they are.
    pub(super) listed: Vec<(usize, Named)>,
    pub(super) bursts: Vec<Named>,
    pub(super) ribbons: Vec<Named>,
    pub(super) decals: Vec<Named>,
    /// The interface's rows, in the same way.
    #[cfg(thrum_ui)]
    pub(super) interface: Vec<(usize, super::interface::Painted)>,
    pub(super) lamps: Vec<Lamp>,
    /// The requested pixel in the selected player's 2D world.
    pub(super) flat: Option<[f32; 3]>,
}

impl Names {
    /// The rows of the interface that are the game's. After them come the marks that tools have in
    /// the window, which a question looks through.
    #[cfg(thrum_ui)]
    pub(super) fn interface_rows(&self) -> Option<u32> {
        u32::try_from(self.interface.iter().map(|(rows, _)| rows).sum::<usize>()).ok()
    }

    #[cfg(not(thrum_ui))]
    #[expect(
        clippy::unused_self,
        reason = "a game with an interface counts its rows"
    )]
    pub(super) fn interface_rows(&self) -> Option<u32> {
        None
    }
}
