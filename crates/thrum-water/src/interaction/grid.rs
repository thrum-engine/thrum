//! Physical coefficients, cell spacing and tick limits of the interaction waves.

pub(super) const GRID_WIDTH: u32 = 256;
pub(super) const SIDE: usize = GRID_WIDTH as usize;
pub(super) const CELLS: usize = SIDE * SIDE;
pub(super) const GRID_CELLS: u32 = GRID_WIDTH * GRID_WIDTH;
pub(super) const NEAR: usize = 0;
pub(super) const FAR: usize = 1;
pub(super) const FINE: usize = 2;
pub(super) const CELL_METRES: [f32; 3] = [0.25, 2.0, 0.02];

pub(super) fn spacing(focused: bool) -> [f32; 3] {
    let mut metres = CELL_METRES;
    if focused {
        metres[NEAR] *= 0.25;
    }
    metres
}
pub(super) const FINE_TICKS: u64 = 2;
pub(super) const GRAVITY: f32 = 9.81;
/// Density of the fluid carrying interaction waves, in kilograms per cubic metre.
pub const DENSITY: f32 = 1025.0;
pub(crate) const MAX_TICKS: u64 = 8;
