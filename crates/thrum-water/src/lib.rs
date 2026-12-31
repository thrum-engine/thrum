//! Shared water, lit by the scene's lent environment. The host owns all clocks and submission.
mod bounds;
use bounds::{lens_ambient_reach, offshore_bound, surf_cache_bounds, surf_horizontal};
/// The render projection of ground stores.
mod canopy;
mod column;
mod contribution;
mod crest;
mod error;
pub use error::WaterError;
mod falls;
pub use falls::{FallContacts, FallsProfile};
mod flow;
mod river_work;
pub use river_work::RiverWorkTap;
mod surveyed_flow;
pub use flow::RiverInspection;
pub use surveyed_flow::{BandSupport, SurveyedFlow};
pub mod foam;
#[cfg(test)]
mod fresnel_tests;
pub mod interaction;
pub mod liquid;
mod live_waves;
pub mod map_gpu;
mod optics;
mod overlay;
mod prepare;
use prepare::{WaterDrawKey, WaterPassKey};
mod profile;
mod report;
pub use optics::mirror::{MIRROR_PROJECTION_WGSL, MIRROR_SHARP_WGSL};
pub use prepare::SURFACE_PASS;
pub use profile::Profile;
pub use report::{MirrorViewDraw, WaterCameraReport, WaterReport};
pub mod quality;
pub mod query;
mod rain;
pub use rain::{RAIN_GAIN_WGSL, RAIN_STREAKS_PASS, RainImpactReport, SpatialRain};
mod records;
#[cfg(test)]
mod sampling_tests;
mod sight;
mod surf;
mod underwater;
pub use underwater::history::LensTap;
mod wave_history;
mod wave_quality;
pub mod wet_ground;

mod caustics;

pub use caustics::{CausticProjection, CausticTap, shafts::ShaftTap};
pub use live_waves::{ForcingWitness, LiveForcing};
pub use optics::{BodyBounds, Cavity, GatherTap, Optics, OpticsBodies, OpticsPaths};
pub use overlay::{FieldOverlay, OverlaySelection};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
pub use surf::cache::{SurfTap, SurfWitness};
use thrum_render::contribution::{
    ContributionFrame, ContributionPasses, EffectGraph, FeatureEntry, QualityError,
    QualityInvalidation, QualityKnob, QualitySettings, SceneSurface,
};
use thrum_sea::display_seconds;
use thrum_sea_model::Spectrum;
use thrum_water_model::Map;

use thrum_render::abi::VIEW_BINDINGS_WGSL as VIEW_RECORDS;

// Open wind crests and plunging sheets supply different spray sources.
// Plain surf and flow do not need the particle tail.
enum FoamSource {
    OpenWater,
    Surf,
    Plunging,
    Flow,
}

/// The Sun-path receiver for a scene that may get [`Water`] with caustics while it runs. It
/// declares no shader binding until then.
#[must_use]
pub fn dormant_sun_path() -> thrum_render::sun_path::SunPathProvider {
    caustics::provider().disabled()
}

/// The single water slot of a scene. All body, wave, buoyancy,
/// interaction, shoreline and rain producers share one world clock.
pub struct WaterFeature {
    report: Arc<Mutex<WaterReport>>,
    map: Arc<Mutex<Map>>,
    mapped: bool,
    body: usize,
    spectrum: Spectrum,
    live_waves: Option<live_waves::LiveWaves>,
    overlay: Option<OverlaySelection>,
    recorded_overlay: u32,
    crest_wind: Option<[f32; 2]>,
    recorded_crest: crest::Crests,
    history: ViewHistory,
    camera: (u8, [f32; 3]),
    recorded_forcing: Option<ForcingWitness>,
    long_variances: [[f32; 4]; 8],
    recovery: [[f32; 4]; 3],
    full_long_covariance: [f32; 3],
    height_rms: f32,
    mirror_roughness: optics::MirrorRoughness,
    layer_heights: [f32; 4],
    force_heights: [f32; 4],
    display_only: [bool; 3],
    raised: wave_quality::Raised,
    sheets: sight::Sheets,
    offshore_base: [f32; 2],
    offshore_displacement: [f32; 2],
    foam_source: FoamSource,
    surf_cache_bounds: Option<[f32; 3]>,
    lens_horizontal: f64,
    surf_reach: f32,
    /// What the effective profile is resolved from: the scene's own profile.
    requested: Profile,
    /// The scene's profile with the presentation capabilities the quality selection leaves off.
    profile: Profile,
    quality: quality::Resolved,
    projection: CausticProjection,
    quality_support: quality::Support,
    quality_request: quality::Control,
    carried: Option<Box<prepare::Carried>>,
    query: Option<query::QueryMailbox>,
    interaction: Option<interaction::Mailbox>,
    interaction_tap: Option<interaction::WitnessTap>,
    foam: Option<foam::Whitewater>,
    impact_wind: Option<[f32; 2]>,
    foam_tap: Option<foam::Tap>,
    falls: Option<falls::Falls>,
    surf_tap: Option<SurfTap>,
    river_tap: Option<RiverWorkTap>,
    caustic_tap: Option<CausticTap>,
    caustics_direct_sun: Arc<AtomicBool>,
    lens_tap: Option<LensTap>,
    shaft_tap: Option<ShaftTap>,
    gather_tap: Option<GatherTap>,
    foam_pattern: Option<thrum_asset_gpu::ProductLease>,
    opaque: OpticsBodies,
    underwater: Option<underwater::Underwater>,
    prepared: Option<prepare::WaterWorldState>,
    rain_quality: Option<QualitySettings>,
    spatial_rain: Option<SpatialRain>,
    light_quality: Option<QualitySettings>,
    optics_quality: Option<QualitySettings>,
    mirror_quality: Option<QualitySettings>,
    foam_quality: Option<QualitySettings>,
    cache_quality: QualitySettings,
    submitted_cache_levels: u32,
    submitted_mesh_density: u32,
    cache_cadence: wave_quality::Cadence,
    cascade_cadence: wave_quality::Cadence,
    flow: Option<flow::Flow>,
    flow_query_pending: Option<f64>,
    rivers_enabled: bool,
    world_previous: Option<records::Presentation>,
    recorded: Option<records::Presentation>,
    invalid: bool,
}
/// The water builder also serves as the feature once attached.
pub use WaterFeature as Water;

