//! Source sheets and the catalog representation shared by the engine and cooker.

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{Diagnostic, at, at_offset, distance};

/// Sampling chosen for a packed group of sheets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum Kind {
    /// Keep individual pixels distinct.
    #[default]
    #[serde(alias = "pixel")]
    Pixel,
    /// Interpolate between texels.
    #[serde(alias = "smooth")]
    Smooth,
}

impl Kind {
    /// Stable spelling used in catalog product names.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pixel => "pixel",
            Self::Smooth => "smooth",
        }
    }
}
#[derive(Clone, Copy, Default, Deserialize)]
enum Origin {
    #[default]
    Center,
    BottomCenter,
    TopLeft,
}

/// One named sequence on the sheet.
#[derive(Deserialize, Serialize)]
#[serde(rename = "Clip", deny_unknown_fields)]
pub struct Clip {
    /// Frame names in playback order.
    pub frames: Vec<String>,
    /// Frames per second.
    pub fps: f32,
}

/// The cells used to paint a tile.
#[derive(Deserialize, Serialize)]
#[serde(rename = "Tile", deny_unknown_fields)]
pub struct Tile {
    /// Cell in the body of the tile.
    pub fill: u32,
    /// Optional cell along its upper edge.
    #[serde(default, deserialize_with = "read_top")]
    pub top: Option<u32>,
}

/// A sheet validated against all its named frames.
#[derive(Deserialize)]
#[serde(rename = "Sheet", deny_unknown_fields)]
pub struct Sheet {
    /// Width and height of a cell in pixels.
    pub grid: (u32, u32),
    /// Pixels per world unit.
    #[serde(default, deserialize_with = "read_unit")]
    pub unit: Option<f32>,
    /// Texture sampling mode.
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    origin: Origin,
    /// Names of cells in row order.
    #[serde(default)]
    pub frames: Vec<String>,
    /// Named sequences of frames.
    #[serde(default)]
    pub clips: BTreeMap<String, Clip>,
    /// Named tiles on this sheet.
    #[serde(default)]
    pub tiles: BTreeMap<String, Tile>,
}

#[derive(Deserialize)]
#[serde(rename = "Sheet")]
struct SheetSpans<'a> {
    #[serde(borrow)]
    clips: BTreeMap<String, ClipSpans<'a>>,
}

#[derive(Deserialize)]
#[serde(rename = "Clip")]
struct ClipSpans<'a> {
    #[serde(borrow)]
    frames: Vec<&'a ron::value::RawValue>,
}

fn read_unit<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Option<f32>, D::Error> {
    f32::deserialize(decoder).map(Some)
}

fn read_top<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Option<u32>, D::Error> {
    // A missing top in a cooked JSON record is null. A source
    // file names an actual cell directly.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Top {
        Cell(u32),
        Absent(()),
    }
    match Top::deserialize(decoder)? {
        Top::Cell(cell) => Ok(Some(cell)),
        Top::Absent(()) => Ok(None),
    }
}

impl Sheet {
    /// Cell dimensions, pivot and pixels per world unit.
    pub fn metrics(&self) -> ([f32; 2], [f32; 2], f32) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "PNG dimensions fit texture coordinates"
        )]
        let [width, height] = [self.grid.0, self.grid.1].map(|value| value as f32);
        let pivot = match self.origin {
            Origin::Center => [width / 2.0, height / 2.0],
            Origin::BottomCenter => [width / 2.0, height],
            Origin::TopLeft => [0.0, 0.0],
        };
        ([width, height], pivot, self.unit.unwrap_or(width))
    }

    /// The image beside the sheet source.
    pub fn image_name(description: &Path) -> Option<String> {
        Some(format!(
            "{}.png",
            description
                .file_name()?
                .to_str()?
                .strip_suffix(".sheet.ron")?
        ))
    }

    /// Frame names by cell, including anonymous cells needed for tiles.
    ///
    /// # Panics
    /// If there are more frames than the 32-bit catalog can address.
    pub fn frame_names(&self) -> BTreeMap<u32, String> {
        let mut names: BTreeMap<_, _> = self
            .frames
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    u32::try_from(index).expect("finite sheet frame list"),
                    name.clone(),
                )
            })
            .collect();
        for tile in self.tiles.values() {
            for index in [Some(tile.fill), tile.top].into_iter().flatten() {
                names
                    .entry(index)
                    .or_insert_with(|| format!("tile.{index}"));
            }
        }
        names
    }
}

