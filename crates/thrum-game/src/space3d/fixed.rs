//! Fixed pieces retain their recipe order. A query keeps the index and
//! the meaning of its layer bits together, even across a level change.

use std::sync::{Arc, LazyLock};

use thrum_sim3d::{FixedLevel, Piece, QueryError, Shape, Vector3};

use super::geometry::Contact;
use crate::{
    Error, Layer, Num, Result,
    space::{Filter, requests::Refuse},
};

#[derive(Default)]
pub(crate) struct LayerBits {
    layers: Vec<Layer>,
}

impl LayerBits {
    /// The number a layer has among this level's.
    pub(crate) fn bit(&mut self, layer: Layer) -> Result<u8> {
        let index = self
            .layers
            .iter()
            .position(|&known| known == layer)
            .unwrap_or_else(|| {
                self.layers.push(layer);
                self.layers.len() - 1
            });
        u8::try_from(index)
            .ok()
            .filter(|&bit| bit < 64)
            .ok_or_else(|| {
                Error::refused(
                    "T0609",
                    "level layers",
                    "the level's pieces are on more than 64 layers",
                    "Put pieces that are asked about together on one layer.",
                )
            })
    }

    pub(crate) fn assemble(self, pieces: &[Piece]) -> Collision {
        Collision(Arc::new(Fixed {
            index: FixedLevel::assemble(pieces),
            layers: self.layers,
        }))
    }
}

#[derive(Default)]
struct Fixed {
    index: FixedLevel,
    layers: Vec<Layer>,
}

#[derive(Clone)]
pub(crate) struct Collision(Arc<Fixed>);

impl Default for Collision {
    fn default() -> Self {
        static EMPTY: LazyLock<Arc<Fixed>> = LazyLock::new(Arc::default);
        Self(Arc::clone(&EMPTY))
    }
}

impl Collision {
    pub(crate) fn index(&self) -> &FixedLevel {
        &self.0.index
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(crate) fn layers(&self) -> &[Layer] {
        &self.0.layers
    }

    pub(crate) fn mask(&self, filter: &Filter) -> u64 {
        self.0
            .layers
            .iter()
            .enumerate()
            .filter(|&(_, &layer)| filter.includes_layer(layer))
            .fold(0, |mask, (bit, _)| mask | 1 << bit)
    }

    pub(crate) const fn view<'t>(
        &'t self,
        requests: Option<&'t dyn Refuse>,
        dt: Num,
    ) -> FixedView<'t> {
        FixedView {
            collision: self,
            requests,
            dt,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FixedView<'t> {
    collision: &'t Collision,
    requests: Option<&'t dyn Refuse>,
    dt: Num,
}

impl<'t> FixedView<'t> {
    #[cfg_attr(feature = "dev", track_caller)]
    pub(crate) fn refuse(&self, error: Error) {
        if let Some(requests) = self.requests {
            requests.refuse(error.here());
        }
    }

    pub(super) const fn dt(&self) -> Num {
        self.dt
    }

    pub(crate) fn fixed(&self, filter: &Filter) -> (&'t FixedLevel, u64) {
        (self.collision.index(), self.collision.mask(filter))
    }

    pub(crate) fn layer_of(&self, piece: usize) -> Layer {
        let bit = self.collision.index().pieces()[piece].layer();
        self.collision.0.layers[usize::from(bit)]
    }

    pub(crate) fn each_ray(
        &self,
        from: Vector3,
        motion: Vector3,
        filter: &Filter,
        mut hit: impl FnMut(usize, Layer, Contact),
    ) -> std::result::Result<(), QueryError> {
        let (index, mask) = self.fixed(filter);
        index.each_ray(from, motion, mask, |found| {
            hit(
                found.id.piece,
                self.layer_of(found.id.piece),
                found.hit.into(),
            );
        })
    }

    pub(super) fn each_sweep(
        &self,
        shape: Shape,
        motion: Vector3,
        filter: &Filter,
        mut hit: impl FnMut(usize, Layer, Contact),
    ) -> std::result::Result<(), QueryError> {
        let (index, mask) = self.fixed(filter);
        index.each_sweep(shape, motion, mask, |found| {
            hit(
                found.id.piece,
                self.layer_of(found.id.piece),
                found.hit.into(),
            );
        })
    }
}
