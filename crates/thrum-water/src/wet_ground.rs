//! Ground wetness delivered to the forward surface and water's film.
//! Simulation owns every store and hollow row. The texture is just their render projection.

use thrum_render::wetness::WetnessProvider;
use thrum_water_model::{CanopyGrid, Map, NO_HOLLOW};

mod atlas;
use crate::map_gpu::BODY_LIMIT;
use atlas::{
    ADMISSION_ROW, CLASS_TEXELS, HEADER, HOLLOW_START, MAX_CLASSES, ROW_WIDTH, append_canopy,
};
use thrum_rain_model::RainTiles;
use thrum_sea_model::Spectrum;
mod mirror;
mod moving;
pub use moving::MovingWetness;
mod shore;
mod spatial;
pub(super) use mirror::{MirrorFilm, index::FilmIndex};
use shore::ShoreLayout;
pub use spatial::{GroundCell, HollowsGround};

/// A water pass already has the bed reach test from the level map.
/// Rain also supplies canopy columns for the rings.
pub(super) fn film_field(
    wet: &thrum_render::wetness::PreparedWetness,
    binding: u32,
    shared_canopy: bool,
) -> String {
    debug_assert!(wet.uses(SOURCE));
    let mut source = thrum_render::wetness::PreparedWetness::binding_source(3, binding);
    if !shared_canopy {
        source.push_str(super::canopy::COLUMNS_WGSL);
    }
    source.push_str(include_str!("wet_ground/spatial.wgsl"));
    source.push_str(include_str!("wet_ground.wgsl"));
    source
}

pub(super) const SOURCE: &str = concat!(
    include_str!("bed_reaches.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("wet_ground/spatial.wgsl"),
    include_str!("wet_ground.wgsl"),
);

/// One authored, repeating relief texture, mapped to world X/Z.
#[derive(Clone, Copy, Debug)]
pub struct ReliefTile {
    /// World position of the texture's UV origin.
    pub origin: [f32; 2],
    /// World metres covered by one repeat on each axis.
    pub period: [f32; 2],
    /// Width and height in texels.
    pub size: [u32; 2],
    /// Row-major normalised heights, encoded as UNORM8.
    pub heights: &'static [u8],
}

/// A ground class's authored relief and elevation bounds.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReliefPattern {
    /// One texture shared with the ground's material and bed.
    pub tile: Option<ReliefTile>,
    /// Bottom and top elevations in metres over which the authored relief
    /// loses standing-film cover. Equal bounds disable the elevation mask.
    pub elevation: [f32; 2],
}

/// Appearance and relief of one ground class.
#[derive(Clone, Copy, Debug, Default)]
pub struct GroundClass {
    /// Metres of surface water retained on level ground.
    pub relief: f32,
    /// Slope at which the relief sheds all film.
    pub steepest: f32,
    /// Share of the ground's light the film returns.
    pub share: f32,
    /// Material porosity of the ground, or a negative value to derive it from the material.
    pub porosity: f32,
    /// Roughness of the film.
    pub film_roughness: f32,
    /// World-aligned pattern shared with the authored relief.
    pub pattern: ReliefPattern,
}

/// One class's surface depth and pore fill at the open, half and quarter reaches.
pub type Reaches = [[f32; 2]; 3];

/// One hollow's wetness state at the current tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct HollowWetness {
    /// Current holder's water level in metres from the field's vertical datum.
    pub level: f32,
    /// Height of the boundary between held and open ground, from the same datum.
    pub mark: f32,
    /// Height of the damp band above the level.
    pub margin: f32,
    /// Fill of the pores under the mark.
    pub held_fill: f32,
}

/// Extent and state of a shore, with the same wave support as its water body.
#[derive(Clone, Copy, Debug)]
pub struct ShoreWetness {
    /// The bounds of the shore in world X/Z: minimum then maximum.
    pub bounds: [[f32; 2]; 2],
    /// Still water level in metres.
    pub level: f32,
    /// Height of wave support above still water in metres.
    pub swash: f32,
    /// Damp band above wave support in metres.
    pub margin: f32,
}

/// Render projection of a game's ground stores and prepared ground.
#[derive(Clone, Debug)]
pub struct WetGround {
    provider: WetnessProvider,
    rows: Vec<[f32; 4]>,
    class_count: usize,
    hollow_count: usize,
    ground_classes: u8,
    relief_addresses: [u32; MAX_CLASSES],
    hollow_pits: Vec<f32>,
    datum: f32,
    shore_layout: Option<ShoreLayout>,
    spatial: Option<spatial::Layout>,
}

