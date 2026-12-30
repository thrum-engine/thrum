//! Water features selected before device preparation.
use crate::{Optics, interaction, query};

/// Physical and mesh settings. Named sea states belong to the game.
#[derive(Clone, Copy, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "individual water capabilities are independently admitted"
)]
pub struct Profile {
    /// Ambient wave field configuration.
    pub waves: thrum_sea::Profile,
    /// Omit the ambient wave field and its prepared resources. The map and
    /// interaction waves remain available. Surf requires the ambient field.
    pub omit_waves: bool,
    /// Minimum wavelength in metres for body forces. Whole wind bands below it
    /// are display-only. None admits all bands.
    pub smallest_force_wavelength_m: Option<f64>,
    /// Deep-water backscatter divided by extinction, RGB in zero through one.
    /// The game supplies its water type; the default is a pure absorber.
    pub deep_scatter: [f32; 3],
    /// Optional see-through water and screen-space reflections.
    pub optics: Option<Optics>,
    /// Allow level water to reflect off-screen opaque scenery. Requires scene reflection in optics.
    pub scene_mirror: bool,
    /// Suppress the standing rain film even when a hollows wetness provider is installed.
    /// The forward wet material and ordinary shore film can still be enabled.
    pub omit_standing_film: bool,
    /// Compose the view through water when some of the lens is submerged. Requires optics.
    pub underwater: bool,
    /// Refract the view as water reaches or drains off the camera glass.
    /// Requires underwater composition. Leave off for a bare eye or a probe.
    pub wet_lens: bool,
    /// Draw underwater Sun focusing when the scene prepares this capability.
    pub caustics: bool,
    /// March the modulated Sun beam through submerged camera paths. Requires the Sun-path provider.
    pub shafts: bool,
    /// Optional body query capacity and age limits.
    pub query: Option<query::QueryLimits>,
    /// Optional interaction waves and their capacity.
    pub interaction: Option<interaction::Limits>,
    /// Give sub-metre source waves their own 2 cm interaction level. Requires interaction waves.
    pub fine_interaction: bool,
    /// Pin the interaction windows to this world x/z in metres. The near
    /// window covers 16 m at 6.25 cm instead of following a body or the
    /// latest impulse across 64 m. Useful for a fixed group of ripples.
    pub ripple_focus: Option<[f64; 2]>,
    /// Maximum renewal period of carried detail in a current. None selects four seconds.
    pub carriage_period: Option<std::time::Duration>,
    /// Draw view-local falling rain streaks from the committed rain interval and shelter.
    pub rain_streaks: bool,
}