/// Per-camera reprojection data. A second player must never advance
/// an absent first player's history or inherit their underwater lens.
#[derive(Default)]
pub struct WaterViewState {
    environment: Option<thrum_render::atmosphere::EnvironmentProducts>,
    images: prepare::camera::Images,
    history: ViewHistory,
}

#[derive(Default)]
struct ViewHistory {
    eye: Option<[f32; 3]>,
    previous: Option<records::Presentation>,
    previous_crest: Option<crest::Crests>,
}

// A mapped scene may start with a hollows body anywhere in world space.
// Its reference row is needed for shared surface parameters. Each tile still
// reads its own level from the map.
fn reference_row(map: &Map, body: usize) -> thrum_water_model::Row {
    let point = match &map.body(body).expect("prepared water body").kind {
        thrum_water_model::BodyKind::Hollows(hollows) => {
            let (origin, spacing, _) = hollows.lattice();
            origin.map(|axis| axis + 0.5 * spacing)
        }
        _ => [0.0; 2],
    };
    map.row(body, point)
}

impl Water {
    /// Declare a sea surface for the selected map body. Stage changes are read at frame boundaries.
    /// # Errors
    /// Rejects nonfinite map samples or unsupported wave configurations during preparation.
    pub fn new(
        map: Arc<Mutex<Map>>,
        body: usize,
        spectrum: Spectrum,
        profile: Profile,
    ) -> Result<Self, WaterError> {
        Self::configure(map, body, spectrum, profile, false)
    }

    /// Draw every body of the map on the same wave field and surface pass.
    /// Geometry is kept separate by body, while ownership comes from the map.
    ///
    /// # Errors
    /// Rejects an empty map or invalid spectrum or water type.
    pub fn mapped(
        map: Arc<Mutex<Map>>,
        spectrum: Spectrum,
        profile: Profile,
    ) -> Result<Self, WaterError> {
        Self::configure(map, 0, spectrum, profile, true)
    }

    /// Read a tick-published sea field and its paired shelter for a sea, basin or authored chart.
    /// The game seeds the field at tick zero, before the first rendered view.
    ///
    /// # Errors
    /// Requires ambient waves and excludes hollows, prepared surf, flow bands, rain and interaction waves.
    pub fn with_live_waves(
        mut self,
        field: Arc<Mutex<Option<LiveForcing>>>,
    ) -> Result<Self, WaterError> {
        let map = self.map.lock().map_err(|_| WaterError::UnavailableMap)?;
        if self.profile.omit_waves
            || map.surf_profile().is_some()
            || (0..)
                .map_while(|id| map.body(id))
                .any(|body| matches!(body.kind, thrum_water_model::BodyKind::Hollows(_)))
            || self.interaction.is_some()
            || self.rain_quality.is_some()
            || self.flow.is_some()
        {
            return Err(WaterError::InvalidSpectrum(
                "live forcing requires sea, basins or authored charts without surf, flow bands, rain or interaction waves".into(),
            ));
        }
        drop(map);
        if let Some(query) = &mut self.query {
            query.set_live_forcing(Arc::clone(&field), self.display_only);
        }
        self.live_waves = Some(live_waves::LiveWaves::new(field));
        self.apply_quality();
        Ok(self)
    }

    /// Connect a committed physical rain domain to the water map and
    /// its view. Query exposure and the display read the same provider.
    /// # Errors
    /// Requires rain bands, ambient waves and a working map.
    pub fn with_spatial_rain(mut self, field: SpatialRain) -> Result<Self, WaterError> {
        let mut map = self.map.lock().map_err(|_| WaterError::UnavailableMap)?;
        let Some(model) = map.rain().filter(|_| self.rain_quality.is_some()) else {
            return Err(WaterError::UnsupportedMap(
                "spatial rain requires rain bands",
            ));
        };
        let model = model.clone().with_exposure(Arc::new(field.clone()));
        map.set_rain(Some(model));
        drop(map);
        self.rain_quality = Some(rain::quality(true));
        self.spatial_rain = Some(field);
        self.profile.rain_streaks = true;
        self.requested.rain_streaks = true;
        Ok(self)
    }