impl WetGround {
    /// Prepare a wetness field. The first class is used off the hollows ground
    /// and on props. Returns none for an invalid table or lattice.
    #[must_use]
    pub fn new(
        canopy: Option<CanopyGrid>,
        ground: Option<HollowsGround>,
        classes: &[GroundClass],
        hollow_count: usize,
    ) -> Option<Self> {
        Self::prepare(canopy, ground, classes, hollow_count, None, 0.0, None)
    }

    /// Prepare high ground whose thin film uses the forward material lobe.
    /// Dynamic hollow levels and marks are relative to the vertical datum.
    /// The static bed, pits and canopy stay in world metres.
    #[must_use]
    pub fn new_forward_at_datum(
        canopy: Option<CanopyGrid>,
        ground: HollowsGround,
        classes: &[GroundClass],
        hollow_count: usize,
        datum: f32,
    ) -> Option<Self> {
        let mut field = Self::prepare(
            canopy,
            Some(ground),
            classes,
            hollow_count,
            None,
            datum,
            None,
        )?;
        field.ground_classes = 0;
        Some(field)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "prepared shore lattice uses GPU metres"
    )]
    fn prepare(
        canopy: Option<CanopyGrid>,
        ground: Option<HollowsGround>,
        classes: &[GroundClass],
        hollow_count: usize,
        shore: Option<(&Map, [f32; 4])>,
        datum: f32,
        tiles: Option<&RainTiles>,
    ) -> Option<Self> {
        let row_width = if canopy
            .as_ref()
            .is_some_and(|grid| !grid.sparse_cells.is_empty())
        {
            1024
        } else {
            ROW_WIDTH
        };
        let width = row_width as usize;
        if classes.is_empty()
            || classes.len() > MAX_CLASSES
            || hollow_count >= 1 << 24
            || !datum.is_finite()
        {
            return None;
        }
        let shore_layout = shore.map(|(map, wave_heights)| {
            ShoreLayout::new(HOLLOW_START + hollow_count, map, wave_heights)
        });
        let rows_end = HOLLOW_START
            + hollow_count
            + shore_layout.as_ref().map_or(0, ShoreLayout::row_count)
            + tiles.map_or(0, spatial::Layout::dynamic);
        if rows_end >= 1 << 24 {
            return None;
        }
        let mut rows = vec![[0.0; 4]; rows_end.next_multiple_of(width)];
        let mut static_rows = Vec::new();
        let spatial = if let Some(tiles) = tiles {
            Some(spatial::Layout::prepare(
                tiles,
                &mut rows,
                &mut static_rows,
            )?)
        } else {
            None
        };
        if let Some(((map, _), layout)) = shore.zip(shore_layout.as_ref()) {
            let (origin, spacing, size) = map.bed().lattice();
            rows[4] = [
                origin[0] as f32,
                origin[1] as f32,
                spacing as f32,
                size[0] as f32,
            ];
            rows[5] = [
                size[1] as f32,
                layout.dynamic() as f32,
                rows.len() as f32,
                2.0,
            ];
            static_rows.extend(map.bed().heights().chunks(4).map(|chunk| {
                let mut pack = [0.0; 4];
                for (slot, &height) in pack.iter_mut().zip(chunk) {
                    *slot = height as f32;
                }
                pack
            }));
        }
        let mut ground_classes = 0;
        let mut hollow_pits = vec![f32::INFINITY; hollow_count];
        if let Some(canopy) = canopy {
            append_canopy(canopy, &mut rows, &mut static_rows)?;
        }
        if let Some(ground) = ground {
            if ground.cells.len()
                != (ground.size[0] as usize).checked_mul(ground.size[1] as usize)?
                || ground.spacing <= 0.0
                || ground.cells.iter().any(|cell| {
                    usize::from(cell.class) >= classes.len()
                        || (cell.hollow != NO_HOLLOW && cell.hollow as usize >= hollow_count)
                })
            {
                return None;
            }
            rows[2] = [
                ground.origin[0],
                ground.origin[1],
                ground.spacing,
                ground.size[0] as f32,
            ];
            let offset = rows.len() + static_rows.len();
            let (low, high) = ground
                .cells
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), cell| {
                    (lo.min(cell.bed), hi.max(cell.bed))
                });
            rows[3] = [offset as f32, ground.size[1] as f32, low, high];
            static_rows.extend(ground.cells.into_iter().map(|cell| {
                ground_classes |= 1 << cell.class;
                let label = if cell.hollow == NO_HOLLOW {
                    -1.0
                } else {
                    let pit = &mut hollow_pits[cell.hollow as usize];
                    *pit = pit.min(cell.pit - datum);
                    cell.hollow as f32
                };
                [cell.bed, label, f32::from(cell.class), cell.pit]
            }));
        }
        let mut relief_addresses = [0; MAX_CLASSES];
        for (address, class) in relief_addresses.iter_mut().zip(classes) {
            if let Some(tile) = class.pattern.tile {
                *address = append_relief(tile, rows.len(), &mut static_rows)?;
            }
        }
        if rows.len() + static_rows.len() >= 1 << 24 {
            return None;
        }
        static_rows.resize(static_rows.len().next_multiple_of(width), [0.0; 4]);
        let mut wet = Self {
            provider: WetnessProvider::new(SOURCE, row_width, rows.clone(), static_rows)?
                .with_receivers(),
            rows,
            class_count: classes.len(),
            hollow_count,
            ground_classes,
            relief_addresses,
            hollow_pits,
            datum,
            shore_layout,
            spatial,
        };
        let dry = vec![[[0.0; 2]; 3]; classes.len()];
        if let Some(tiles) = tiles {
            wet.write_classes(classes, &dry);
            return wet.publish_spatial(tiles).then_some(wet);
        }
        let hollows = vec![
            HollowWetness {
                level: -datum,
                mark: -datum,
                ..HollowWetness::default()
            };
            hollow_count
        ];
        wet.publish(classes, &dry, &hollows).then_some(wet)
    }

    /// The wetness provider to register with the scene.
    #[must_use]
    pub fn provider(&self) -> WetnessProvider {
        self.provider.clone()
    }

    /// Set or clear a rectangular shore on a field prepared with [Self::new]
    /// before publishing the tick.
    pub fn set_shore(&mut self, shore: Option<ShoreWetness>) {
        let (bounds, stage) = shore.map_or(([0.0; 4], [0.0; 4]), |shore| {
            let [[xmin, zmin], [xmax, zmax]] = shore.bounds;
            (
                [xmin, zmin, xmax, zmax],
                [shore.level, shore.swash, shore.margin, 1.0],
            )
        });
        self.rows[4] = bounds;
        self.rows[5] = stage;
    }

    fn write_classes(&mut self, classes: &[GroundClass], stores: &[Reaches]) {
        for (index, (class, &[[s0, p0], [s1, p1], [s2, p2]])) in
            classes.iter().zip(stores).enumerate()
        {
            let i = HEADER + CLASS_TEXELS * index;
            self.rows[i..i + CLASS_TEXELS].copy_from_slice(&[
                [
                    class.relief,
                    class.steepest,
                    class.share,
                    class.pattern.elevation[0],
                ],
                [
                    class.porosity,
                    class.film_roughness,
                    self.relief_addresses[index] as f32,
                    class.pattern.elevation[1],
                ],
                [s0, p0, s1, p1],
                [s2, p2, 0.0, 0.0],
            ]);
        }
    }

    /// Publish the stores and hollows for one tick. Returns false when the
    /// number of classes or hollows differs from preparation or the field
    /// takes spatial publications.
    pub fn publish(
        &mut self,
        classes: &[GroundClass],
        stores: &[Reaches],
        hollows: &[HollowWetness],
    ) -> bool {
        if self.spatial.is_some()
            || stores.len() != self.class_count
            || classes.len() != self.class_count
            || hollows.len() != self.hollow_count
        {
            return false;
        }
        self.write_classes(classes, stores);
        for (row, hollow) in self.rows[HOLLOW_START..].iter_mut().zip(hollows) {
            *row = [hollow.level, hollow.mark, hollow.margin, hollow.held_fill];
        }
        self.rows[ADMISSION_ROW][2] =
            f32::from(u8::from(classes.iter().zip(stores).enumerate().any(
                |(index, (class, reaches))| {
                    self.ground_classes & (1 << index) != 0
                        && class.relief > 0.0
                        && reaches.iter().any(|reach| reach[0] > 0.0)
                },
            )));
        self.rows[ADMISSION_ROW][3] = self.datum;
        let active = self.rows[5][3] > 0.0
            || stores.iter().flatten().flatten().any(|&value| value > 0.0)
            || hollows.iter().zip(&self.hollow_pits).any(|(hollow, &pit)| {
                hollow.level > pit || hollow.margin > 0.0 || hollow.held_fill > 0.0
            });
        self.provider.publish_state(&self.rows, active)
    }
}

