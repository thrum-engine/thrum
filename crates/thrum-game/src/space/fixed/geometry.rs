//! Compile solid runs in level order. Shared geometry carries the tile
//! span and material of each run, never an authoritative piece handle.

use std::collections::BTreeMap;

use thrum_sim2d::Shape;

use crate::{
    Layer, Num, Rect, SolidLayer, Vec2,
    space::{
        coordinates::{from_planar, planar},
        material::Feel,
    },
    vec2,
};

#[derive(Clone, Copy)]
pub(crate) struct Fixed {
    pub(crate) shape: Shape,
    pub(crate) layer: Layer,
    pub(crate) feel: Feel,
    pub(crate) one_way: bool,
    pub(crate) tiles: Option<TileSpan>,
}

impl Fixed {
    pub(super) fn is_solid_tile(self) -> bool {
        self.tiles.is_some() && !self.one_way
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TileSpan {
    pub(crate) first: (u32, u32),
    pub(crate) count: u32,
    pub(crate) size: Num,
    pub(crate) origin_x: Num,
}

pub(crate) fn min(a: Vec2, b: Vec2) -> Vec2 {
    vec2(a.x.min(b.x), a.y.min(b.y))
}
pub(crate) fn max(a: Vec2, b: Vec2) -> Vec2 {
    vec2(a.x.max(b.x), a.y.max(b.y))
}

pub(super) fn rect_of(shape: Shape) -> Rect {
    let Shape::Box { minimum, maximum } = shape else {
        unreachable!("tile runs are boxes")
    };
    Rect::new(from_planar(minimum), from_planar(maximum))
}

#[derive(Default)]
pub(crate) struct Builder {
    solids: Vec<Fixed>,
    tile_bounds: BTreeMap<Layer, Rect>,
}

impl Builder {
    pub(crate) fn len(&self) -> usize {
        self.solids.len()
    }

    pub(crate) fn segment(&mut self, from: Vec2, to: Vec2, SolidLayer { layer, feel }: SolidLayer) {
        self.solids.push(Fixed {
            shape: Shape::Capsule {
                start: planar(from),
                end: planar(to),
                radius: Num::ZERO.0,
            },
            layer,
            feel,
            one_way: false,
            tiles: None,
        });
    }

    pub(crate) fn rectangle(
        &mut self,
        rect: Rect,
        SolidLayer { layer, feel }: SolidLayer,
        one_way: bool,
        tiles: Option<TileSpan>,
    ) {
        let fixed = Fixed {
            shape: Shape::Box {
                minimum: planar(if one_way {
                    vec2(rect.min.x, rect.max.y)
                } else {
                    rect.min
                }),
                maximum: planar(rect.max),
            },
            layer,
            feel,
            one_way,
            tiles,
        };
        if fixed.is_solid_tile() {
            self.tile_bounds
                .entry(layer)
                .and_modify(|bounds| {
                    *bounds = Rect::new(min(bounds.min, rect.min), max(bounds.max, rect.max));
                })
                .or_insert(rect);
        }
        self.solids.push(fixed);
    }

    pub(super) fn finish(self) -> (Vec<Fixed>, BTreeMap<Layer, Rect>) {
        (self.solids, self.tile_bounds)
    }
}