    /// Prepare the optional post-reconstruction field overlay for this surface.
    #[must_use]
    pub fn with_field_overlay(mut self, selection: OverlaySelection) -> Self {
        if let Some(query) = &self.query {
            query.inspect(selection.clone());
        }
        self.overlay = Some(selection);
        self
    }

    /// Shape the resolved crests of a still-water surface with a fixed wind.
    /// Use the same wind the scene supplies to its wave spectrum and foam.
    /// A live forcing field supplies its own wind whenever it publishes a view.
    #[must_use]
    pub fn with_crest_wind(mut self, metres_per_second: [f32; 2]) -> Self {
        let [x, z] = metres_per_second;
        if !self.profile.omit_waves && x.hypot(z).is_finite() && x.hypot(z) > 8.0 {
            self.crest_wind = Some(metres_per_second);
        }
        self.apply_quality();
        self
    }

    /// Whether the crest spray of thrown water is emitted and drawn at the resolved quality.
    fn spray(&self) -> bool {
        !self.quality.absent.contains(&quality::Setting::ThrownWater)
            && self.quality.runs.level(quality::Setting::ThrownWater) > 0
    }

    /// Draw the water at a quality preset, or at a level for each quality setting. With none
    /// named the water is [`quality::Preset::High`]. The physical profile, and so every body
    /// query's answer, is the same at every selection.
    ///
    /// # Panics
    /// If a previous holder of the water's quality request panicked.
    #[must_use]
    pub fn with_quality(mut self, selection: impl Into<quality::Selection>) -> Self {
        self.quality_request
            .0
            .lock()
            .expect("water quality request")
            .selection = None;
        self.quality.asked = selection.into();
        self.apply_quality();
        self
    }

    /// Select how refracted rays deliver light to the bed. The surface,
    /// receiver, depth planes and subsequent optical filtering stay shared.
    #[must_use]
    pub fn with_caustic_projection(mut self, projection: CausticProjection) -> Self {
        self.projection = projection;
        self
    }

    /// The quality selection asked for and the one that runs. Before the first preparation it
    /// is resolved with no device limit.
    #[must_use]
    pub fn quality(&self) -> &quality::Resolved {
        &self.quality
    }

    /// A handle that asks for another quality selection while the water runs. The host
    /// re-prepares the water's presentation before its next frame and resets reconstruction
    /// history; the tick's state (interaction waves, the query's mailbox and ring, and the foam
    /// stocks) is kept.
    #[must_use]
    pub fn quality_control(&self) -> quality::Control {
        self.quality_request.clone()
    }

    fn present(&self) -> quality::Present {
        quality::Present {
            optics: self.requested.optics.is_some(),
            mirrors: self.requested.scene_mirror,
            caustics: self.requested.caustics,
            shafts: self.requested.shafts,
            foam: self.foam.is_some(),
            thrown_water: self.impact_wind.is_some()
                || self.foam.is_some()
                    && (self.requested.interaction.is_some()
                        || match self.foam_source {
                            FoamSource::Plunging => true,
                            FoamSource::OpenWater => {
                                self.crest_wind.is_some() || self.live_waves.is_some()
                            }
                            FoamSource::Surf | FoamSource::Flow => false,
                        }),
        }
    }

    /// Compute the effective profile for a device's quality support without mutating accepted state.
    #[cfg(not(target_arch = "wasm32"))]
    fn effective_profile_for(&self, support: quality::Support) -> Profile {
        if self.quality_support == support {
            return self.profile;
        }
        let resolved = quality::resolve(self.quality.asked, self.present(), support);
        let runs = resolved.runs;
        let mut profile = self.requested;
        profile.scene_mirror &= runs.level(quality::Setting::Reflections) > 0;
        profile.caustics &= runs.level(quality::Setting::Caustics) > 0;
        profile.shafts &= runs.level(quality::Setting::Shafts) > 0;
        profile
    }

    /// Resolve the asked selection and set the effective profile and every knob from it.
    fn apply_quality(&mut self) {
        let resolved = quality::resolve(self.quality.asked, self.present(), self.quality_support);
        let runs = resolved.runs;
        let mut profile = self.requested;
        profile.scene_mirror &= runs.level(quality::Setting::Reflections) > 0;
        profile.caustics &= runs.level(quality::Setting::Caustics) > 0;
        profile.shafts &= runs.level(quality::Setting::Shafts) > 0;
        self.profile = profile;
        self.light_quality = profile
            .caustics
            .then(|| quality::shape(&caustics::quality::settings(profile.shafts), runs));
        self.optics_quality = profile
            .optics
            .map(|_| quality::shape(&optics::quality::settings(), runs));
        self.mirror_quality = profile
            .scene_mirror
            .then(|| quality::shape(&optics::mirror::quality(), runs));
        self.foam_quality = self
            .foam
            .as_ref()
            .map(|_| quality::shape(&foam::quality(), runs));
        self.cache_quality = quality::shape(&wave_quality::settings(), runs);
        self.quality = resolved;
    }

