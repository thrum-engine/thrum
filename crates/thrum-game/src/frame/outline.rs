//! Outlines round 3D things, and the numbers by which a game's picture shader knows them.
use std::collections::BTreeMap;

use crate::{Color, Entity};

/// What one picture draws round one entity's model, and the number that it goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Marked {
    pub(crate) outline: Option<Color>,
    pub(crate) tag: u8,
}

/// The marks of one picture.
pub(crate) type MarkedModels = BTreeMap<Entity, Marked>;

pub(crate) mod argument;
