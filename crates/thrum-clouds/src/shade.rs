use crate::{
    Error, ShapesConfig, ShapesReport, SunProfile, WeatherProfile, WeatherVolumeProfile,
    ground::GroundConfig,
};
use quality::{
    LENGTHEN, LOCAL_LIGHT_AGE, LOCAL_LIGHT_FILL, REFRESH, SUNLIGHT, ground_cadence, scale, settings,
};
use resources::Prepared;
use std::sync::{Arc, Mutex};
use thrum_cloud_model::{Field, HeapedForm, Profile, State, Type};
use thrum_render::{
    atmosphere::SunOpticalDepth,
    contribution::{QualityKnob, QualitySettings},
};

mod attribution;
mod controls;
mod feature;
mod graph;
#[cfg(target_arch = "wasm32")]
mod observation;
mod preparation;
mod quality;
mod resources;
#[cfg(test)]
mod tests;

pub(crate) use attribution::{CostArm, MarchArm};
#[cfg(target_arch = "wasm32")]
pub use observation::{CloudSubmission, VolumeSubmission};

/// Immutable configuration for the Weather and Shade capabilities alone.
#[derive(Clone, Debug)]
pub struct ShadeConfig {
    /// Weather lattice seed.
    pub seed: u32,
    /// Structural weather constants.
    pub model: Profile,
    /// Game-owned type rows, copied once at preparation.
    pub types: Vec<Type>,
    /// Weather-map resolution and age bound.
    pub weather: WeatherProfile,
    /// Weather-volume levels and key interval.
    pub volume: WeatherVolumeProfile,
    /// Sun-ray levels, ground field and cadence bounds.
    pub sun: SunProfile,
}

/// A mailbox for the immutable state of the publication selected for rendering.
/// Publishing here never steps the world or owns a second weather authority.
#[derive(Clone, Default)]
pub struct WeatherInput(Arc<Mutex<Mailbox>>, WeatherPublisher);

/// CPU-only publication handle that stays with the world's fixed-tick owner.
#[derive(Clone, Default)]
pub struct WeatherPublisher(Arc<Mutex<PublishedWeather>>);

#[derive(Clone, Default)]
struct PublishedWeather {
    // Every prepared view must notice a weatherless interval, even if it missed every
    // picture in that interval or the next scene starts at exactly the old tick.
    gap: u64,
    state: Option<Arc<State>>,
    surface: Option<Arc<thrum_cloud_model::Surface>>,
}

impl WeatherPublisher {
    /// Read the clear-air aerosol of the last published weather. The
    /// atmosphere supplies the gas extinction at 550 nm, in inverse metres.
    /// Returns none before publication or for an incompatible gas profile.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "bounded by the committed range and slope"
    )]
    pub fn aerosol(&self, gas: f64) -> Option<thrum_render::atmosphere::Aerosol> {
        let publication = self.0.lock().ok()?;
        let air = publication.state.as_ref()?.ground();
        let extinction = thrum_cloud_model::aerosol_extinction(air.visual_range(), gas).ok()?;
        thrum_render::atmosphere::Aerosol::new(extinction as f32, air.angstrom_exponent() as f32)
            .ok()
    }

    /// Publish the weather from one committed tick.
    /// # Errors
    /// Refuses an unavailable mailbox.
    pub fn publish(&self, state: Arc<State>) -> Result<(), Error> {
        self.0.lock().map_err(|_| Error::InputUnavailable)?.state = Some(state);
        Ok(())
    }

    /// Start a scene without weather. Repeating this on the next picture is free.
    /// # Errors
    /// Refuses an unavailable mailbox.
    pub fn clear(&self) -> Result<(), Error> {
        let mut weather = self.0.lock().map_err(|_| Error::InputUnavailable)?;
        if weather.gap == 0 || weather.state.is_some() || weather.surface.is_some() {
            weather.gap = weather.gap.wrapping_add(1).max(1);
            weather.state = None;
            weather.surface = None;
        }
        Ok(())
    }

    /// Publish surface values when the game changes a water level. The grid
    /// must keep the origin, extent and spacing used to prepare Ground.
    /// # Errors
    /// Refuses an unavailable mailbox or a change to a published lattice.
    pub fn publish_surface(&self, surface: Arc<thrum_cloud_model::Surface>) -> Result<(), Error> {
        let mut weather = self.0.lock().map_err(|_| Error::InputUnavailable)?;
        if weather
            .surface
            .as_ref()
            .is_some_and(|current| current.grid() != surface.grid())
        {
            return Err(Error::Unsupported("cloud surface field lattice changed"));
        }
        weather.surface = Some(surface);
        Ok(())
    }
}

