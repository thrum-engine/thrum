//! A generation's immutable capability record and the hardware requests that produced it.

#[cfg(any(target_os = "macos", target_os = "ios"))]
use super::apple;
#[cfg(native_pinned_metal)]
use super::metallib;
use super::{
    hardware::{HardwareFeature, HardwareLaunchError, HardwareRequest, HardwareSelection, plan},
    recipe::{self, Recipe, RecipeError},
};
use crate::device::PipelineDevice;
use std::sync::{Arc, Mutex, PoisonError};

/// First generation of an engine-owned GPU device.
pub const FIRST_DEVICE_GENERATION: u64 = 1;

/// Generation-selected temporal provider. Portable TAAU is the admitted default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reconstructor {
    /// Shader-based temporal reconstruction, available on every recipe.
    Taau,
    /// MetalFX temporal scaling on the Apple recipe.
    MetalFx,
}

/// The outcome of resolving a scene's request for a ray structure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RayStructureSelection {
    /// The scene asked for no structure.
    NotRequested,
    /// Ray queries are enabled and the recipe admits the structure.
    Enabled,
    /// The device generation did not enable ray queries.
    MissingRayQuery,
    /// The resolved recipe does not support ray effects.
    UnsupportedRecipe,
    /// A scene contribution refused to be prepared on the traced scene.
    UnsupportedContribution,
    /// The scene could not prepare its resources and fell back.
    PreparationFailed,
}

/// What traces the rays that light the scene's probe volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RayProvider {
    /// Hardware ray queries through the scene's acceleration structure.
    Hardware,
    /// A compute shader, through trees of boxes that the engine keeps of the scene. Any device can.
    Compute,
}

/// Why the last scene fell back from rays, or nothing, and whether a host has been given it.
#[derive(Debug, Default)]
struct RayFailure {
    why: String,
    told: bool,
}

use crate::device::DeviceGeneration;

/// The shared creation authority, admitted hardware facts and recipe of one GPU generation.
#[derive(Clone, Debug)]
pub struct DeviceContext {
    #[cfg(all(
        feature = "creation-counters",
        any(target_os = "macos", target_os = "ios")
    ))]
    timestamp_probe: Option<crate::device::timestamp::TimestampProbe>,
    #[cfg(feature = "test-support")]
    graphs: crate::device::audit::GraphAudit,
    /// The generation's pipeline creation authority, minted once here and
    /// shared by every clone of this record.
    site: PipelineDevice,
    pool: crate::device::DevicePool,
    queries: crate::device::queries::QueryBudget,
    generation: u64,
    admitted: crate::device::DeviceCapabilities,
    recipe: Result<Recipe, RecipeError>,
    preferred_recipe: Option<Recipe>,
    preferred_recipe_declined: Option<RecipeError>,
    ray_failure: Arc<Mutex<RayFailure>>,
    reconstructor: Reconstructor,
    hardware: Vec<HardwareSelection>,
    #[cfg(feature = "creation-counters")]
    ray_probe: RayPreparationProbe,
}

/// A context clone can carry its own preparation experiment. Device users
/// can observe those choices but cannot change a different clone's setup.
#[cfg(feature = "creation-counters")]
#[derive(Clone, Debug, Default)]
struct RayPreparationProbe {
    #[cfg(target_os = "macos")]
    observe: bool,
    reject_shader: bool,
    reject_link: bool,
    reject_providers: &'static [RayProvider],
}

