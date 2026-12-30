//! A model and its immutable recipe, as stored in the world and published to each viewer.
#[cfg(not(thrum_flat))]
use crate::Collider3d;
use crate::{
    Angle, Color, Component, Data, Material, Num, Rot3, Tick, Vec3,
    definition::clip::{ModelAsset, Play, Played},
    vec3,
};
pub(crate) mod shape;
use shape::{Made, Stance};

#[derive(Data)]
#[thrum_schema("thrum::__internal::model::Solid", "frame::model")]
pub(crate) enum Solid {
    Cuboid,
    Sphere,
    Capsule,
    Cylinder,
    Cone,
    Asset(ModelAsset),
    Made(Made),
}

/// A 3D shape, or a model from the game's `assets/` folder, that an entity shows at its
/// `Transform3d`, in metres.
///
/// The transform is at a shape's centre and at the origin of a model's own file, or at the middle
/// of either's foot with [`standing`](Self::standing). A shape with no size on one axis shows
/// nothing.
///
/// ```
/// use thrum::prelude::*;
/// fn stage(mut entities: Entities) {
///     entities.spawn((
///         Transform3d::at(0, 1, 0),
///         Model::cuboid(2, 1, 2).material(Material::metal(Color::GOLD)),
///     ));
/// }
/// ```
#[derive(Component)]
#[component(shared)]
#[thrum_schema("thrum::Model", "frame::model")]
pub struct Model {
    pub(crate) solid: Solid,
    pub(crate) size: Vec3,
    pub(crate) stance: Stance,
    /// How far the shape is turned from its own ahead to its entity's.
    pub(crate) turn: Angle,
    /// What the shape is made of. A rule can change it at any tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn burn(model: &mut Model) { model.material = Material::glowing(Color::hex(0xff7a30)); }
    /// ```
    pub material: Material,
    /// What an asset's model plays.
    pub(crate) played: Option<Played>,
}

impl Model {
    fn solid(solid: Solid, size: Vec3) -> Self {
        Self {
            solid,
            size,
            stance: Stance::default(),
            turn: Angle::ZERO,
            material: Material::matte(Color::WHITE),
            played: None,
        }
    }

    /// A model from the game's `assets/` folder, in its own materials and at its own size. It
    /// stands still until [`play`](Self::play) or [`playing`](Self::playing) names a clip.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub mod props { pub const CRATE: thrum::ModelAsset =
    /// #     thrum::ModelAsset::new("props/crate", [-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]); } }
    /// let _crate = (Transform3d::at(2, 0, -3), Model::new(art::props::CRATE));
    /// ```
    pub fn new(asset: ModelAsset) -> Self {
        Self {
            material: Material::own(Color::WHITE),
            ..Self::solid(Solid::Asset(asset), asset.size())
        }
    }

    fn round(solid: Solid, radius: Num, height: Num) -> Self {
        Self::solid(solid, vec3(radius * 2, height, radius * 2))
    }

    /// A box by its width, height and depth.
    ///
    /// ```
    /// let _crate = thrum::Model::cuboid(1, 1, 1);
    /// ```
    pub fn cuboid(width: impl Into<Num>, height: impl Into<Num>, depth: impl Into<Num>) -> Self {
        Self::solid(Solid::Cuboid, vec3(width, height, depth))
    }

    /// A ball by its radius.
    ///
    /// ```
    /// let _ball = thrum::Model::sphere(0.5);
    /// ```
    pub fn sphere(radius: impl Into<Num>) -> Self {
        let radius = radius.into();
        Self::round(Solid::Sphere, radius, radius * 2)
    }

    /// A ball drawn out to a width, height and depth, such as a head, a pebble or a flame.
    ///
    /// ```
    /// let _egg = thrum::Model::ellipsoid(0.05, 0.07, 0.05);
    /// ```
    pub fn ellipsoid(width: impl Into<Num>, height: impl Into<Num>, depth: impl Into<Num>) -> Self {
        Self::solid(Solid::Sphere, vec3(width, height, depth))
    }

    /// An upright capsule by its radius and full height, round caps included. A height under
    /// twice the radius shows a ball.
    ///
    /// ```
    /// let _person = thrum::Model::capsule(0.4, 1.8);
    /// ```
    pub fn capsule(radius: impl Into<Num>, height: impl Into<Num>) -> Self {
        let radius = radius.into();
        Self::round(Solid::Capsule, radius, height.into().max(radius * 2))
    }

    /// An upright cylinder by its radius and height.
    ///
    /// ```
    /// let _trunk = thrum::Model::cylinder(0.3, 2);
    /// ```
    pub fn cylinder(radius: impl Into<Num>, height: impl Into<Num>) -> Self {
        Self::round(Solid::Cylinder, radius.into(), height.into())
    }

