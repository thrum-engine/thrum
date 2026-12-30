//! A rule selects the same layers and entities in a level, a 2D space or a 3D space.

use super::layer::Layer;
use crate::Entity;

/// A set of named collision layers.
#[derive(Clone, Debug)]
/// ```
/// use thrum::prelude::*;
/// let _solids = Layers::of((Layer::new("walls"), Layer::new("floor")));
/// ```
pub struct Layers {
    inline: [Option<Layer>; 4],
    more: Vec<Layer>,
}

impl Layers {
    /// Select a single layer or a tuple of layers.
    /// ```
    /// use thrum::prelude::*;
    /// let _walls = Layers::of(Layer::new("walls"));
    /// ```
    pub fn of(layers: impl Into<Self>) -> Self {
        layers.into()
    }

    /// Include a layer.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// let _solids = Layers::of(Layer::new("walls")).with(Layer::new("floor"));
    /// ```
    pub fn with(mut self, layer: Layer) -> Self {
        if !self.contains(layer) {
            if let Some(empty) = self.inline.iter_mut().find(|entry| entry.is_none()) {
                *empty = Some(layer);
            } else {
                self.more.push(layer);
            }
        }
        self
    }

    /// Exclude a layer.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// let _walking = Layers::of((Layer::new("walls"), Layer::new("floor"))).without(Layer::new("floor"));
    /// ```
    pub fn without(mut self, layer: Layer) -> Self {
        for entry in &mut self.inline {
            if *entry == Some(layer) {
                *entry = None;
            }
        }
        self.more.retain(|&entry| entry != layer);
        self
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Layer> + '_ {
        self.inline.iter().flatten().chain(&self.more).copied()
    }

    pub(crate) fn contains(&self, layer: Layer) -> bool {
        self.inline.contains(&Some(layer)) || self.more.contains(&layer)
    }
}

impl From<Layer> for Layers {
    fn from(layer: Layer) -> Self {
        Self {
            inline: [Some(layer), None, None, None],
            more: Vec::new(),
        }
    }
}

macro_rules! layers {
    ($($other:ident),+) => {
        impl From<(Layer, $(layers!(@type $other)),+)> for Layers {
            fn from((first, $($other),+): (Layer, $(layers!(@type $other)),+)) -> Self {
                Self::from(first)$(.with($other))+
            }
        }
    };
    (@type $other:ident) => { Layer };
}
layers!(b);
layers!(b, c);
layers!(b, c, d);
layers!(b, c, d, e);
layers!(b, c, d, e, f);
layers!(b, c, d, e, f, g);
layers!(b, c, d, e, f, g, h);

#[derive(Default)]
pub(crate) struct Filter {
    pub(crate) layers: Option<Layers>,
    pub(crate) except: Option<Entity>,
}

impl Filter {
    pub(super) fn includes(&self, entity: Entity, layer: Layer) -> bool {
        self.except != Some(entity) && self.includes_layer(layer)
    }

    pub(crate) fn includes_layer(&self, layer: Layer) -> bool {
        self.layers
            .as_ref()
            .is_none_or(|layers| layers.contains(layer))
    }
}
