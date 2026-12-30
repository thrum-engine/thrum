//! Resolve recipe pieces before passing their footprints and planting order
//! to the geometry code.

use super::{
    Level3d, LevelMut3d, Recipe, Solid,
    invalid::refused_with,
    plants::{Footprint, Plants, Wood, no_ground},
    water::{GroundPoint, Water, WaterAt},
};
use crate::{LevelPiece, Num, Transform3d, space::material::Feel};

fn footprints(recipe: &Recipe) -> impl Iterator<Item = Footprint> {
    recipe.pieces.iter().filter_map(|piece| match &piece.solid {
        Solid::Box(centre, size, _) => Some(Footprint::block(*centre, *size)),
        Solid::Model(model, pose, Some(_)) => Some(Footprint::model(model, *pose)),
        _ => None,
    })
}

impl Level3d<'_> {
    /// The water at a place, or nothing on dry land. What is above or under the surface makes no
    /// difference.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn drift(level: Level3d, mut leaves: Query<&mut Transform3d, With<Player>>, tick: Tick) {
    ///     for at in &mut leaves {
    ///         if let Some(water) = level.water(at.position) {
    ///             at.position += water.flow * tick.dt();
    ///             at.position.y = water.height;
    ///         }
    ///     }
    /// }
    /// ```
    pub fn water(&self, place: impl Into<GroundPoint>) -> Option<WaterAt> {
        let place = place.into();
        self.built
            .flooded
            .as_ref()?
            .water_at([place.x, place.z], self.stages)
    }
}

impl LevelMut3d<'_> {
    /// Move a lake's still surface at the end of this rule. Use the piece returned by
    /// [pour](Self::pour). Each of up to 64 lakes has its own height. A surface at or
    /// below the bottom dries the lake. A missing lake, a river or a height at or
    /// above the brim refuses the edit. The survey and terrain stay in place.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn lower(mut level: LevelMut3d, lake: LevelPiece) {
    ///     level.set_height(lake, -1.5);
    /// }
    /// ```
    pub fn set_height(&mut self, lake: LevelPiece, y: impl Into<Num>) {
        self.edits.stages.push((lake, y.into()));
    }

    /// Pour a lake or a river. The level needs a terrain for it to lie on, so
    /// [`load`](Self::load) that first. The ground is cut to hold the water, and closes when the
    /// piece is removed.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// fn build(mut level: LevelMut3d) {
    ///     level.load(&Terrain::flat(128), GROUND);
    ///     level.pour(Water::lake((0, 0)).dug(20, 3));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn pour(&mut self, water: Water) -> LevelPiece {
        if let Some(fault) = water.fault() {
            self.refuse(water.refused(fault));
            return LevelPiece(0);
        }
        self.push(Solid::Water(water), Feel::default())
    }
}

impl Level3d<'_> {
    /// Where such plants would stand if they were planted now, each turned and sized as it would be.
    /// Nothing is planted: spawn a tree at each, and a rule can fell it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)]
    /// struct Tree { wood: u8 }
    /// fn pine() -> Model { Model::cone(1.6, 7).standing().material(Color::hex(0x2f5d3a)) }
    /// fn fellable(level: Level3d, mut entities: Entities) {
    ///     for place in level.scatter(Plants::of(pine()).apart(12)) {
    ///         entities.spawn((place, pine(), Tree { wood: 3 }));
    ///     }
    /// }
    /// ```
    pub fn scatter(&self, plants: Plants) -> impl Iterator<Item = Transform3d> + use<> {
        let plants = plants.keeping_off(footprints(self.recipe));
        let places = || {
            if let Some((fault, fix)) = plants.fault() {
                return Err(refused_with("plants", fault, fix));
            }
            let ground = self.built.ground(self.recipe).ok_or_else(no_ground)?;
            Wood::of(
                &plants,
                ground,
                self.built.flooded.as_deref(),
                &self.built.woods,
            )
        };
        let places = match places() {
            Ok(wood) => wood.into_places(),
            Err(error) => {
                self.refuse(error);
                Vec::new()
            }
        };
        places.into_iter()
    }
}

impl LevelMut3d<'_> {
    /// Scatter plants over the terrain, all as one piece. They keep off every other solid piece that
    /// stands by now, so plant after the cabin. Nothing added or removed later moves one, but water
    /// poured over them takes them away. A level needs a [`Terrain`](crate::Terrain) for them to stand on.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// fn grow(mut level: LevelMut3d) {
    ///     let pine = Model::cone(1.6, 7).standing().material(Color::hex(0x2f5d3a));
    ///     level.plant(Plants::of(pine).apart(7).solid(0.3, GROUND));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn plant(&mut self, plants: Plants) -> LevelPiece {
        let mut plants = plants.keeping_off(footprints(self.current()));
        let feel = plants.take_feel();
        if let Some((fault, fix)) = plants.fault() {
            self.refuse(refused_with("plants", fault, fix));
            return LevelPiece(0);
        }
        self.push(Solid::Plants(plants), feel)
    }
}