impl DeviceContext {
    #[cfg(all(
        feature = "creation-counters",
        any(target_os = "macos", target_os = "ios")
    ))]
    /// Return a handle observing Metal timestamp admission. Other handles are unchanged.
    #[must_use]
    pub fn observing_timestamps(&self, witness: crate::device::timestamp::TimestampProbe) -> Self {
        let mut context = self.clone();
        context.timestamp_probe = Some(witness);
        context
    }

    /// Successful device-bound graph compiles, including those on preparation threads.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn surface_graph_compiles(&self) -> crate::device::audit::SurfaceGraphCompiles {
        self.graphs.read()
    }

    /// Only Metal budgets the number of simultaneous timestamp query sets.
    /// A world reserves its entire set here, before creating any GPU object.
    pub(crate) fn reserve_timestamp_sets<const N: usize>(
        &self,
    ) -> Option<[Option<crate::device::queries::QuerySlot>; N]> {
        if self.adapter().backend == wgpu::Backend::Metal {
            self.queries.claim::<N>().map(|sets| sets.map(Some))
        } else {
            Some(std::array::from_fn(|_| None))
        }
    }

    #[cfg(all(
        feature = "creation-counters",
        any(target_os = "macos", target_os = "ios")
    ))]
    pub(crate) fn timestamp_probe(&self) -> Option<&crate::device::timestamp::TimestampProbe> {
        self.timestamp_probe.as_ref()
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn graph_audit(&self) -> crate::device::audit::GraphAudit {
        self.graphs.clone()
    }

    #[cfg(all(feature = "creation-counters", target_os = "macos"))]
    pub(crate) fn observes_ray_preparation(&self) -> bool {
        self.ray_probe.observe
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn rejects_traced_shader(&self) -> bool {
        self.ray_probe.reject_shader
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn rejects_traced_link(&self) -> bool {
        self.ray_probe.reject_link
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn rejects_probe_volume(&self, provider: RayProvider) -> bool {
        self.ray_probe.reject_providers.contains(&provider)
    }

    /// Hardware facts used for portable layout and format selection.
    #[must_use]
    pub const fn capabilities(&self) -> &crate::device::DeviceCapabilities {
        &self.admitted
    }

    /// The unforgeable identity a consumer must match before reusing a device object.
    #[must_use]
    pub const fn key(&self) -> &DeviceGeneration {
        self.pool.generation()
    }

    /// Residency shared across the worlds attached to this device.
    #[must_use]
    pub const fn pool(&self) -> &crate::device::DevicePool {
        &self.pool
    }

    /// Resolve the provider once during preparation. Native providers require
    /// separate qualification before they can replace this portable default.
    #[must_use]
    pub fn reconstructor(&self) -> Reconstructor {
        self.reconstructor
    }
    /// Registry default for fullscreen output on fast Mac displays, shared by both recipes.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub const fn mac_fullscreen_output_scale() -> crate::render_config::scale::RenderScale {
        crate::render_config::scale::RenderScale::Native
    }

    /// Optional timestamp feature to request while the platform creates its
    /// device. The enabled result is captured in this record afterward.
    #[must_use]
    pub fn requested_timing_features(adapter: &wgpu::Adapter) -> wgpu::Features {
        adapter.features() & Self::TIMING_FEATURES
    }
    /// Timing features every profile requests where offered.
    pub const TIMING_FEATURES: wgpu::Features =
        wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS);
    /// What every profile requests where offered so that the Sun's maps can store their depth in
    /// half the memory: a caster above a map's range is held at its near end instead of cut off.
    pub const SUN_MAP_FEATURES: wgpu::Features = wgpu::Features::DEPTH_CLIP_CONTROL;
    /// What every profile requests where offered so that Metal can skip what an opaque surface hides
    /// and still shade the edges of its triangles by their own slopes.
    pub const EDGE_FEATURES: wgpu::Features = wgpu::Features::SHADER_BARYCENTRICS;
    /// Compressed-texture families a native request asks for where offered.
    pub const CONTENT_FEATURES: wgpu::Features = wgpu::Features::TEXTURE_COMPRESSION_ASTC
        .union(wgpu::Features::TEXTURE_COMPRESSION_BC)
        .union(wgpu::Features::TEXTURE_COMPRESSION_BC_SLICED_3D);
    /// Compressed-texture families the adapter offers, so cooked content can use its native
    /// profile (ASTC on Apple GPUs, BC on desktop) instead of the uncompressed portable one.
    #[must_use]
    pub fn requested_content_features(adapter: &wgpu::Adapter) -> wgpu::Features {
        adapter.features() & Self::CONTENT_FEATURES
    }
    /// Capture the adapter and enabled device at platform creation. This mints
    /// the generation's [`PipelineDevice`]; capture each generation once.
    #[must_use]
    pub fn capture(adapter: &wgpu::Adapter, device: &wgpu::Device, generation: u64) -> Self {
        let site = PipelineDevice::mint(device, generation);
        let mut record = Self::from_info(
            site,
            generation,
            adapter.get_info(),
            Some(adapter.get_downlevel_capabilities().flags),
        );
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            record
                .admitted
                .set_unified_memory(apple::unified_memory(adapter));
        }
        record.resolve_environment();
        record
    }

    /// Select the build's offline stage libraries and preparation mode for this Metal generation.
    /// Call before sharing the capabilities with the host or creating pipelines through its site.
    #[cfg(native_pinned_metal)]
    pub fn set_metal_preparation(&mut self, preparation: Option<metallib::Preparation>) {
        if self.admitted.adapter().backend == wgpu::Backend::Metal {
            let admitted = self.hardware.iter().any(|selection| {
                selection.request.feature == HardwareFeature::MetalShaderPassthrough
                    && selection.declined.is_none()
            }) && self
                .admitted
                .features()
                .contains(wgpu::Features::PASSTHROUGH_SHADERS);
            let archive_admitted = self.hardware.iter().any(|selection| {
                selection.request.feature == HardwareFeature::MetalPipelineArchive
                    && selection.declined.is_none()
            }) && self
                .admitted
                .features()
                .contains(wgpu::Features::PIPELINE_CACHE);
            let preparation = preparation.and_then(|config| {
                config.attach(
                    &self.site,
                    admitted,
                    archive_admitted,
                    self.generation == FIRST_DEVICE_GENERATION,
                )
            });
            self.site.set_metal_preparation(preparation);
        }
    }

    /// Serialize an explicitly harvested archive at the end of preparation.
    ///
    /// # Errors
    /// The cache could not be serialized or the new file could not be written.
    #[cfg(native_pinned_metal)]
    pub fn save_metal_archive(&self) -> std::io::Result<()> {
        self.site
            .metal_preparation()
            .map_or(Ok(()), metallib::PipelinePreparation::save_archive)
    }

    /// Capture from a device when the adapter handle is no longer retained.
    /// The live platform should pass its adapter directly to `capture`. The
    /// record's site is [untracked](PipelineDevice::untracked): re-capturing a raw
    /// handle never reaches, or forges, a generation's ledger.
    #[must_use]
    pub fn capture_device(device: &wgpu::Device, generation: u64) -> Self {
        let site = PipelineDevice::untracked(device.clone());
        let mut record = Self::from_info(site, generation, device.adapter_info(), None);
        record.resolve_environment();
        record
    }

    fn from_info(
        site: PipelineDevice,
        generation: u64,
        adapter: wgpu::AdapterInfo,
        downlevel: Option<wgpu::DownlevelFlags>,
    ) -> Self {
        // Cache ownership only. An attached world holds leases independently.
        let pool = crate::device::DevicePool::new(
            if cfg!(any(target_arch = "wasm32", target_os = "ios")) {
                64 << 20
            } else {
                256 << 20
            },
        );
        let device: &wgpu::Device = &site;
        Self {
            admitted: crate::device::DeviceCapabilities::capture(device, adapter, downlevel),
            recipe: Ok(Recipe::Portable),
            preferred_recipe: None,
            preferred_recipe_declined: None,
            #[cfg(feature = "test-support")]
            graphs: crate::device::audit::GraphAudit::default(),
            #[cfg(all(
                feature = "creation-counters",
                any(target_os = "macos", target_os = "ios")
            ))]
            timestamp_probe: None,
            ray_failure: Arc::default(),
            reconstructor: Reconstructor::Taau,
            site: site.for_pool(&pool),
            queries: crate::device::queries::QueryBudget::default(),
            pool,
            generation,
            hardware: Vec::new(),
            #[cfg(feature = "creation-counters")]
            ray_probe: RayPreparationProbe::default(),
        }
    }

    fn resolve_environment(&mut self) {
        #[cfg(target_arch = "wasm32")]
        let requested: Option<String> = None;
        #[cfg(not(target_arch = "wasm32"))]
        let requested = match std::env::var("THRUM_RECIPE") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => {
                self.recipe = Err(RecipeError::InvalidOverride);
                self.preferred_recipe_declined = None;
                return;
            }
        };
        let (recipe, declined) = recipe::resolve_with_preference(
            self.admitted.adapter().backend,
            self.admitted.unified_memory(),
            self.admitted.adapter().transient_saves_memory,
            requested.as_deref(),
            self.preferred_recipe,
        );
        self.recipe = recipe;
        self.preferred_recipe_declined = declined;
    }

    /// Select an explicit diagnostic recipe before constructing any targets.
    /// A whole recipe change requires preparing and publishing a new generation.
    /// # Errors
    /// Refuses invalid requests and Apple selection with unsupported/unknown facts.
    pub fn with_recipe_override(mut self, requested: &str) -> Result<Self, RecipeError> {
        let (recipe, declined) = recipe::resolve_with_preference(
            self.admitted.adapter().backend,
            self.admitted.unified_memory(),
            self.admitted.adapter().transient_saves_memory,
            Some(requested),
            self.preferred_recipe,
        );
        self.recipe = Ok(recipe?);
        self.preferred_recipe_declined = declined;
        Ok(self)
    }

    /// State a host recipe preference used only when no `THRUM_RECIPE` is named.
    /// A preference never fails a launch and never overrides a named recipe.
    #[must_use]
    pub fn with_preferred_recipe(mut self, preferred: Recipe) -> Self {
        self.preferred_recipe = Some(preferred);
        self.resolve_environment();
        self
    }

    /// Explicit diagnostic mask. Removes unified-memory admission for Apple tile;
    /// cannot invent adapter facts.
    #[must_use]
    pub fn without_apple_tile_facts(mut self) -> Self {
        self.admitted.set_unified_memory(Some(false));
        self.resolve_environment();
        self
    }

    /// Resolved recipe, or a rejected diagnostic request. Preparation checks this
    /// before allocating GPU resources.
    /// # Errors
    /// Returns the invalid or unsupported request captured at platform creation.
    pub fn recipe(&self) -> Result<Recipe, RecipeError> {
        self.recipe
    }

    /// Why a host's preferred recipe was not taken when no recipe was named.
    #[must_use]
    pub fn preferred_recipe_declined(&self) -> Option<RecipeError> {
        self.preferred_recipe_declined
    }

    /// Whether a launch hardware feature was admitted and enabled on this generation.
    #[must_use]
    pub fn hardware_enabled(&self, feature: HardwareFeature) -> bool {
        self.hardware
            .iter()
            .any(|selection| selection.request.feature == feature && selection.declined.is_none())
            && self.admitted.features().contains(feature.flag())
    }

    pub(crate) fn resolve_ray_structure(&self, requested: bool) -> RayStructureSelection {
        if !requested {
            RayStructureSelection::NotRequested
        } else if !self
            .admitted
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        {
            // A device that cannot trace names that first: it is why the launch kept
            // the recipe of a launch with no ray selection.
            RayStructureSelection::MissingRayQuery
        } else if self.recipe != Ok(Recipe::AppleTile) {
            RayStructureSelection::UnsupportedRecipe
        } else {
            RayStructureSelection::Enabled
        }
    }

    /// Keep why a scene could not be made with rays, for the host that goes on without them.
    pub(crate) fn rays_failed(&self, why: &dyn std::fmt::Display) {
        let mut failure = self.ray_failure.lock().expect("ray failure");
        let why = why.to_string();
        if why != failure.why {
            *failure = RayFailure { why, told: false };
        }
    }

    /// Why the last scene that asked for rays goes on without them although this device has them:
    /// a ray shader that does not compile, or a structure that could not be made. A host is given a
    /// reason once, however often the scene is prepared again and fails for it.
    #[must_use]
    pub fn take_ray_failure(&self) -> Option<String> {
        let failure = self.ray_failure.lock();
        let mut failure = failure.unwrap_or_else(PoisonError::into_inner);
        let new = !std::mem::replace(&mut failure.told, true) && !failure.why.is_empty();
        new.then(|| failure.why.clone())
    }

    /// Inject a shader validation failure after allocating the traced candidate's structure.
    #[cfg(feature = "creation-counters")]
    #[must_use]
    pub fn with_traced_pipeline_failure(mut self) -> Self {
        self.ray_probe.reject_shader = true;
        self
    }

    /// Supply a native-link Internal error at the traced pipeline scope boundary.
    #[cfg(feature = "creation-counters")]
    #[must_use]
    pub fn with_traced_pipeline_internal_failure(mut self) -> Self {
        self.ray_probe.reject_link = true;
        self
    }

    /// Fail the preparation of a probe volume whose rays one of `providers` traces, so that the
    /// next one is tried, and none after the last.
    #[cfg(feature = "creation-counters")]
    #[must_use]
    pub fn with_failing_probe_volumes(mut self, providers: &'static [RayProvider]) -> Self {
        self.ray_probe.reject_providers = providers;
        self
    }

    /// Actual native unified-memory fact, unknown without a retained native adapter.
    #[must_use]
    pub fn unified_memory(&self) -> Option<bool> {
        self.admitted.unified_memory()
    }

    /// Stable diagnostic digest of this generation's identity and enabled facts.
    /// Offered features and platform display state are deliberately excluded.
    #[must_use]
    pub fn registry_digest(&self) -> String {
        let identity = format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.admitted.adapter(),
            self.admitted.features(),
            self.admitted.limits(),
            self.admitted.downlevel(),
            self.admitted.unified_memory(),
            self.recipe,
            self.generation
        );
        let hash = identity
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
        format!("{hash:016x}")
    }

    /// Complete driver-reported Metal resource residency, including shared assets,
    /// buffers, prepared variants and any simultaneously retained generations.
    /// An explicit diagnostic read, outside pass recording. Other backends return unknown.
    #[must_use]
    pub fn resident_device_bytes(&self) -> Option<u64> {
        if self.admitted.adapter().backend != wgpu::Backend::Metal {
            return None;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            apple::memory(&self.site).map(|(held, _)| held)
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            None
        }
    }

    /// Remaining memory before preparing another scene. On Metal read the driver
    /// working set or the current iOS process allowance on every request. On
    /// other backends charge measured resources against a conservative 512 MiB.
    /// This is a preflight decision. An allocation can still fail after the read.
    #[must_use]
    pub fn scene_headroom(&self, accounted: u64) -> u64 {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if self.admitted.adapter().backend == wgpu::Backend::Metal
            && let Some((_, available)) = apple::memory(&self.site)
        {
            return available;
        }
        // Without an OS reading, cap both flights together. On a
        // smaller adapter each gets at most one maximum-size buffer.
        let two_flights = self.limits().max_buffer_size.saturating_mul(2);
        (512_u64 * 1024 * 1024)
            .min(two_flights)
            .saturating_sub(accounted)
    }

    /// Device generation used by pipelines and submissions.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Adapter identity and driver facts for recipe selection and cache keys.
    #[must_use]
    pub fn adapter(&self) -> &wgpu::AdapterInfo {
        self.admitted.adapter()
    }

    /// Features enabled on this device, rather than merely offered by the adapter.
    #[must_use]
    pub fn features(&self) -> wgpu::Features {
        self.admitted.features()
    }

    /// Launch requests and their disposition on this generation.
    #[must_use]
    pub fn hardware(&self) -> &[HardwareSelection] {
        &self.hardware
    }

    /// Adapter-read execution facts, unknown when no adapter was retained.
    #[must_use]
    pub fn downlevel(&self) -> Option<wgpu::DownlevelFlags> {
        self.admitted.downlevel()
    }

    /// Explicit diagnostic mask. Only removes support; cannot invent adapter facts.
    #[must_use]
    pub fn without_indirect_execution(mut self) -> Self {
        self.admitted
            .deny_downlevel(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
        self
    }

    /// Time initial mesh builds for ray-demanding scenes prepared with this
    /// diagnostic copy. The generation's device and capabilities are unchanged.
    #[cfg(all(feature = "creation-counters", target_os = "macos"))]
    #[must_use]
    pub fn with_ray_preparation_observation(mut self) -> Self {
        self.ray_probe.observe = true;
        self
    }

    /// Format guarantees derived from this generation's enabled features. The
    /// engine uses the portable format contract, even when an adapter offers more.
    #[must_use]
    pub fn texture_format(&self, format: wgpu::TextureFormat) -> wgpu::TextureFormatFeatures {
        format.guaranteed_format_features(self.admitted.features())
    }

    /// Limits enabled on this device.
    #[must_use]
    pub fn limits(&self) -> &wgpu::Limits {
        self.admitted.limits()
    }

    /// Whether this record describes the supplied device handle.
    #[must_use]
    pub fn matches(&self, device: &wgpu::Device) -> bool {
        *self.site == *device
    }

    /// The generation's pipeline creation authority.
    #[must_use]
    pub fn site(&self) -> &PipelineDevice {
        &self.site
    }

    /// Bind an independent foreground lease before making any scene resources.
    /// A clone of the resulting context shares the same staging lifetime.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_submission_lease(
        mut self,
        lease: impl crate::device::SubmissionLease + Send + Sync + 'static,
    ) -> Self {
        self.site.bind_setup(lease);
        self
    }

    /// Keep a development host's source files across device replacement. Bind the new
    /// generation before making any shader on it.
    #[cfg(live_shaders)]
    #[must_use]
    pub fn with_live_shaders(mut self, shaders: &crate::device::live_shaders::LiveShaders) -> Self {
        self.site.follow_shaders(shaders);
        self
    }

    pub(crate) fn device(&self) -> &PipelineDevice {
        &self.site
    }
}

