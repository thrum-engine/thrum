//! Airborne weather for one view. Surface rain belongs to the scene.
use std::sync::{Arc, Mutex, PoisonError};

use crate::contribution::SceneContribution;
use bytemuck::{Pod, Zeroable};

mod gpu;
#[cfg(test)]
mod tests;

/// Maximum number of nearby lights in the airborne uniform.
pub const LAMPS: usize = 8;

/// Minimum lightning intensity that activates both the surface flash and airborne bolt pass.
pub const BOLT_MIN_INTENSITY: f32 = 0.01;
/// A lamp as `rain/particles.wgsl` reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Lamp {
    /// Position and radius of influence.
    pub at_reach: [f32; 4],
    /// Colour and outer cone.
    pub light_outer: [f32; 4],
    /// Direction and inner cone.
    pub toward_inner: [f32; 4],
}

/// One picture's airborne weather uniform. `rain/particles.wgsl` declares the exact same layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Falling {
    /// Rain velocity xyz (m/s) and rain intensity 0..1 (w).
    pub goes: [f32; 4],
    /// Snow velocity xyz (m/s) and snowfall intensity 0..1 (w).
    pub snow_goes: [f32; 4],
    /// Rain wrapping boxes `[offset_x, offset_y, offset_z, side]`.
    pub boxes: [[f32; 4]; 3],
    /// Snow wrapping boxes `[offset_x, offset_y, offset_z, side]`.
    pub snow_boxes: [[f32; 4]; 3],
    /// Rain laps 0..2 and active lamp count (w).
    pub laps: [u32; 4],
    /// Snow laps 0..2 and weather detail tier 0..3 (w).
    pub snow_laps: [u32; 4],
    /// Wind travel xz, clock seconds, and inverse render height.
    pub air: [f32; 4],
    /// Ground fog density (x), dust intensity (y), snow cover (z), wind/leaf drive (w).
    pub medium: [f32; 4],
    /// Mean wind xz (xy), fog base altitude y (z), fog scale height m (w).
    pub wind_meta: [f32; 4],
    /// Lightning strike world position xyz and flash intensity (w).
    pub bolt: [f32; 4],
    /// Lightning seed (x), is_ground 0/1 (y), fog march steps (z), quality particle percent (w).
    pub bolt_meta: [u32; 4],
    /// Nearest lights in this view.
    pub lamps: [Lamp; LAMPS],
}

type Shared = Arc<Mutex<Option<Falling>>>;

/// Draw veil.
pub const FLAG_VEIL: u8 = 1 << 0;
/// Draw rain.
pub const FLAG_RAIN: u8 = 1 << 1;
/// Draw snow.
pub const FLAG_SNOW: u8 = 1 << 2;
/// Draw spindrift.
pub const FLAG_SPINDRIFT: u8 = 1 << 3;
/// Draw sand.
pub const FLAG_SAND: u8 = 1 << 4;
/// Draw leaves.
pub const FLAG_LEAVES: u8 = 1 << 5;
/// Draw bolt.
pub const FLAG_BOLT: u8 = 1 << 6;
/// Draw shafts.
pub const FLAG_SHAFTS: u8 = 1 << 7;

/// The draws active for one prepared airborne weather record.
#[derive(Clone, Copy, Default)]
pub struct ActiveDraws {
    flags: u8,
    tier_percent: u32,
}

impl ActiveDraws {
    /// Whether this pass is active.
    pub const fn has(self, flag: u8) -> bool {
        (self.flags & flag) != 0
    }
}

/// Decide which airborne weather sub-passes should run for a uniform record.
pub fn active_draws(falling: &Falling) -> ActiveDraws {
    let wind_speed = falling.wind_meta[0].hypot(falling.wind_meta[1]);
    let rain = falling.goes[3] > 0.002;
    let snow = falling.snow_goes[3] > 0.002;
    let spindrift = (falling.medium[2] > 0.35 && wind_speed > 7.5)
        || (falling.snow_goes[3] > 0.35 && wind_speed > 8.5);
    let fog = falling.medium[0] > 0.005;
    let dust = falling.medium[1] > 0.01;
    let leaves = falling.medium[3] > 0.02;
    let flash = falling.bolt[3] > BOLT_MIN_INTENSITY;
    let bolt = flash && falling.bolt_meta[1] != 0;
    let veil = rain || snow || fog || dust || flash;
    let shafts = fog && (falling.goes[3] + falling.snow_goes[3]) < 0.55;
    let tier_percent = falling.bolt_meta[3].clamp(10, 100);
    let mut flags = 0_u8;
    if veil {
        flags |= FLAG_VEIL;
    }
    if rain {
        flags |= FLAG_RAIN;
    }
    if snow {
        flags |= FLAG_SNOW;
    }
    if spindrift {
        flags |= FLAG_SPINDRIFT;
    }
    if dust {
        flags |= FLAG_SAND;
    }
    if leaves {
        flags |= FLAG_LEAVES;
    }
    if bolt {
        flags |= FLAG_BOLT;
    }
    if shafts {
        flags |= FLAG_SHAFTS;
    }
    ActiveDraws {
        flags,
        tier_percent,
    }
}

/// Per-view handoff of the complete airborne weather record.
#[derive(Default)]
pub struct Publication {
    shared: Shared,
}

impl Publication {
    /// Construct the pass once, when weather first needs it.
    pub fn drawer(&self) -> Box<dyn SceneContribution> {
        Box::new(gpu::Drawer::new(Arc::clone(&self.shared)))
    }

    /// Clear the previous frame whenever this scene has no airborne weather.
    pub fn publish(&self, value: Option<&Falling>) {
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = value.copied();
    }

    /// Snapshot of the uniform last sent to this view.
    pub fn current(&self) -> Option<Falling> {
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
