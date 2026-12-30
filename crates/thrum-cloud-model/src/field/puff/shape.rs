//! What a heaped cell is made of, apart from how far it has grown.
use crate::Cell;
/// One sphere of an evolved heaped cell, for presentation products.
#[derive(Clone, Copy, Debug)]
pub struct HeapedPuff {
    /// Air-frame centre in metres, with the cell's rise applied.
    pub centre: [f64; 3],
    /// Radius in metres.
    pub radius: f64,
    /// Strength of the cell that contributes this sphere.
    pub strength: f64,
    /// Normalized age of the cell that contributes this sphere.
    pub age: f64,
}

impl HeapedSphere {
    pub(super) fn horizontal_distance_squared(self, air: [f64; 2]) -> f64 {
        (air[0] - self.centre[0]).powi(2) + (air[1] - self.centre[2]).powi(2)
    }
}

/// One sphere of a cell at its full strength, before the cell's rise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeapedSphere {
    /// Air-frame centre in metres. Its height is above the condensation base.
    pub centre: [f64; 3],
    /// Radius in metres.
    pub radius: f64,
}

/// The spheres of a heaped cell. Only the cell and the field decide them, so they hold from the
/// cell's birth to its end. The weather changes how strong the cell is and how far it has risen,
/// which [`Self::puffs`] adds. Working the spheres out is most of the cost of drawing a cell, so a
/// reader that draws the same cells again keeps this by [`HeapedCell::identity`].
#[derive(Clone, Debug, PartialEq)]
pub struct HeapedShape {
    /// A reader may drop the spheres that it can never show.
    pub spheres: Vec<HeapedSphere>,
    /// Horizontal reach from the cell's centre, in metres.
    pub(super) reach: f64,
    /// Highest point above the condensation base at full strength, in metres.
    pub(super) top: f64,
}

/// A heaped cell at a moment of the weather.
#[derive(Clone, Copy, Debug)]
pub struct HeapedCell {
    pub(super) cell: Cell,
    pub(super) age: f64,
    pub(super) strength: f64,
    /// Condensation height in metres.
    pub(super) base: f64,
}

impl HeapedCell {
    /// Lattice site and generation. A field never gives one identity to two shapes.
    pub fn identity(&self) -> [i64; 3] {
        self.cell.identity
    }

    /// How far a growing or thinning cell stands below its full height, in metres.
    pub(super) fn lift(&self, shape: &HeapedShape) -> f64 {
        (self.strength - 1.0) * shape.top
    }
}

impl HeapedShape {
    /// The spheres as the weather has them now.
    pub fn puffs(&self, cell: &HeapedCell) -> impl Iterator<Item = HeapedPuff> + '_ {
        let (strength, age, rise) = (cell.strength, cell.age, cell.base + cell.lift(self));
        self.spheres.iter().map(move |sphere| {
            let [x, y, z] = sphere.centre;
            HeapedPuff {
                centre: [x, y + rise, z],
                radius: sphere.radius,
                strength,
                age,
            }
        })
    }
}
