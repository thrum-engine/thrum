//! One analysis for the page, the compact agent answer and Studio's interactive view.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use thrum_hearing::{Columns, RATE, columns};

pub(super) const HZ: [f64; 2] = [60.0, 16_000.0];
const FLOOR: f32 = -100.0;
const STEP: f32 = 0.5;

pub(super) struct Spectrum {
    pub(super) grid: Columns,
    pub(super) peak: f32,
    pub(super) seconds: f32,
    width: u32,
    height: u32,
}

impl Spectrum {
    pub(super) fn measure(frames: &[[f32; 2]], width: u32, height: u32) -> Self {
        let grid = columns(frames, width as usize, height as usize, HZ);
        let peak = grid.levels.iter().flatten().copied().fold(FLOOR, f32::max);
        Self {
            grid,
            peak,
            seconds: frames.len() as f32 / RATE as f32,
            width,
            height,
        }
    }

    /// Keep a few legible readings even for agents which cannot see the image.
    /// These are maxima of combined stereo bin power, not loudness or the true peak.
    pub(super) fn describe(&self, from: f32, include_cells: bool) -> Value {
        let edges = [HZ[0], 250., 500., 2000., 6000., HZ[1]];
        let mut peaks = [(FLOOR, 0.0, 0.0); 5];
        for y in 0..self.height {
            let up = (f64::from(y) + 0.5) / f64::from(self.height);
            let hz = HZ[0] * (HZ[1] / HZ[0]).powf(up);
            let band = edges.partition_point(|edge| *edge <= hz) - 1;
            let best = &mut peaks[band];
            for (x, column) in (0..).zip(&self.grid.levels) {
                let db = column[y as usize];
                if db > best.0 {
                    let time = (x as f32 + 0.5) * self.seconds / self.width as f32;
                    *best = (db, time + from, hz.round());
                }
            }
        }
        let bands: Vec<_> = edges
            .windows(2)
            .zip(peaks)
            .filter(|(_, (db, _, _))| *db > FLOOR)
            .map(|(range, (db, second, hz))| {
                json!({
                    "range_hz":range, "peak_db":db, "at_second":second, "near_hz":hz
                })
            })
            .collect();
        let mut result = json!({
            "columns": self.width, "rows": self.height, "from": from, "seconds": self.seconds,
            "hz": HZ, "scale":"log", "rate_hz": RATE, "window_frames": Columns::WINDOW_FRAMES,
            "floor_db": FLOOR, "peak_db": self.peak, "bands": bands
        });
        if include_cells {
            // Unsigned half-decibels above the floor, lowest frequency first in each column.
            let levels: Vec<_> = self
                .grid
                .levels
                .iter()
                .flatten()
                .map(|db| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "saturating quantisation of one cell"
                    )]
                    let cell = ((db - FLOOR) / STEP).round() as u8;
                    cell
                })
                .collect();
            result["step_db"] = json!(STEP);
            result["columns_base64"] = json!(STANDARD.encode(levels));
        }
        result
    }

    /// Even a completely silent file must stay dark.
    pub(super) fn intensity(&self, db: f32) -> f32 {
        if db <= FLOOR {
            0.0
        } else {
            ((db - self.peak.max(FLOOR + 70.0)) / 70.0 + 1.0).clamp(0.0, 1.0)
        }
    }
}
