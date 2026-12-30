//! Material choices shared by level geometry and dynamic bodies.

use crate::{Data, Layer, Num};

/// What a solid piece is to a body that touches it.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::solid_layer::Feel", "solid_layer")]
pub(crate) struct Feel {
    pub(crate) friction: Num,
    pub(crate) bounce: Num,
}

impl Default for Feel {
    fn default() -> Self {
        Self {
            friction: crate::num(0.6),
            bounce: Num::ZERO,
        }
    }
}

impl Feel {
    /// What to do about a [`fault`](Self::fault).
    pub(crate) const FIX: &'static str =
        "Give a layer a friction of zero or more and a bounce from 0 to 1.";

    /// Whether it is what a piece has that says nothing. Such a piece is written as it was before a
    /// piece could say, so the worlds and saves that hold one keep their digests.
    pub(crate) fn is_plain(self) -> bool {
        self.same_encoding(&Self::default())
    }

    /// Why a body cannot meet it.
    pub(crate) fn fault(self) -> Option<String> {
        if self.friction < Num::ZERO {
            return Some(format!("friction: {} is below zero", self.friction.f32()));
        }
        let whole = Num::ZERO..=Num::ONE;
        (!whole.contains(&self.bounce))
            .then(|| format!("bounce: {} is not from 0 to 1", self.bounce.f32()))
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn material(self) -> thrum_dynamics3d::Material {
        thrum_dynamics3d::Material {
            friction: self.friction.0,
            restitution: self.bounce.0,
        }
    }
}

/// A layer, and how slippery and how bouncy what is put on it is. Whatever takes one takes a plain
/// [`Layer`] too, whose friction is 0.6 and which does not bounce. A question asks for the layer.
///
/// Two bodies that touch, or a body and a piece of the level, share one friction and one bounce: the
/// friction is the square root of the product of the two, and the bounce is that of the bouncier.
/// ```
/// use thrum::prelude::*;
/// const TRACK: Layer = Layer::new("track");
/// fn rink(mut level: LevelMut3d) {
///     let ice = Model::cuboid(8, 0.5, 20).material(Color::hex(0xcfe3ee));
///     level.add(ice, vec3(0, 0, 0), TRACK.friction(0.02));
///     let kerb = Model::cuboid(0.4, 0.6, 20).material(Color::RED);
///     level.add(kerb, vec3(4, 0.4, 0), TRACK.bounce(0.8));
/// }
/// ```
#[derive(Data, Copy)]
#[thrum_schema("thrum::SolidLayer", "solid_layer")]
pub struct SolidLayer {
    pub(crate) layer: Layer,
    pub(crate) feel: Feel,
}

impl From<Layer> for SolidLayer {
    fn from(layer: Layer) -> Self {
        Self {
            layer,
            feel: Feel::default(),
        }
    }
}

impl SolidLayer {
    /// Set the friction: 0 has none, ice about 0.02 and rubber about 1.
    /// ```
    /// use thrum::prelude::*;
    /// let _glass = Layer::new("table").bounce(0.4).friction(0.1);
    /// ```
    #[must_use]
    pub fn friction(mut self, friction: impl Into<Num>) -> Self {
        self.feel.friction = friction.into();
        self
    }

    /// Set the bounce: 0 keeps none of the speed of approach, 1 keeps all of it.
    /// ```
    /// use thrum::prelude::*;
    /// let _trampoline = Layer::new("cloth").friction(0.9).bounce(0.95);
    /// ```
    #[must_use]
    pub fn bounce(mut self, bounce: impl Into<Num>) -> Self {
        self.feel.bounce = bounce.into();
        self
    }
}

impl Layer {
    /// Put something on this layer with another friction than 0.6. 0 has none, ice about 0.02 and
    /// rubber about 1.
    /// ```
    /// use thrum::prelude::*;
    /// const GROUND: Layer = Layer::new("ground");
    /// fn pond(scene: &mut Scene) { scene.ground(Ground::flat().on(GROUND.friction(0.02))); }
    /// ```
    pub fn friction(self, friction: impl Into<Num>) -> SolidLayer {
        SolidLayer::from(self).friction(friction)
    }

    /// Put something that bounces on this layer: 0 keeps none of the speed of approach, 1 keeps all
    /// of it.
    /// ```
    /// use thrum::prelude::*;
    /// const WALLS: Layer = Layer::new("walls");
    /// fn cushion(mut level: LevelMut2d) {
    ///     level.add_rect(Rect::centered(vec2(0, 0), 8, 0.4), WALLS.bounce(0.8));
    /// }
    /// ```
    pub fn bounce(self, bounce: impl Into<Num>) -> SolidLayer {
        SolidLayer::from(self).bounce(bounce)
    }
}

#[cfg(test)]
mod tests {
    use super::{Feel, SolidLayer};
    use crate::{Data, ids::Epoch, rule::access::Column};

    /// Recorded before the definitions moved. Old columns include
    /// compiler paths, whereas canonical columns use the schema alone.
    #[test]
    fn both_epochs_keep_their_level_material_ids() {
        let column = Column::of::<Feel>();
        assert_eq!(
            column.schema_id(Epoch::Original),
            150_952_918_959_501_151_136_306_157_012_220_033_375
        );
        assert_eq!(
            column.schema_id(Epoch::Canonical),
            272_323_555_498_086_608_056_749_487_240_293_890_565
        );
        assert_eq!(
            Feel::FORMER_SCHEMA_ID,
            314_497_968_653_980_781_565_579_469_798_639_687_566
        );
        assert_eq!(
            Feel::SAVED_ID,
            143_655_324_353_304_101_383_176_818_123_540_497_775
        );

        let column = Column::of::<SolidLayer>();
        assert_eq!(
            column.schema_id(Epoch::Original),
            250_133_737_494_966_499_113_608_210_129_632_584_946
        );
        assert_eq!(
            column.schema_id(Epoch::Canonical),
            12_959_900_292_531_146_578_377_196_578_961_473_587
        );
        assert_eq!(
            SolidLayer::FORMER_SCHEMA_ID,
            46_030_171_374_500_945_563_097_808_627_471_190_599
        );
        assert_eq!(
            SolidLayer::SAVED_ID,
            141_049_726_985_450_709_778_672_860_185_663_379_022
        );
    }
}