impl WetGround {
    /// Prepare a ground field from the sea and basins of the supplied water map.
    /// The field borrows their still levels, connectivity and wave heights.
    ///
    /// Returns none if the map has a chart, flow bands, or more bodies than the
    /// renderer admits. Hollows, if present, belong to the rain ground lattice.
    #[must_use]
    pub fn new_mapped_shore(map: &Map, spectrum: &Spectrum, class: GroundClass) -> Option<Self> {
        if !shore::supports_shore_map(map) {
            return None;
        }
        let mut wet = Self::prepare(
            None,
            None,
            &[class],
            0,
            Some((map, crate::records::layer_heights(spectrum))),
            0.0,
            None,
        )?;
        wet.publish_mapped_shore(map, &[0.0; BODY_LIMIT], class)
            .then_some(wet)
    }

    /// Publish one tick of shore levels, wave support and each body's damp band
    /// from the same map used at preparation. Margins use the map's body order.
    /// Returns false if the prepared field, map layout or band count is incompatible.
    pub fn publish_mapped_shore(&mut self, map: &Map, margins: &[f64], class: GroundClass) -> bool {
        let Some(layout) = &mut self.shore_layout else {
            return false;
        };
        layout.write(&mut self.rows, map, margins) && self.publish(&[class], &[[[0.0; 2]; 3]], &[])
    }