impl DeviceContext {
    pub(super) async fn open_planned_generation(
        mut acquire_adapter: impl AsyncFnMut() -> Result<wgpu::Adapter, wgpu::RequestAdapterError>,
        generation: u64,
        requests: &[HardwareRequest],
        descriptor: impl Fn(
            &wgpu::Adapter,
        ) -> Result<
            (
                wgpu::DeviceDescriptor<'static>,
                (wgpu::Features, wgpu::Limits),
            ),
            HardwareLaunchError,
        >,
        adjust: impl Fn(
            &wgpu::Adapter,
            &mut wgpu::DeviceDescriptor<'static>,
        ) -> Result<(), HardwareLaunchError>,
    ) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue, Self), HardwareLaunchError> {
        for (index, request) in requests.iter().enumerate() {
            if requests[..index]
                .iter()
                .any(|previous| previous.feature == request.feature)
            {
                return Err(HardwareLaunchError::Repeated(request.feature));
            }
        }
        let mut retry = None;
        loop {
            let adapter = acquire_adapter()
                .await
                .map_err(HardwareLaunchError::Adapter)?;
            let (descriptor, (features, limits)) = descriptor(&adapter)?;
            let (mut request, selections) = plan(
                descriptor,
                requests,
                features & adapter.features(),
                &limits,
                retry.as_deref(),
            )?;
            adjust(&adapter, &mut request)?;
            match adapter.request_device(&request).await {
                Ok((device, queue)) => {
                    let mut capabilities = Self::capture(&adapter, &device, generation);
                    capabilities.hardware = selections;
                    return Ok((adapter, device, queue, capabilities));
                }
                Err(error)
                    if retry.is_none()
                        && selections
                            .iter()
                            .any(|s| !s.request.required && s.declined.is_none()) =>
                {
                    retry = Some(format!(
                        "device request with preferred hardware failed: {error}"
                    ));
                }
                Err(source) => {
                    let required = requests
                        .iter()
                        .filter(|r| r.required)
                        .map(|r| r.feature)
                        .collect();
                    return Err(HardwareLaunchError::Device { required, source });
                }
            }
        }
    }
}
