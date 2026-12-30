//! Identities and point-space boxes shared by layout and input.

/// Stable identity supplied by the game.
pub type NodeId = u32;

/// Insets or padding in points, in left, top, right, bottom order.
pub type Insets = [f64; 4];

/// A box in points, with its origin at the upper left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box2 {
    /// Left and top edges.
    pub origin: [f64; 2],
    /// Width and height.
    pub size: [f64; 2],
}

impl Box2 {
    /// Right and bottom edges.
    pub fn end(self) -> [f64; 2] {
        std::array::from_fn(|axis| self.origin[axis] + self.size[axis])
    }

    pub(crate) fn inset(self, padding: Insets) -> Self {
        let leading: [f64; 2] = std::array::from_fn(|axis| padding[axis].min(self.size[axis]));
        Self {
            origin: std::array::from_fn(|axis| self.origin[axis] + leading[axis]),
            size: std::array::from_fn(|axis| {
                (self.size[axis] - leading[axis] - padding[axis + 2]).max(0.0)
            }),
        }
    }
}