    #[expect(
        clippy::too_many_lines,
        reason = "validated profile and prepared water capability state are constructed together"
    )]
    fn configure(
        map: Arc<Mutex<Map>>,
        body: usize,
        spectrum: Spectrum,
        mut profile: Profile,
        mapped: bool,
    ) -> Result<Self, WaterError> {
        if profile
            .smallest_force_wavelength_m
            .is_some_and(|wavelength| !wavelength.is_finite() || wavelength <= 0.0)
        {
            return Err(WaterError::InvalidForceWavelength);
        }
        if profile.omit_waves && profile.caustics && profile.interaction.is_none() {
            return Err(WaterError::MissingCausticWaves);
        }
        let spectrum = if profile.omit_waves {
            Spectrum::still()
        } else {
            spectrum
        };
        if profile
            .carriage_period
            .is_some_and(|period| period.is_zero())
        {
            return Err(WaterError::InvalidCarriagePeriod);
        }
        if ((profile.fine_interaction || profile.ripple_focus.is_some())
            && profile.interaction.is_none())
            || profile
                .ripple_focus
                .is_some_and(|p| !p.into_iter().all(f64::is_finite))
            || profile.interaction.is_some_and(|limits| {
                limits.bodies > 64 || limits.impulses > 64 || !(1..=16).contains(&limits.solves)
            })
        {
            return Err(WaterError::InvalidInteractionLimits);
        }
        profile.optics = profile.optics.filter(|optics| optics.paths.any());
        if (profile.scene_mirror
            && !profile
                .optics
                .is_some_and(|optics| optics.paths.scene_reflection))
            || (profile.wet_lens && !profile.underwater)
            || (profile.underwater
                && !profile
                    .optics
                    .is_some_and(|optics| optics.paths.see_through))
            || profile.optics.is_some_and(|optics| !optics.valid())
            || profile
                .deep_scatter
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(WaterError::InvalidOptics);
        }
        let long_waves =
            thrum_sea_model::LongWaves::new(spectrum.long.clone(), profile.waves.choppiness)
                .map_err(|e| WaterError::InvalidSpectrum(format!("long waves: {e:?}")))?;
        let contraction =
            thrum_sea_model::contraction_bound(&spectrum.long, profile.waves.choppiness)
                .map_err(|e| WaterError::InvalidSpectrum(format!("long waves: {e:?}")))?;
        if contraction >= thrum_sea::LONG_WAVE_CONTRACTION_LIMIT {
            return Err(WaterError::InvalidSpectrum(
                "ambient long-wave contraction must be below 0.9".into(),
            ));
        }
        if spectrum.long.len() > column::COMPONENT_LIMIT
            || !spectrum.tail_slope_variance.is_finite()
            || spectrum.tail_slope_variance < 0.0
        {
            return Err(WaterError::InvalidSpectrum(
                "requires at most 192 long components and finite nonnegative slope variance".into(),
            ));
        }
        let guard = map.lock().map_err(|_| WaterError::UnavailableMap)?;
        let declaration = guard.body(body).ok_or(WaterError::UnknownBody(body))?;
        if !mapped && !matches!(declaration.kind, thrum_water_model::BodyKind::Sea) {
            return Err(WaterError::UnsupportedBody);
        }
        let row = reference_row(&guard, body);
        let offshore_displacement = offshore_bound(&spectrum, profile.waves.choppiness);
        let lens_ambient = lens_ambient_reach(&spectrum, profile.waves.choppiness);
        let lens_horizontal = guard
            .surf_profile()
            .map_or(f64::from(lens_ambient), |surf| {
                surf_horizontal(surf, &spectrum, lens_ambient, profile.waves.choppiness)
            });
        // The lens filters short waves. Raster visibility needs the full
        // ambient bound, plus shoaling, throw and any overturning sheet.
        let surf_reach = guard.surf_profile().map_or(0.0, |surf| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "round outward to GPU metres"
            )]
            let reach = surf_horizontal(surf, &spectrum, 0.0, profile.waves.choppiness) as f32;
            reach.next_up()
        });
        let surf_cache_bounds = if profile.interaction.is_none() {
            surf_cache_bounds(
                &guard,
                &spectrum,
                offshore_displacement,
                profile.waves.choppiness,
            )
        } else {
            None
        };
        let rain_quality =
            (!profile.omit_waves && guard.rain().is_some()).then(|| rain::quality(false));
        let flow = (!profile.omit_waves && mapped && guard.flow_bands().is_some())
            .then(|| flow::Flow::new(&guard));
        let foam_source = if flow.is_some() {
            FoamSource::Flow
        } else if mapped
            && !profile.omit_waves
            && let Some(surf) = guard.surf_profile()
        {
            if surf.section.breaker().is_some() {
                FoamSource::Plunging
            } else {
                FoamSource::Surf
            }
        } else {
            FoamSource::OpenWater
        };
        drop(guard);
        if !row.level.is_finite() {
            return Err(WaterError::InvalidLevel);
        }
        let layer_heights = records::layer_heights(&spectrum);
        let display_only = spectrum.cascades.each_ref().map(|band| {
            band.longest_wavelength()
                .zip(profile.smallest_force_wavelength_m)
                .is_some_and(|(longest, cutoff)| longest < cutoff)
        });
        let mut force_heights = layer_heights;
        for (visual, height) in display_only.into_iter().zip(&mut force_heights[1..]) {
            if visual {
                *height = 0.0;
            }
        }
        let underwater = profile
            .underwater
            .then(|| underwater::Underwater::new(long_waves.clone(), &spectrum, layer_heights));
        let query = profile
            .query
            .filter(|limits| limits.points != 0)
            .map(|limits| {
                let mailbox =
                    query::QueryMailbox::new(limits, Arc::clone(&map), long_waves, force_heights);
                if rain_quality.is_some() {
                    let variance = |band: &[thrum_sea_model::Component]| {
                        band.iter().map(|wave| 0.5 * wave.amplitude.powi(2)).sum()
                    };
                    let variances = [
                        variance(&spectrum.long),
                        variance(spectrum.cascades[0].components()),
                        variance(spectrum.cascades[1].components()),
                        variance(spectrum.cascades[2].components()),
                    ];
                    mailbox.with_rain(
                        std::array::from_fn(|i| {
                            if force_heights[i] > 0.0 {
                                variances[i]
                            } else {
                                0.0
                            }
                        }),
                        profile.carriage_period,
                        flow.is_some(),
                    )
                } else {
                    mailbox
                }
            });
        let mut water = Self {
            report: Arc::default(),
            map,
            mapped,
            body,
            live_waves: None,
            overlay: None,
            recorded_overlay: 0,
            crest_wind: None,
            recorded_crest: bytemuck::Zeroable::zeroed(),
            history: ViewHistory::default(),
            camera: (0, [0.; 3]),
            recorded_forcing: None,
            long_variances: records::long_variances(&spectrum.long),
            recovery: {
                let bands = records::recovery::moments(&spectrum);
                records::recovery::blend(bands, bands, 0.0)
            },
            full_long_covariance: records::long_covariance(&spectrum.long, 0.0),
            height_rms: records::height_rms(&spectrum),
            mirror_roughness: profile
                .optics
                .map_or_else(optics::MirrorRoughness::default, |_| {
                    optics::MirrorRoughness::new(
                        &spectrum,
                        profile.waves.choppiness,
                        layer_heights[3],
                    )
                }),
            layer_heights,
            force_heights,
            display_only,
            raised: wave_quality::Raised::default(),
            sheets: sight::Sheets::default(),
            offshore_base: offshore_displacement,
            offshore_displacement,
            foam_source,
            surf_cache_bounds,
            lens_horizontal,
            surf_reach,
            underwater,
            spectrum,
            requested: profile,
            profile,
            quality: quality::Resolved::default(),
            quality_support: quality::Support::default(),
            quality_request: quality::Control::default(),
            projection: CausticProjection::default(),
            carried: None,
            query,
            interaction: profile.interaction.map(|limits| {
                interaction::Mailbox::new(limits, profile.fine_interaction, profile.ripple_focus)
            }),
            interaction_tap: None,
            foam: None,
            impact_wind: None,
            foam_tap: None,
            falls: None,
            surf_tap: None,
            river_tap: None,
            caustic_tap: None,
            caustics_direct_sun: Arc::new(AtomicBool::new(true)),
            lens_tap: None,
            shaft_tap: None,
            gather_tap: None,
            foam_pattern: None,
            opaque: OpticsBodies::default(),
            prepared: None,
            rain_quality,
            spatial_rain: None,
            light_quality: profile
                .caustics
                .then(|| caustics::quality::settings(profile.shafts)),
            optics_quality: profile.optics.map(|_| optics::quality::settings()),
            mirror_quality: profile.scene_mirror.then(optics::mirror::quality),
            foam_quality: None,
            cache_quality: wave_quality::settings(),
            submitted_cache_levels: 0,
            submitted_mesh_density: 0,
            cache_cadence: wave_quality::Cadence::default(),
            cascade_cadence: wave_quality::Cadence::default(),
            flow,
            flow_query_pending: None,
            rivers_enabled: true,
            world_previous: None,
            recorded: None,
            invalid: true,
        };
        water.apply_quality();
        Ok(water)
    }
    /// Register the profile's direct-Sun receiver even when launching with caustics off.
    /// A disabled registration declares no shader bindings or resources.
    #[must_use]
    pub fn sun_path_provider(&self) -> Option<thrum_render::sun_path::SunPathProvider> {
        self.requested.caustics.then(|| {
            if self.profile.caustics {
                caustics::provider()
            } else {
                caustics::provider().disabled()
            }
        })
    }

    /// Read-only preparation report handle; no per-frame polling is required by the water.
    pub fn report(&self) -> Arc<Mutex<WaterReport>> {
        Arc::clone(&self.report)
    }
    /// Tick-page writer and answer mailbox for query-enabled water.
    pub fn query_mailbox(&self) -> Option<query::QueryMailbox> {
        self.query.clone()
    }
    /// Tick-page writer for body reactions and impacts.
    pub fn interaction_mailbox(&self) -> Option<interaction::Mailbox> {
        self.interaction.clone()
    }
    /// Select a single control for a paired river cost inspection.
    /// This does not change the play quality settings.
    ///
    /// # Errors
    /// Requires a registered river with flow, before device preparation.
    pub fn inspect_river(&mut self, control: RiverInspection) -> Result<(), &'static str> {
        if self.prepared.is_some() {
            return Err("select the inspection before preparation");
        }
        let flow = self
            .flow
            .as_mut()
            .ok_or("inspection requires a flow field")?;
        flow.inspection = Some(control);
        Ok(())
    }

    /// Attach a diagnostic receiver before transferring the contribution to the host.
    pub fn tap_interaction(&mut self) -> interaction::WitnessTap {
        self.interaction_tap
            .get_or_insert_with(Default::default)
            .clone()
    }
    /// Declare the falls of the named map rivers, using the corresponding stored samples.
    ///
    /// # Errors
    /// Refuses unmapped water, missing or duplicate rivers, invalid settings and empty fall records.
    pub fn enable_falls(
        &mut self,
        records: Vec<(usize, thrum_water_model::FallSamples)>,
        profile: FallsProfile,
    ) -> Result<(), WaterError> {
        let map = self.map.lock().map_err(|_| WaterError::UnavailableMap)?;
        let mut seen = std::collections::BTreeSet::new();
        if !self.mapped
            || !profile.valid()
            || records.is_empty()
            || records.iter().any(|(river, record)| {
                !seen.insert(*river)
                    || !map
                        .river(*river)
                        .is_some_and(|river| river.gauges == record.gauges())
                    || record.segment_capacity() == 0
            })
        {
            return Err(WaterError::InvalidFalls);
        }
        for (_, samples) in &records {
            map.validate_falls(samples).map_err(WaterError::FallMap)?;
        }
        self.falls = Some(falls::Falls::new(records, profile, &map));
        Ok(())
    }

    /// Set solid surfaces on the way from a waterfall lip to the pool.
    /// The triangles are in world metres and may use either winding.
    /// Supply the static contact geometry after enabling the falls and
    /// before preparing the water. An empty set restores free flight.
    /// Keep the returned survey to wet the same surfaces on fixed ticks.
    ///
    /// # Errors
    /// Requires unprepared falls and finite triangle coordinates.
    pub fn set_fall_obstacles(
        &mut self,
        triangles: impl IntoIterator<Item = [[f32; 3]; 3]>,
    ) -> Result<FallContacts, WaterError> {
        if self.prepared.is_some() {
            return Err(WaterError::InvalidFalls);
        }
        self.falls
            .as_mut()
            .ok_or(WaterError::InvalidFalls)?
            .set_obstacles(triangles)
    }

    /// Draw impact crowns on still water without transporting a foam field.
    /// Only downward hits admitted by the interaction solver can launch.
    /// Wind is in world X/Z metres per second. With [`Self::enable_foam`]
    /// the foam simulation supplies all spray instead.
    ///
    /// # Errors
    /// Requires a mapped surface, interaction waves and finite wind.
    pub fn enable_impact_spray(&mut self, wind: [f32; 2]) -> Result<(), &'static str> {
        if !self.mapped || self.interaction.is_none() || !wind.into_iter().all(f32::is_finite) {
            return Err("impact spray requires mapped water, interaction waves and finite wind");
        }
        self.impact_wind = Some(wind);
        self.apply_quality();
        Ok(())
    }

    /// Enable transported whitewater and the shore film on mapped water.
    /// Wind is given in world x/z metres per second.
    ///
    /// # Errors
    /// Requires mapped water and a finite wind vector.
    pub fn enable_foam(&mut self, wind: [f32; 2]) -> Result<foam::Input, &'static str> {
        let input = foam::Input::default();
        if !self.mapped || !input.set_wind(wind) {
            return Err("foam requires mapped water and a finite wind vector");
        }
        self.foam = Some(foam::Whitewater {
            input: input.clone(),
            wind,
            long_bounds: column::long_bounds(&self.spectrum.long),
            jacobian_variance: records::jacobian_variance(
                &self.spectrum,
                self.profile.waves.choppiness,
            ),
        });
        self.apply_quality();
        Ok(input)
    }
    /// Attach a diagnostic receiver for submitted foam banks.
    pub fn tap_foam(&mut self) -> foam::Tap {
        self.foam_tap.get_or_insert_with(Default::default).clone()
    }

    /// Observe the same surf cache the submitted geometry consumes.
    pub fn tap_surf(&mut self) -> SurfTap {
        self.surf_tap.get_or_insert_with(Default::default).clone()
    }
    /// Request access to the shaft march's signed result for a submitted-output proof.
    pub fn tap_shafts(&mut self) -> ShaftTap {
        self.shaft_tap.get_or_insert_with(Default::default).clone()
    }

    /// Observe the scene colour and depth consumed by the fall optics gather.
    /// Attach before preparation of a scene with falls and optics enabled.
    pub fn tap_fall_gather(&mut self) -> GatherTap {
        self.gather_tap.get_or_insert_with(Default::default).clone()
    }

    /// Observe the submitted coverage layer without another render. Install
    /// before preparation on a profile with underwater rendering enabled.
    pub fn observe_lens(&mut self, tap: LensTap) {
        self.lens_tap = Some(tap);
    }

    /// Request access to the drawn caustic ladder for a submitted-output proof.
    pub fn tap_caustics(&mut self) -> CausticTap {
        self.caustic_tap
            .get_or_insert_with(Default::default)
            .clone()
    }
    /// Lock-free handle telling the caustic ladder whether direct sunbeams reach the water
    /// (`true` by default). Clearing it under heavy overcast, storm, dust, or solid lake ice
    /// lets the caustic passes sleep cleanly at zero GPU cost until direct sun returns.
    #[must_use]
    pub fn caustics_direct_sun(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.caustics_direct_sun)
    }
    /// Update whether direct sunbeams reach the water surface for caustic focusing.
    pub fn set_caustics_direct_sun(&self, visible: bool) {
        self.caustics_direct_sun.store(visible, Ordering::Relaxed);
    }
    /// Count owned surface fragments, chart lookups and actual refinement
    /// steps in a separate replay. The observed draw is unsuitable for timing.
    /// # Errors
    /// Must be attached before device preparation on a mapped surface.
    pub fn tap_river_work(&mut self) -> Result<RiverWorkTap, &'static str> {
        if self.prepared.is_some() || !self.mapped {
            return Err("attach a river observer before preparation on a map");
        }
        Ok(self.river_tap.get_or_insert_with(Default::default).clone())
    }
    /// Count work in a diagnostic surf cache dispatch. Attach before preparation
    /// and read the counters after the witnessed frame finishes.
    pub fn tap_surf_work(&mut self) -> SurfTap {
        let tap = self.surf_tap.get_or_insert_with(Default::default);
        tap.1 = true;
        tap.clone()
    }
    /// Lend one cooked ranked 2D texture to the whitewater pass.
    /// Attach the lease before preparation so a compact WebGPU draw
    /// reserves a texture slot. Its product can become ready later.
    pub fn lend_foam_pattern(&mut self, pattern: thrum_asset_gpu::ProductLease) {
        self.foam_pattern = Some(pattern);
    }
    /// Actual submitted mesh vertices (including the horizon skirt).
    pub fn vertices(&self) -> u32 {
        self.prepared.as_ref().map_or(0, |p| p.vertices)
    }

    /// Get the input for the frame's opaque body boxes.
    #[must_use]
    pub fn optics_bodies(&self) -> OpticsBodies {
        self.opaque.clone()
    }
    /// Allocated wave and surface resources, for paired cost records.
    pub fn resource_bytes(&self) -> Vec<(String, u64)> {
        self.prepared.as_ref().map_or_else(Vec::new, |p| {
            let mut resources = p
                .ambient
                .as_ref()
                .map_or_else(Vec::new, thrum_sea::Ambient::resource_bytes);
            resources.push((
                "water parameters".into(),
                size_of::<records::Parameters>() as u64,
            ));
            resources.push(("water mesh".into(), p.mesh.size()));
            if let Some(depth) = &p.overlay_depth {
                resources.push(("water overlay depth".into(), depth.bytes()));
            }
            if let Some(indices) = &p.indices {
                resources.push(("water surface triangle indices".into(), indices.size()));
            }
            if let Some(tiles) = &p.hollow_tiles {
                resources.push(("water hollows tile indices".into(), tiles.buffer.size()));
            }
            if let Some(sheet) = &p.sheet {
                resources.extend(sheet.resource_bytes());
            }
            if let Some(mirrors) = &p.mirrors {
                resources.extend(mirrors.resource_bytes());
            }
            if let Some(visibility) = &p.mirror_visibility {
                resources.push(("water mirror opaque visibility".into(), visibility.bytes()));
            }
            if let Some(gather) = &p.gather {
                resources.push(("water gather regions".into(), gather.bytes()));
            }
            if let Some(caustics) = &p.caustics {
                resources.push(("water caustic field".into(), caustics.bytes()));
            }
            if let Some(shafts) = &p.shafts {
                resources.push(("underwater Sun shafts".into(), shafts.bytes()));
            }
            if let Some(map) = &p.map {
                let size = map.texture.size();
                resources.push((
                    "water map lattice".into(),
                    16 * u64::from(size.width)
                        * u64::from(size.height)
                        * u64::from(size.depth_or_array_layers),
                ));
                resources.push(("water map records".into(), map.info.size()));
                if let Some(bytes) = map.hollows_bytes() {
                    resources.push(("water hollows".into(), bytes));
                }
            }
            if let Some(cut) = &p.lens_cut {
                resources.extend(cut.resource_bytes());
            }
            if let Some(history) = &p.wave_history {
                resources.extend(history.resource_bytes());
            }
            if let Some(history) = &p.lens_history {
                resources.push(("water lens coverage history".into(), history.bytes()));
            }
            if let Some(glass) = &p.glass {
                resources.extend(glass.sizes());
            }
            if let Some(surf) = &p.surf {
                resources.extend(surf.bytes());
            }
            if let Some(cache) = &p.surf_cache {
                resources.push((surf::cache::PASS.into(), cache.bytes()));
            }
            if let Some(work) = &p.river_work {
                resources.push(("river work".into(), work.size()));
            }
            if let Some(query) = &p.query {
                resources.extend(query.resource_bytes());
            }
            if let Some(interaction) = &p.interaction {
                resources.extend(interaction.resource_bytes());
            }
            if let Some(foam) = &p.foam {
                resources.extend(foam.resource_bytes());
            }
            if let Some(rain) = &p.rain {
                resources.push((thrum_sea::rain::PASS.into(), rain.bytes()));
            }
            resources
        })
    }
}