    /// Prepare a spatial projection of the exact terrain and face stores.
    /// Appearance classes use the terrain's indices. Class zero coats props.
    /// Returns none for inconsistent data or unaddressable geometry.
    #[must_use]
    pub fn new_spatial(tiles: &RainTiles, classes: &[GroundClass]) -> Option<Self> {
        if tiles.terrain().classes.len() != classes.len() {
            return None;
        }
        let ground = HollowsGround::from_tiles(tiles)?;
        Self::prepare(
            None,
            Some(ground),
            classes,
            tiles.levels().len(),
            None,
            0.0,
            Some(tiles),
        )
    }

    /// Publish one committed domain. An unrelated terrain cannot supply
    /// new rows to a provider whose static faces and cells differ.
    pub fn publish_spatial(&mut self, tiles: &RainTiles) -> bool {
        let Some(layout) = &self.spatial else {
            return false;
        };
        let Some(active) = layout.write(&mut self.rows, &self.hollow_pits, self.class_count, tiles)
        else {
            return false;
        };
        self.provider.publish_state(&self.rows, active)
    }
}

fn append_relief(tile: ReliefTile, base: usize, atlas: &mut Vec<[f32; 4]>) -> Option<u32> {
    let [width, height] = tile.size.map(|v| v as usize);
    if width == 0
        || height == 0
        || tile.heights.len() != width.checked_mul(height)?
        || !tile.origin.into_iter().all(f32::is_finite)
        || !tile.period.into_iter().all(|v| v.is_finite() && v > 0.0)
    {
        return None;
    }
    let address = u32::try_from(base + atlas.len()).ok()?;
    atlas.push([
        tile.origin[0],
        tile.origin[1],
        tile.period[0],
        tile.period[1],
    ]);
    atlas.push([width as f32, height as f32, 0.0, 0.0]);
    atlas.extend(tile.heights.chunks(4).map(|pack| {
        let mut values = [0.0; 4];
        for (value, height) in values.iter_mut().zip(pack) {
            *value = f32::from(*height) / 255.0;
        }
        values
    }));
    Some(address)
}

pub(super) fn film_bounds(
    wetness: &thrum_render::wetness::PreparedWetness,
) -> Option<crate::optics::BodyBounds> {
    wetness.read_rows(|rows| {
        if rows[ADMISSION_ROW][2] == 0.0 {
            return None;
        }
        let [x, z, spacing, width] = rows[2];
        let [_, height, low, high] = rows[3];
        let tolerance = 0.028 + 0.5 * spacing;
        crate::optics::BodyBounds::new(
            [x, low - tolerance, z],
            [x + spacing * width, high + tolerance, z + spacing * height],
        )
    })
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::{ADMISSION_ROW, HEADER};

    pub(crate) fn design_size_test_field() -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
        let mut rows = vec![[0.0; 4]; 256];
        rows[2] = [0.0, 0.0, 0.05, 800.0];
        rows[3] = [256.0, 800.0, 0.0, 0.0];
        rows[HEADER] = [0.001, 0.2, 0.5, 0.0];
        rows[HEADER + 2][0] = 0.001;
        rows[ADMISSION_ROW][2] = 1.0;
        (rows, vec![[0.0, -1.0, 0.0, 0.0]; 800 * 800])
    }

    pub(crate) fn set_open_surface(rows: &mut [[f32; 4]], surface: f32) {
        rows[HEADER + 2][0] = surface;
    }
}
