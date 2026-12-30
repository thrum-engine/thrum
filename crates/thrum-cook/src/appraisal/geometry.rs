//! Triangles, shared edges and the shells they enclose, in model coordinates.
use std::collections::HashMap;

use glam::Vec3;

/// The least that a shell holds, against its area to the power of 3/2. A sheet holds nothing.
pub(super) const HOLDS: f32 = 0.004;
/// The square of a sheet's rim is at least this many times its area: a square's is 16, and that of a
/// bowl 6.
pub(super) const SHEET_RIM: f32 = 8.0;
/// One piece of surface whose triangles share edges.
#[derive(Clone, Debug)]
pub(super) struct Shell {
    /// Its triangles, by their place in the surface.
    pub(super) triangles: Vec<u32>,
    pub(super) area: f32,
    pub(super) volume: f32,
    /// The sum of its triangles' areas along their normals: nothing for a closed shell.
    pub(super) out: Vec3,
    pub(super) low: Vec3,
    pub(super) high: Vec3,
    pub(super) openings: Vec<Opening>,
}

impl Shell {
    /// How much it holds for its area: negative when its triangles face inwards.
    fn held(&self) -> f32 {
        self.volume / self.area.powf(1.5).max(f32::MIN_POSITIVE)
    }

    /// Whether it is round something and faces out.
    pub(super) fn holds(&self) -> bool {
        self.held() >= HOLDS
    }

    /// Its longest side.
    pub(super) fn size(&self) -> f32 {
        (self.high - self.low).max_element()
    }

    pub(super) fn is_sheet(&self) -> bool {
        let rims = self.openings.iter().map(|opening| opening.rim);
        let rim = rims.fold(0.0, f32::max);
        rim > 0.0 && (self.held().abs() < HOLDS || rim * rim > SHEET_RIM * self.area)
    }

    pub(super) fn inside_out(&self) -> bool {
        self.held() < -HOLDS && !self.is_sheet()
    }

    pub(super) fn middle(&self) -> Vec3 {
        (self.low + self.high) * 0.5
    }
}

/// A rim that no triangle goes on from.
#[derive(Clone, Debug)]
pub(super) struct Opening {
    pub(super) rim: f32,
    pub(super) middle: Vec3,
    /// Its highest point.
    pub(super) top: f32,
    /// A few points of it.
    pub(super) points: Vec<Vec3>,
    /// The share of its rim that another rim lies beside, and how far off that is on the mean.
    pub(super) beside: f32,
    pub(super) gap: f32,
}

/// One triangle in the scene, facing out as the file winds it.
pub(super) struct Triangle {
    pub(super) corners: [Vec3; 3],
    pub(super) normals: [Vec3; 3],
    /// Its points once equal places are one.
    pub(super) points: [u32; 3],
    pub(super) uvs: [[f32; 2]; 3],
    /// The primitive it is in.
    pub(super) part: u32,
    /// Twice its area along its normal.
    pub(super) out: Vec3,
}

impl Triangle {
    pub(super) fn end(&self, corner: u8, end: usize) -> Vec3 {
        self.corners[(usize::from(corner) + end) % 3]
    }

    pub(super) fn area(&self) -> f32 {
        self.out.length() * 0.5
    }

    pub(super) fn middle(&self) -> Vec3 {
        (self.corners[0] + self.corners[1] + self.corners[2]) / 3.0
    }

    /// How large it is on its texture, whose side is one.
    pub(super) fn uv_area(&self) -> f32 {
        let [a, b, c] = self.uvs;
        ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
    }
}

/// Every edge by its two points, with the triangles at it, each by its place and the corner that it
/// starts from.
pub(super) type Edges = HashMap<[u32; 2], Vec<(u32, u8)>>;

/// The cell of a grid along one axis, from a number that is rounded already.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a float that is out of range ends at the last cell"
)]
pub(super) fn whole(axis: f32) -> i64 {
    axis as i64
}