/// The catalog entry produced by cooking a sheet. Older catalogs can lack
/// packing metadata, metrics and a separate product name.
#[derive(Serialize, Deserialize)]
pub struct SheetRecord {
    /// Cell dimensions, pivot and pixels per world unit.
    pub metrics: Option<([f32; 2], [f32; 2], f32)>,
    /// Asset path relative to the project asset root.
    pub sheet: String,
    /// Cooked product that contains this sheet.
    pub product: Option<String>,
    /// Texture sampling mode.
    pub kind: Option<String>,
    /// Pixels per world unit.
    pub unit: Option<f32>,
    /// Names of cells in row order.
    pub frames: Vec<String>,
    /// Named sequences of frames.
    pub clips: BTreeMap<String, Clip>,
    /// Named tiles on this sheet.
    pub tiles: BTreeMap<String, Tile>,
    /// Names including cells addressed only by tiles.
    pub cells: BTreeMap<u32, String>,
}

impl Sheet {
    /// Resolve generated tile names and retain the packing decision in the product.
    pub fn catalog(self, name: String, product: String) -> SheetRecord {
        let metrics = self.metrics();
        SheetRecord {
            metrics: Some(metrics),
            kind: Some(self.kind.as_str().to_owned()),
            unit: Some(metrics.2),
            sheet: name,
            product: Some(product),
            cells: self.frame_names(),
            frames: self.frames,
            clips: self.clips,
            tiles: self.tiles,
        }
    }
}

/// Whether this is a sheet description in the SDK format.
pub fn is_sheet(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".sheet.ron"))
}

/// The directory of a sheet is its logical name on every platform.
pub fn logical_name(root: &Path, path: &Path) -> Option<String> {
    let relative = path.parent()?.strip_prefix(root).ok()?;
    Some(
        relative
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/"),
    )
}

/// Parse a sheet and check every frame and clip.
///
/// # Errors
/// A syntax error, invalid dimensions, repeated name or unresolved reference.
pub fn load(path: &Path, text: &str) -> Result<Sheet, Diagnostic> {
    let sheet: Sheet =
        ron::from_str(text).map_err(|error: ron::error::SpannedError| Diagnostic {
            code: "T0610",
            file: path.display().to_string(),
            line: error.span.start.line,
            column: error.span.start.col,
            message: error.code.to_string(),
            suggested_fix: None,
        })?;
    let mut names = BTreeSet::new();
    for frame in sheet.frame_names().into_values() {
        if frame.is_empty() || !names.insert(frame) {
            return Err(at(
                path,
                text,
                "",
                "sheet frame names must be nonempty and unique".into(),
                None,
            ));
        }
    }
    if sheet.grid.0 == 0
        || sheet.grid.1 == 0
        || sheet
            .unit
            .is_some_and(|unit| !unit.is_finite() || unit <= 0.0)
    {
        return Err(at(
            path,
            text,
            "grid",
            "grid and unit must be positive".into(),
            None,
        ));
    }
    for (name, clip) in &sheet.clips {
        if clip.frames.is_empty() || !clip.fps.is_finite() || clip.fps <= 0.0 {
            return Err(at(
                path,
                text,
                name,
                format!("clip {name:?} needs frames and a positive frame rate"),
                None,
            ));
        }
        for (index, frame) in clip.frames.iter().enumerate() {
            if !names.contains(frame) {
                let fix = names
                    .iter()
                    .min_by_key(|name| distance(frame, name))
                    .cloned();
                return Err(at_offset(
                    path,
                    text,
                    clip_frame_offset(text, name, index).unwrap_or(0),
                    format!("clip {name:?} names missing frame {frame:?}"),
                    fix,
                ));
            }
        }
    }
    Ok(sheet)
}

fn clip_frame_offset(text: &str, clip: &str, index: usize) -> Option<usize> {
    // On the error path, keep the parser's exact borrowed spelling of the
    // entry. The decoded name may also occur in a comment, key or other list.
    let spans: SheetSpans<'_> = ron::from_str(text).ok()?;
    let entry = spans.clips.get(clip)?.frames.get(index)?.trim().get_ron();
    entry.as_ptr().addr().checked_sub(text.as_ptr().addr())
}