    /// An upright cone by the radius of its foot and its height, with its point at the top.
    ///
    /// ```
    /// let _tent = thrum::Model::cone(1.5, 2);
    /// ```
    pub fn cone(radius: impl Into<Num>, height: impl Into<Num>) -> Self {
        Self::round(Solid::Cone, radius.into(), height.into())
    }

    /// Put the transform at the middle of the model's foot instead of at its centre or its
    /// file's origin, so a model at height zero stands on the ground and grows upward from it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _tree = (Transform3d::ORIGIN, Model::cone(1, 3).standing());
    /// ```
    #[must_use]
    pub const fn standing(mut self) -> Self {
        self.stance.standing = true;
        self
    }

    /// Make it only as solid as the box around it, where a level holds it and in its
    /// [`collider`](Self::collider). Without this a model from a file and a made shape are as solid as
    /// they look.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const SHELF: ModelAsset = ModelAsset::new("shelf", [-1.0, 0.0, -0.2], [1.0, 2.0, 0.2]);
    /// // Nothing is to fall between its boards.
    /// let shelf = Model::new(SHELF).as_box();
    /// assert_eq!(shelf.collider(), Collider3d::cuboid(2, 2, 0.4).standing());
    /// ```
    #[must_use]
    pub fn as_box(&self) -> Self {
        let mut boxed = self.clone();
        boxed.stance.boxed = true;
        boxed
    }

    /// Turn the model about its own upright axis on its entity, to the left for a positive angle.
    /// An entity's ahead is `-z`, and so is its model's: this turns a file made to face another
    /// way. A [`Figure`](crate::Figure) finds the front of its file by itself and leaves this out.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const DUCK: ModelAsset = ModelAsset::new("duck", [-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    /// // Its file faces +z, as many do.
    /// let _duck = Model::new(DUCK).turned_y(Angle::degrees(180));
    /// ```
    #[must_use]
    pub const fn turned_y(mut self, angle: Angle) -> Self {
        self.turn = angle;
        self
    }

    /// Stretch the model to a width, height and depth, on its own axes before any turn.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const PLANK: ModelAsset = ModelAsset::new("plank", [0.0; 3], [2.0, 0.1, 0.3]);
    /// let _shelf = Model::new(PLANK).size(3, 0.1, 0.3);
    /// ```
    #[must_use]
    pub fn size(
        mut self,
        width: impl Into<Num>,
        height: impl Into<Num>,
        depth: impl Into<Num>,
    ) -> Self {
        self.size = vec3(width, height, depth);
        self
    }

    /// Grow or shrink the whole model until it is this tall.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const OAK: ModelAsset = ModelAsset::new("oak", [-2.0, 0.0, -2.0], [2.0, 5.0, 2.0]);
    /// let _sapling = Model::new(OAK).height(1.5);
    /// ```
    #[must_use]
    pub fn height(mut self, height: impl Into<Num>) -> Self {
        if self.size.y > 0 {
            self.size = self.size * (height.into() / self.size.y);
        }
        self
    }

    /// Begin with a clip that has played since the game's clock started, as a flag's or a
    /// mill's does. For one that starts at some moment, use [`play`](Self::play).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const MILL: ModelAsset = ModelAsset::new("mill", [-2.0, 0.0, -2.0], [2.0, 5.0, 2.0]);
    /// # const TURN: ModelClip = ModelClip::new("mill", "Turn", 4.0);
    /// let _mill = Model::new(MILL).playing(TURN.speed(0.5));
    /// ```
    #[must_use]
    pub fn playing(mut self, play: impl Into<Play>) -> Self {
        self.played = Some(Played::since_the_start(play.into()));
        self
    }

    /// Play a clip from this tick on, blending out of the clip before it. A clip that plays
    /// already goes on, at a new speed if that changed, so a rule can say in every tick what
    /// should play. One played [`once`](crate::ModelClip::once) holds its end for the same reason: play it
    /// again with [`restart`](crate::ModelClip::restart).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const IDLE: ModelClip = ModelClip::new("fox", "Idle", 2.0);
    /// # const RUN: ModelClip = ModelClip::new("fox", "Run", 0.8);
    /// #[derive(Component)] struct Fox { speed: Num }
    /// fn gaits(mut foxes: Query<(&Fox, &mut Model)>, tick: Tick) {
    ///     for (fox, mut model) in &mut foxes {
    ///         if fox.speed > 0.1 {
    ///             model.play(RUN.speed(fox.speed / 4), tick);
    ///         } else {
    ///             model.play(IDLE, tick);
    ///         }
    ///     }
    /// }
    /// ```
    pub fn play(&mut self, play: impl Into<Play>, tick: Tick) {
        Played::play(&mut self.played, play.into(), tick);
    }