/// Read-only handles to the most recently submitted weather-volume reader.
#[derive(Clone, Debug)]
pub struct WeatherVolumeReadback {
    /// The packed profiles read by the shared density shader.
    pub profiles: wgpu::Buffer,
    /// Reader parameters holding the level windows and key weights.
    pub view: wgpu::Buffer,
    /// Air-frame origin to subtract from the horizontal probe coordinates.
    pub anchor: [f64; 2],
    /// Shown tick and the keys and weight shared by both sides of every part face.
    pub keys: Option<(u64, crate::WeatherVolumeKeys)>,
}

/// What distant heaped density cost and read across the submitted frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeapedRecord {
    /// Whether the latest submitted frame walked the formation index.
    pub walks: bool,
    /// Submitted frames that read the sparse coarse levels.
    pub sparse_frames: u64,
    /// Submitted frames that walked the formation index.
    pub walk_frames: u64,
    /// Weather volume fill words dispatched, summed over submitted frames.
    pub fill_words: u64,
    /// The largest fill word count in one frame.
    pub fill_words_peak: u64,
    /// Coarse bricks filled, summed over submitted frames.
    pub bricks_filled: u64,
    /// The most coarse bricks filled in one frame.
    pub bricks_filled_peak: u32,
    /// The most bricks any frame left missing.
    pub missing_peak: u32,
    /// Residency of the latest submitted frame, when coarse levels exist.
    pub coarse: Option<crate::CoarseRecord>,
}

