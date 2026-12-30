//! Boundary samples shared by the liquid surface builders and the renderer.
use bytemuck::{Pod, Zeroable};

/// A point on a liquid boundary in world space.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    /// World metres.
    pub position: [f32; 3],
    /// Outward unit normal.
    pub normal: [f32; 3],
    /// Optical column length in metres at normal incidence.
    pub thickness: f32,
    /// Portion of the column occupied by entrained air, from zero to one.
    pub aeration: f32,
    /// Zero for a free surface and -1 for a spherical drop. A crown blends
    /// toward a cylindrical jet at 1. A slot turns from round shoulders
    /// at 1 to parallel faces at 2.
    pub curved: f32,
    /// World displacement since the preceding submitted view, metres.
    pub displacement: [f32; 3],
    /// Local material coordinates in metres. On a turbulent jet supply
    /// azimuth in radians and signed axial distance in inlet radii.
    pub material: [f32; 2],
    /// Inlet Weber number at the integral scale and parcel age in eddy
    /// turnovers. Supply zero for smooth sheets and isolated drops.
    pub turbulence: [f32; 2],
}