    /// Stop playing and stand as the model's file has it at rest.
    ///
    /// ```
    /// fn park(cart: &mut thrum::Model) { cart.rest(); }
    /// ```
    pub fn rest(&mut self) {
        self.played = None;
    }

    /// Whether a clip played [`once`](crate::ModelClip::once) has come to its end.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const IDLE: ModelClip = ModelClip::new("fox", "Idle", 2.0);
    /// fn after_the_bite(fox: &mut Model, tick: Tick) {
    ///     if fox.finished(tick) { fox.play(IDLE, tick); }
    /// }
    /// ```
    pub fn finished(&self, tick: Tick) -> bool {
        self.played.is_some_and(|played| played.finished(tick))
    }

    /// A collider that fits the model where it is drawn, for a body that moves and for the rays,
    /// moves and queries that meet it. A ball, a capsule and a box have their own shape, and a made
    /// shape has up to eight solids that follow it. A model of a file has the hulls that the tool
    /// worked out from it, at most eight, so a barrel rolls and a chair stands on its legs.
    /// [`as_box`](Self::as_box) gives it the box around it, which is also what a cylinder, a cone and
    /// a model that has no hull take.
    ///
    /// What stands still belongs in the level, where a model is solid by its own surface.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const CRATE: ModelAsset = ModelAsset::new("crate", [-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    /// let model = Model::new(CRATE);
    /// assert_eq!(model.collider(), Collider3d::cuboid(1, 1, 1).standing());
    /// let _crate = (Transform3d::at(0, 0, 0), model.clone(), model.collider());
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn collider(&self) -> Collider3d {
        let Vec3 { x, y, z } = self.size;
        if let Solid::Asset(asset) = self.solid
            && !self.stance.boxed
            && let Some(own) = asset.name.solid()
            && !own.is_box(asset)
            && !own.hulls().is_empty()
        {
            let hulls = Collider3d::hulls(own.hulls(), self.stretch(asset)).turned(self.facing());
            // The middle of its box is where it is drawn, whether or not it is on its foot.
            let by = self.stretch(asset);
            let middle = asset.middle();
            let middle = vec3(middle.x * by.x, middle.y * by.y, middle.z * by.z);
            let shift = self.centre() - self.facing().rotate(middle);
            return hulls.offset(shift.x, shift.y, shift.z);
        }
        let shape = match self.solid {
            _ if self.stance.boxed => Collider3d::cuboid(x, y, z),
            Solid::Sphere => Collider3d::sphere(x / 2),
            Solid::Capsule => Collider3d::capsule(x / 2, y),
            Solid::Made(ref made) => self.made_collider(made),
            _ => Collider3d::cuboid(x, y, z),
        };
        let centre = self.centre();
        shape
            .turned(self.facing())
            .offset(centre.x, centre.y, centre.z)
    }

    /// The turn from the shape's own axes to its entity's.
    pub(crate) fn facing(&self) -> Rot3 {
        let turn = if self.turn == Angle::ZERO {
            Rot3::IDENTITY
        } else {
            Rot3::about_y(self.turn)
        };
        if self.stance.tip == Angle::ZERO {
            return turn;
        }
        turn * Rot3::about(-Vec3::X, self.stance.tip)
    }

    /// How far the size stretches an asset on each axis. An asset that is flat on an axis
    /// stays flat.
    pub(crate) fn stretch(&self, asset: ModelAsset) -> Vec3 {
        let by = |size: Num, own: Num| if own > 0 { size / own } else { Num::ONE };
        let own = asset.size();
        vec3(
            by(self.size.x, own.x),
            by(self.size.y, own.y),
            by(self.size.z, own.z),
        )
    }

    /// The middle of the model's box from its transform, on its entity's axes.
    pub(crate) fn centre(&self) -> Vec3 {
        match self.solid {
            _ if self.stance.standing => Vec3::UP * self.reaches_down(),
            Solid::Asset(asset) => {
                let (middle, by) = (asset.middle(), self.stretch(asset));
                self.facing()
                    .rotate(vec3(middle.x * by.x, middle.y * by.y, middle.z * by.z))
            }
            Solid::Made(_) => self.facing().rotate(self.off_centre()),
            _ => Vec3::ZERO,
        }
    }

    /// Make the shape of a material, or of a colour for a matte one. An asset takes it over
    /// the whole model, and keeps its relief.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _grass = Model::cuboid(4, 1, 4).material(Color::GREEN);
    /// let _coin = Model::cylinder(0.3, 0.05).material(Material::metal(Color::GOLD));
    /// ```
    #[must_use]
    pub fn material(mut self, material: impl Into<Material>) -> Self {
        self.material = material.into();
        self
    }
}