#[derive(Default)]
struct Mailbox {
    heaped: HeapedRecord,
    light: Option<crate::LightRecord>,
    field_overlay: crate::FieldOverlay,
    ground: Option<(wgpu::Texture, wgpu::Buffer)>,
    condensate: Option<crate::GroundProducts>,
    weather_columns: Option<wgpu::Texture>,
    weather_volume: Option<WeatherVolumeReadback>,
    resources: Vec<(String, u64)>,
    shape_resources: Vec<(String, u64)>,
    sky: Option<crate::SkyProducts>,
    front: Option<crate::FrontReport>,
    shapes: Option<ShapesReport>,
    placed_map: Option<(wgpu::Texture, [f64; 2], Arc<State>)>,
    cost_work: Option<[(&'static str, u64); 7]>,
    #[cfg(target_arch = "wasm32")]
    observation: observation::Observation,
}

impl WeatherInput {
    /// Select an internal field to display, independent of the weather publication.
    /// # Errors
    /// Refuses an unavailable mailbox.
    pub fn set_field_overlay(&self, overlay: crate::FieldOverlay) -> Result<(), Error> {
        self.0
            .lock()
            .map_err(|_| Error::InputUnavailable)?
            .field_overlay = overlay;
        Ok(())
    }

    /// Resolved settings and cost inputs for the last submitted convective line.
    pub fn front_report(&self) -> Option<crate::FrontReport> {
        self.0.lock().ok()?.front
    }

    pub(crate) fn begin_front(
        &self,
        resources: Vec<(String, u64)>,
        ground: (wgpu::Texture, wgpu::Buffer),
        mist: Option<crate::GroundProducts>,
    ) {
        if let Ok(mut mailbox) = self.0.lock() {
            mailbox.resources = resources;
            mailbox.front = None;
            mailbox.sky = None;
            mailbox.ground = Some(ground);
            mailbox.condensate = mist;
        }
    }

    pub(crate) fn submitted_front(&self, report: crate::FrontReport) {
        if let Ok(mut mailbox) = self.0.lock() {
            mailbox.front = Some(report);
        }
    }

    pub(crate) fn front_state(
        &self,
    ) -> (Option<Arc<State>>, Option<Arc<thrum_cloud_model::Surface>>) {
        let Ok(input) = self.1.0.lock() else {
            return (None, None);
        };
        (input.state.clone(), input.surface.clone())
    }

    fn frame_input(&self) -> Option<(PublishedWeather, crate::FieldOverlay)> {
        let overlay = self.0.lock().ok()?.field_overlay;
        let weather = self.1.0.lock().ok()?.clone();
        Some((weather, overlay))
    }

    /// The most recent surface published by the game, when it supplies live levels.
    #[must_use]
    pub fn ground_surface(&self) -> Option<Arc<thrum_cloud_model::Surface>> {
        self.1.0.lock().ok()?.surface.clone()
    }

    /// Physical weather columns on the current device, for optional readback after submission.
    pub fn weather_columns(&self) -> Option<wgpu::Texture> {
        self.0.lock().ok()?.weather_columns.clone()
    }

    /// The volume and its shared reader parameters, for optional GPU probes.
    pub fn weather_volume(&self) -> Option<WeatherVolumeReadback> {
        self.0.lock().ok()?.weather_volume.clone()
    }

    /// Optional readback handles for the latest submitted visible layer.
    pub fn sky_products(&self) -> Option<crate::SkyProducts> {
        self.0.lock().ok()?.sky.clone()
    }

    /// Distant heaped density reader, fill and residency over submitted frames.
    pub fn heaped_record(&self) -> Option<HeapedRecord> {
        self.0.lock().ok().map(|mailbox| mailbox.heaped)
    }

    /// The local light cache's selection, fill, size and fallbacks over submitted frames.
    pub fn light_record(&self) -> Option<crate::LightRecord> {
        self.0.lock().ok()?.light
    }

    /// Placement and lease outcomes observed by the latest submitted frame.
    pub fn shapes_report(&self) -> Option<ShapesReport> {
        self.0.lock().ok()?.shapes
    }

    /// The submitted placed-column map and its fine air-frame origin. Each texel is
    /// slot-plus-one, volume weight, un-eroded optical depth and life envelope.
    pub fn placed_map(&self) -> Option<(wgpu::Texture, [f64; 2], Arc<State>)> {
        self.0.lock().ok()?.placed_map.clone()
    }

    /// Publish the weather lease from the same page the scene extracts.
    /// # Errors
    /// Refuses an unavailable mailbox.
    pub fn publish(&self, state: Arc<State>) -> Result<(), Error> {
        self.1.publish(state)
    }

    /// Publish from a world lane without giving it access to GPU products.
    #[must_use]
    pub fn publisher(&self) -> WeatherPublisher {
        self.1.clone()
    }

    /// Inspect the current device's submitted ground product and mapping.
    /// The handles are replaced on device rebuild; reading them is optional and
    /// never participates in the effect's progress.
    pub fn ground_product(&self) -> Option<(wgpu::Texture, wgpu::Buffer)> {
        self.0.lock().ok()?.ground.clone()
    }

    /// Current ground-band and coefficient readback handles, if Ground was declared.
    pub fn ground_condensate_products(&self) -> Option<crate::GroundProducts> {
        self.0.lock().ok()?.condensate.clone()
    }

    /// Enable submission work counts for the paired Shade cost probe.
    pub fn observe_cost_work(&self) {
        if let Ok(mut mailbox) = self.0.lock() {
            mailbox.cost_work = Some([("", 0); 7]);
        }
    }

    /// Work counts from the last submitted frame, keyed by the recorded pass names.
    pub fn cost_work(&self) -> Option<[(&'static str, u64); 7]> {
        self.0.lock().ok()?.cost_work
    }

    /// Prepared texture payloads and uniform-buffer bytes, excluding driver allocation overhead.
    pub fn resource_bytes(&self) -> Vec<(String, u64)> {
        self.0.lock().map_or_else(
            |_| Vec::new(),
            |mailbox| {
                mailbox
                    .resources
                    .iter()
                    .chain(&mailbox.shape_resources)
                    .cloned()
                    .collect()
            },
        )
    }
}

#[cfg(target_arch = "wasm32")]
impl WeatherInput {
    /// Arm an inspection of the next submitted cloud products.
    pub fn observe_next_submission(&self, ground: bool) {
        if let Ok(mut input) = self.0.lock() {
            input.observation.arm(ground);
        }
    }

    /// Take the armed submission, if there was one.
    pub fn take_submission(&self) -> Option<CloudSubmission> {
        self.0.lock().ok()?.observation.take()
    }
}

/// Weather and cloud shade, optionally extended with [`Self::with_sky`].
/// The default owns no visible layer; neither capability owns a clock.
pub struct Shade {
    heaped_form: HeapedForm,
    quality: QualitySettings,
    sky: Option<crate::SkyProfile>,
    sky_follows_extent: bool,
    deck_light: crate::layer::DeckLight,
    high_ice: f64,
    surface_rain: bool,
    shapes: Option<ShapesConfig>,
    ground: Option<GroundConfig>,
    config: ShadeConfig,
    input: WeatherInput,
    gpu: Option<Box<Prepared>>,
    generation: u64,
    dropped: u64,
    valid_recording: bool,
    last_upload_bytes: u64,
}

impl Shade {
    /// Create an unattached effect. Device resources are prepared by `rebuild`.
    /// # Errors
    /// Rejects invalid authoritative field data.
    pub fn new(config: ShadeConfig) -> Result<Self, Error> {
        Field::new(config.seed, config.model, config.types.clone()).map_err(Error::Model)?;
        Ok(Self {
            heaped_form: HeapedForm::default(),
            quality: quality::base(!config.volume.coarse.is_empty())?,
            sky: None,
            sky_follows_extent: false,
            deck_light: crate::layer::DeckLight::Own,
            high_ice: 0.0,
            surface_rain: false,
            shapes: None,
            ground: None,
            config,
            input: WeatherInput::default(),
            gpu: None,
            generation: 0,
            dropped: 0,
            valid_recording: false,
            last_upload_bytes: 0,
        })
    }

    /// Let a surface contribution draw sheltered drops and impacts from
    /// the same front. The distant shaft, its light and extinction remain
    /// in the sky. A front without a surface still draws its own shower.
    #[must_use]
    pub fn with_surface_rain(mut self) -> Self {
        self.surface_rain = true;
        self
    }

    /// Select the density source shared with the game's authoritative field.
    #[must_use]
    pub fn with_heaped_form(mut self, form: HeapedForm) -> Self {
        self.heaped_form = form;
        self
    }

    /// Refuse a shade whose clouds are not those of `field`, which a game asks about its weather.
    /// Give it the shade once its form is chosen. Clouds that the rules and the picture disagree
    /// about look like nothing worse than a shadow in the wrong place.
    /// # Errors
    /// Names what differs: the seed, the model, the cloud types or the heaped form.
    pub fn agreeing_with(self, field: &Field) -> Result<Self, Error> {
        let config = &self.config;
        let own = Field::new(config.seed, config.model, config.types.clone())
            .map_err(Error::Model)?
            .with_heaped_form(self.heaped_form);
        match own.difference(field) {
            Some(what) => Err(Error::Disagrees(what)),
            None => Ok(self),
        }
    }

    /// Clone the mailbox the game's extractor publishes into.
    pub fn input(&self) -> WeatherInput {
        self.input.clone()
    }

    /// Draw a sheet of thin ice far above the heaps, with this optical depth where it is thickest.
    /// It is in the sky wherever there is cloud, and behind a closed deck there is none to see.
    #[must_use]
    pub fn with_high_ice(mut self, depth: f64) -> Self {
        self.high_ice = depth;
        self
    }

    /// Configure or replace the visible Sky capability. Shadow-only scenes allocate none of it.
    /// # Errors
    /// Refuses unsupported refresh or local-light sample counts.
    pub fn with_sky(mut self, profile: crate::SkyProfile) -> Result<Self, Error> {
        if ![1, 2, 4].contains(&profile.refresh_stride) || profile.light_samples > 3 {
            return Err(Error::Unsupported("Sky refresh or local-light samples"));
        }
        self.configure_quality(quality::sky(profile, self.ground.is_some()))?;
        self.sky = Some(profile);
        Ok(self)
    }

    /// Match the Sky layer to the scene's render extent and follow later resizes.
    /// # Errors
    /// Rejects an invalid Sky profile.
    pub fn with_sky_following_extent(self, profile: crate::SkyProfile) -> Result<Self, Error> {
        let mut shade = self.with_sky(profile)?;
        shade.sky_follows_extent = true;
        Ok(shade)
    }

    /// Configure or replace Shapes for the ground path and any declared visible layer.
    /// # Errors
    /// Rejects an invalid placement range or volume capacity.
    pub fn with_shapes(mut self, config: ShapesConfig) -> Result<Self, Error> {
        config.validate()?;
        self.configure_quality([quality::placed()])?;
        self.shapes = Some(config);
        Ok(self)
    }

    /// Select ground condensate. The scene must declare a view-volume medium.
    #[must_use]
    pub fn with_ground(mut self, config: GroundConfig) -> Self {
        self.configure_ground_quality();
        self.ground = Some(config);
        self
    }

    /// Share the extractor mailbox when composing this effect with another contribution.
    #[must_use]
    pub fn with_input(mut self, input: WeatherInput) -> Self {
        self.input = input;
        self
    }

    /// Declare the shared GPU field in the scene before preparing it.
    /// # Errors
    /// Rejects an empty target extent.
    pub fn provider(&self) -> Result<SunOpticalDepth, thrum_render::error::RenderError> {
        let sun = SunOpticalDepth::gpu_target([self.config.sun.ground_size; 2], 1)?;
        if let Some(ground) = &self.ground {
            Ok(sun.with_ground_band(crate::ground::band::provider(ground)?))
        } else {
            Ok(sun)
        }
    }
    fn has_sky_overlay(&self) -> bool {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.sky.as_ref())
            .is_some_and(crate::layer::Layer::has_overlay)
    }

    /// Frames dropped for unavailable or mismatched publication inputs.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped
    }

    /// Choose how fast the local light cache refreshes light that nothing changed: so many
    /// columns and bricks a frame, and a new sweep every so many weather seconds.
    ///
    /// The refresh costs the same whatever the picture's size. A changing coverage or kind still
    /// refreshes the light of what the view shows as it changes.
    /// # Errors
    /// Refuses a volume without coarse levels, which has no cache, and values out of range.
    pub fn with_local_light_refresh(mut self, fill: u32, seconds: u32) -> Result<Self, Error> {
        for (name, value) in [(LOCAL_LIGHT_FILL, fill), (LOCAL_LIGHT_AGE, seconds)] {
            let mut knob = self.declared(name)?;
            knob.value = value;
            self.configure_quality([knob])?;
        }
        Ok(self)
    }

    /// Choose how much sunlight lit clouds return by day, as a percentage of the usual.
    ///
    /// At 100 a cloud with the Sun behind the viewer is a middle grey beside sunlit ground.
    /// # Errors
    /// Refuses a shade that shows no sky, and a share outside 50 to 400.
    pub fn with_sunlight(mut self, percent: u32) -> Result<Self, Error> {
        let mut knob = self.declared(SUNLIGHT)?;
        knob.value = percent;
        self.configure_quality([knob])?;
        Ok(self)
    }

    /// Draw the clouds with the light that they give, so that things under a deck are as bright as
    /// the deck above them makes them.
    ///
    /// A deck is lit through by the Sun and the sky, and the clouds take part in a sky that is
    /// drawn brighter than it is. Without this a deck has the look of the light on heaps.
    #[must_use]
    pub fn with_shared_light(mut self) -> Self {
        self.deck_light = crate::layer::DeckLight::Shared;
        self
    }

    /// Let the step of a ray lengthen with the samples it has spent, doubling after this many.
    ///
    /// A ray that crosses many clouds takes far longer than the rest, and the trace waits for it:
    /// that is most of the cost of a small picture. Its last samples are its most distant.
    /// # Errors
    /// Refuses a shade that shows no sky, and more than 64 samples.
    pub fn with_lengthening_steps(mut self, samples: u32) -> Result<Self, Error> {
        let mut knob = self.declared(LENGTHEN)?;
        knob.value = samples;
        self.configure_quality([knob])?;
        Ok(self)
    }

    /// Let the frame governor refresh the sky more sparsely when a picture costs too much.
    /// # Errors
    /// Refuses a shade that shows no sky.
    pub fn with_governed_refresh(mut self) -> Result<Self, Error> {
        let mut knob = self.declared(REFRESH)?;
        knob.governor_steps = Some([knob.value, 2, 2]);
        self.configure_quality([knob])?;
        Ok(self)
    }

    fn declared(&self, name: &'static str) -> Result<QualityKnob, Error> {
        let mut knobs = self.quality.knobs().iter();
        knobs
            .find(|knob| knob.name == name)
            .cloned()
            .ok_or(Error::Unsupported("this shade has no such quality control"))
    }

    fn configure_ground_quality(&mut self) {
        let fixed_scale = self.sky.is_some().then(|| scale(true));
        self.configure_quality(ground_cadence().into_iter().chain(fixed_scale))
            .expect("validated Ground cadence and scale declarations");
    }

    fn configure_quality(
        &mut self,
        replacements: impl IntoIterator<Item = QualityKnob>,
    ) -> Result<(), Error> {
        let mut knobs = self.quality.knobs().to_vec();
        for replacement in replacements {
            if let Some(knob) = knobs.iter_mut().find(|knob| knob.name == replacement.name) {
                *knob = replacement;
            } else {
                knobs.push(replacement);
            }
        }
        self.quality = settings(knobs)?;
        Ok(())
    }
}

/// Camera-local cloud resolve and the weather generation its history saw.
#[derive(Default)]
pub struct CloudView {
    view: Option<Box<crate::layer::resize::View>>,
    gap: u64,
}