struct PreviousReport {
    interaction: Option<interaction::Report>,
    foam: Option<foam::Report>,
    foam_pattern_invalidations: u64,
}

impl Water {
    fn prepare_state(
        &self,
        surface: &SceneSurface<'_>,
        profile: Profile,
        carried: Option<prepare::Carried>,
    ) -> Result<(prepare::WaterWorldState, PreviousReport), thrum_render::runtime::FrameError> {
        let map = self.map.lock().map_err(|_| {
            thrum_render::runtime::FrameError::Scene(WaterError::UnavailableMap.to_string())
        })?;
        let previous_report = {
            let report = self.report.lock().expect("water report");
            PreviousReport {
                interaction: report.interaction,
                foam: report.foam,
                foam_pattern_invalidations: report.foam_pattern_invalidations,
            }
        };
        let prepared = prepare::new(
            surface,
            (profile, self.projection),
            &map,
            self.mapped,
            self.spectrum.long.len(),
            (
                self.live_waves.is_some(),
                self.crest_wind.is_some(),
                (!self
                    .flow
                    .as_ref()
                    .is_some_and(|f| f.inspection == Some(RiverInspection::Rectangle)))
                .then_some(self.offshore_base[0]),
            ),
            self.overlay.as_ref(),
            self.spatial_rain.as_ref(),
            self.query.clone(),
            self.interaction.clone(),
            previous_report.interaction,
            self.foam
                .clone()
                .map(|whitewater| (whitewater, previous_report.foam.unwrap_or_default())),
            (
                self.surf_tap.as_ref().is_some_and(|tap| tap.1),
                self.lens_tap.as_ref(),
                self.river_tap.is_some(),
            ),
            (self.falls.as_ref(), self.gather_tap.as_ref()),
            (
                self.spray(),
                self.impact_wind,
                carried,
                self.foam_pattern.is_some(),
            ),
        )
        .map_err(thrum_render::runtime::FrameError::Scene)?;
        Ok((prepared, previous_report))
    }

