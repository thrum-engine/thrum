/// The physical profile of rain on a hollows body. Never a quality setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// A hollow shallower than this, metres from its pit to its sill, is filled.
    pub least_depth: f64,
    /// A hollow fewer cells across than this at its sill is reported.
    pub least_across: usize,
    /// Most hollows a body may hold.
    pub max_hollows: usize,
    /// Most cells a body may hold.
    pub max_cells: usize,
    /// The canopy grid's cell, metres.
    pub canopy_cell: f64,
    /// Width over which exposure passes from one shelter's share to the next, metres.
    pub edge_width: f64,
}

impl Default for Profile {
    fn default() -> Self {
        let map = thrum_water_model::HollowsProfile::default();
        Self {
            least_depth: 0.003,
            least_across: 4,
            max_hollows: map.max_hollows,
            max_cells: map.max_cells,
            canopy_cell: 0.1,
            edge_width: 0.3,
        }
    }
}

impl Profile {
    /// The limits the map counts a hollows body against.
    pub fn map_limits(&self) -> thrum_water_model::HollowsProfile {
        thrum_water_model::HollowsProfile {
            max_cells: self.max_cells,
            max_hollows: self.max_hollows,
        }
    }
}
