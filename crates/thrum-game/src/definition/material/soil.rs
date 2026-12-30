//! How a terrain soil appears on a model.
use super::{Material, Pattern};
use crate::{Color, Num, SoilAsset, level3d::MadeOf};

/// A soil on a shape, such as a rock or a heap of sand: its picture covers 2.5 m, comes again after that,
/// and stands upright on a wall.
impl From<SoilAsset> for Material {
    fn from(soil: SoilAsset) -> Self {
        match soil.0 {
            MadeOf::Plain(material) => material,
            MadeOf::Pictures(name) => Self::matte(Color::WHITE)
                .roughness(1)
                .lay(Pattern::Soil, soil.colour(), Num::ratio(5, 2))
                .showing(name.id),
        }
    }
}