    fn install_prepared(
        &mut self,
        prepared: prepare::WaterWorldState,
        reset_query: bool,
        PreviousReport {
            interaction,
            foam,
            foam_pattern_invalidations,
        }: PreviousReport,
    ) {
        if let Some(mailbox) = &self.query
            && prepared.query.is_some()
        {
            if reset_query {
                mailbox.reset_readback();
            }
            mailbox.set_rain_tracks(prepared.map.as_ref());
        }
        if let Some(tap) = &self.lens_tap
            && prepared.lens_history.is_some()
        {
            tap.clear();
        }
        if self.falls.is_some()
            && let Some(tap) = &self.gather_tap
            && let Some(gather) = &prepared.gather
        {
            tap.publish(gather.witness.clone());
        }
        self.prepared = Some(prepared);
        *self.report.lock().expect("water report") = WaterReport {
            players: [None; 4],
            quality: Some(self.quality.clone()),
            kernel_path: Some("portable-wgsl"),
            caustic_projection: self
                .prepared
                .as_ref()
                .and_then(|p| p.caustics.as_ref())
                .map(caustics::Caustics::projection),
            vertices: self.vertices(),
            hollow_surface_vertices: 0,
            bodies: self.prepared.as_ref().expect("prepared").bodies.clone(),
            resources: self.resource_bytes(),
            surface_sampled_textures: self
                .prepared
                .as_ref()
                .and_then(|p| p.surface_sampled_textures),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            river_operations: self.prepared.as_ref().and_then(|p| p.river_operations),
            surface_reads_ground_band: self
                .prepared
                .as_ref()
                .and_then(|p| p.environment.reads_ground_band()),
            interaction,
            underwater_admitted: None,
            lens_history_valid: None,
            foam,
            foam_pattern: None,
            foam_pattern_invalidations,
            rain_drops: None,
            rain_impacts: None,
            flow_bands_ran: None,
            submitted_flow_age: None,
            water_seconds: None,
            prior_water_seconds: None,
            river_depth: None,
            flow_query_evaluations: 0,
            submitted_wind_bands: None,
            submitted_long_cache: None,
            submitted_surface_history_valid: None,
            submitted_forcing: None,
            submitted_forcing_witness: None,
            submitted_surface_indices: None,
            drawn_surface_indices: None,
            drawn_depth_indices: None,
            submitted_mirrors: None,
            submitted_mirror_visibility: false,
        };
        self.history = ViewHistory::default();
        self.world_previous = None;
        self.submitted_cache_levels = 0;
        self.submitted_mesh_density = 0;
        self.cache_cadence = wave_quality::Cadence::default();
        self.cascade_cadence = wave_quality::Cadence::default();
        self.flow_query_pending = None;
        if let Some(flow) = &mut self.flow {
            flow.reset();
        }
        if let Some(tap) = &self.foam_tap {
            *tap.0.lock().expect("foam witness") = None;
        }
        if let Some(tap) = &self.river_tap {
            *tap.0.lock().expect("river work") = None;
        }
        if let Some(tap) = &self.surf_tap {
            *tap.0.lock().expect("surf witness") = None;
        }
        if let Some(tap) = &self.caustic_tap {
            *tap.0.lock().expect("caustic tap") = self
                .prepared
                .as_ref()
                .and_then(|prepared| prepared.caustics.as_ref())
                .map(|caustics| caustics.texture().clone());
        }
        if let Some(tap) = &self.shaft_tap {
            *tap.0.lock().expect("shaft tap") = self
                .prepared
                .as_ref()
                .and_then(|prepared| prepared.shafts.as_ref())
                .map(|shafts| shafts.texture().clone());
        }
    }
}


#[cfg(test)]
mod caustics_sun_tests;
