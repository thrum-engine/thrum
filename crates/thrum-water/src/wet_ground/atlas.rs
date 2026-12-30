//! Addresses shared by the field writers and the mirror reader.
use thrum_water_model::CanopyGrid;

pub(super) const ROW_WIDTH: u32 = 256;
pub(super) const MAX_CLASSES: usize = 8;
pub(super) const HEADER: usize = 7;
pub(super) const CLASS_TEXELS: usize = 4;
pub(super) const HOLLOW_START: usize = HEADER + MAX_CLASSES * CLASS_TEXELS;
pub(super) const ADMISSION_ROW: usize = HEADER + 3;

#[expect(
    clippy::cast_possible_truncation,
    reason = "prepared canopy fields in GPU units"
)]
pub(super) fn append_canopy(
    canopy: CanopyGrid,
    rows: &mut [[f32; 4]],
    atlas: &mut Vec<[f32; 4]>,
) -> Option<()> {
    let [width, height] = canopy.size;
    let sparse = !canopy.sparse_cells.is_empty();
    let half_width = canopy.material_half_width;
    if (!sparse && canopy.columns.len() != width.checked_mul(height)?)
        || !canopy.cell.is_finite()
        || canopy.cell <= 0.0
        || !canopy.edge_width.is_finite()
        || !canopy.origin.iter().all(|x| x.is_finite())
        || canopy.edge_width < 0.0
        || !half_width.is_finite()
        || half_width < 0.0
        || (!sparse && half_width > 0.0 && width > 0 && height > 0)
    {
        return None;
    }
    let mut lower = [width, height];
    let mut upper = [0; 2];
    let mut ceiling = f64::NEG_INFINITY;
    for (index, &[[a, b], [c, d]]) in canopy.columns.iter().enumerate() {
        if b < 1.0 || d < 1.0 {
            let [x, z] = if sparse {
                canopy.sparse_cells.get(index)?.map(|value| value as usize)
            } else {
                [index % width, index / width]
            };
            lower = [lower[0].min(x), lower[1].min(z)];
            upper = [upper[0].max(x + 1), upper[1].max(z + 1)];
            if b < 1.0 {
                ceiling = ceiling.max(a);
            }
            if d < 1.0 {
                ceiling = ceiling.max(c);
            }
        }
    }
    if ceiling == f64::NEG_INFINITY {
        return Some(());
    }
    let (origin, offset) = crate::canopy::origin_parts(&canopy);
    if sparse {
        let columns = crate::canopy::SparseColumns::pack(&canopy)?;
        atlas.push([columns.code as f32, offset[0], offset[1], half_width]);
        atlas.extend(columns.texels);
    } else {
        atlas.extend(canopy.columns.into_iter().map(crate::canopy::layers));
    }
    rows[0] = [
        crate::canopy::ceiling(ceiling + f64::from(half_width)),
        width as f32,
        if sparse {
            -(height as f32)
        } else {
            height as f32
        },
        rows.len() as f32,
    ];
    rows[1] = [
        origin[0],
        origin[1],
        canopy.cell as f32,
        canopy.edge_width as f32,
    ];
    let half = 0.5 * canopy.edge_width / canopy.cell;
    rows[6] = [
        (lower[0] as f64 - half) as f32,
        (lower[1] as f64 - half) as f32,
        (upper[0] as f64 + half) as f32,
        (upper[1] as f64 + half) as f32,
    ];
    Some(())
}
