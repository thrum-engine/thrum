//! Loader thread: watch `HEAD`, map and validate products, create destinations, stage bytes.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use thrum_asset::{
    AssetError, ContentHash, FontProduct, Head, Ktx2, Ktx2Format, MeshProduct, ProductKind,
    Products as Source, Profile, RemoteGeneration, SheetProduct,
};
#[cfg(not(target_arch = "wasm32"))]
use thrum_asset::{AssetStore, HeadWatcher};
use thrum_core::noted::Work;

#[cfg(not(target_arch = "wasm32"))]
use crate::CookedSource;
use crate::skin::resident::Resident as SkinResident;
#[cfg(not(target_arch = "wasm32"))]
use crate::staging::Progress;
use crate::staging::{Filler, StagedUpload, StagingPlan, StagingRing};
use crate::{CookedConfig, CookedStats, PlacementProducts};
use thrum_animation::{RigCatalog, RigKey};
use thrum_asset::animation::Skin;

mod model;
mod placement;
pub(crate) mod remote;
pub(crate) mod residency;

pub(crate) mod gpu;
pub(crate) mod resident;
mod texture;
mod upload;
use gpu::GpuTexture;
use model::OpenedModel;
use placement::{OpenedLook, OpenedPlacement};
use resident::{Confirmed, Demand, ResidentLook, ResidentSet, ResidentSkin, RowBaseColour};
use texture::{HitColours, OpenedTexture, mean_linear_rgb_from_ktx};
use upload::{DetailUpload, Target};

/// A set whose destinations exist but whose bytes are still in staging.
pub(crate) struct PendingSet {
    /// Drawn generation whose resources this upload reuses.
    pub(crate) base_head: Option<Head>,
    pub(crate) base_demand: Demand,
    pub(crate) set: ResidentSet,
    pub(crate) upload: StagedUpload,
    pub(crate) head_seen: Instant,
    pub(crate) staged: Instant,
    /// Only the priority restore carries this ticket. Any terminal refusal releases its priority.
    pub(crate) restore: Option<RestoreAttempt>,
}

impl PendingSet {
    /// Whether it was planned against what is drawn now, whose resources it reuses.
    pub(crate) fn extends(&self, drawn: Option<&ResidentSet>) -> bool {
        self.base_head == drawn.map(|drawn| drawn.head)
            && self.base_demand == drawn.map_or_else(Demand::default, |drawn| drawn.demand.clone())
    }
}

/// One device's attempt to restore the previous device's drawn publication.
#[derive(Clone)]
pub(crate) struct RestoreAttempt {
    pub(crate) head: Head,
    refused: Arc<AtomicBool>,
}

impl RestoreAttempt {
    pub(crate) fn new(head: Head) -> Self {
        Self {
            head,
            refused: Arc::default(),
        }
    }

    pub(crate) fn refuse(&self) {
        self.refused.store(true, Ordering::Release);
    }

    pub(crate) fn refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }
}

pub(crate) struct Loader {
    pub(crate) rays: crate::ray_mesh::RayDemand,
    #[cfg(all(feature = "draw-probe", target_os = "macos"))]
    pub(crate) ray_build_probe: Option<thrum_render::synthetic::RayBuildProbe>,
    pub(crate) indirect: bool,
    pub(crate) mesh_stage_limits: Option<wgpu::Limits>,
    pub(crate) device: wgpu::Device,
    /// This device generation's bounded staging.
    pub(crate) ring: StagingRing,
    pub(crate) config: CookedConfig,
    /// The one profile choice of this device generation, shared with download clients.
    pub(crate) choice: thrum_asset::ProfileChoice,
    pub(crate) stats: Arc<Mutex<CookedStats>>,
}

/// Products a set needs, before upload.
struct Opened {
    hit_colours: HitColours,
    leased: Vec<(ContentHash, ContentHash, Profile, Option<OpenedTexture>)>,
    meshes: Vec<OpenedPlacement>,
    details: HashMap<ContentHash, Option<Ktx2>>,
    volume: Option<(ContentHash, Option<OpenedTexture>)>,
}

/// Newest-value hand-over from the loader to the render thread.
#[derive(Default)]
pub(crate) struct Mailbox(Mutex<Option<Result<PendingSet, ()>>>);

impl Mailbox {
    /// Replace any untaken set; the superseded one (staging and destinations) drops here, on the
    /// loader thread, outside the lock.
    fn post(&self, set: PendingSet) {
        let superseded = self
            .0
            .lock()
            .map_or_else(|_| None, |mut slot| slot.replace(Ok(set)));
        drop(superseded);
    }

    pub(super) fn settled(&self) -> bool {
        self.0.try_lock().is_ok_and(|set| set.is_none())
    }

    /// Take the newest set without blocking; a contended slot is tried again next frame.
    pub(crate) fn take(&self) -> Option<Result<PendingSet, ()>> {
        self.0.try_lock().ok().and_then(|mut slot| slot.take())
    }

    fn refuse(&self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(Err(()));
        }
    }
}

/// Apply a loader observation unless the loader was retired. Retirement ([`retire`]) sets `stop`
/// under the same lock, so a retired loader that finishes preparing after its replacement started
/// can never overwrite the replacement's observations.
fn report(stats: &Mutex<CookedStats>, stop: &AtomicBool, update: impl FnOnce(&mut CookedStats)) {
    if let Ok(mut stats) = stats.lock()
        && !stop.load(Ordering::Relaxed)
    {
        update(&mut stats);
    }
}

/// Retire a loader: after this returns it publishes no observation.
pub(crate) fn retire(stats: &Mutex<CookedStats>, stop: &AtomicBool) {
    let _guard = stats.lock();
    stop.store(true, Ordering::Relaxed);
}

impl Loader {
    fn target(&self) -> Target<'_> {
        Target {
            device: &self.device,
            choice: &self.choice,
            stats: &self.stats,
            rays: self.rays,
            indirect: self.indirect,
            mesh_stage_limits: self.mesh_stage_limits.as_ref(),
            pinned: self.config.pinned.is_some(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run(
        self,
        mailbox: &Mailbox,
        resident: &Receiver<Arc<ResidentSet>>,
        stop: &AtomicBool,
        mut confirmed: Confirmed,
        mut restore: Option<RestoreAttempt>,
    ) {
        let CookedSource::Store(store) = &self.config.source else {
            return;
        };
        let mut watcher = HeadWatcher::new(AssetStore::new(store));
        let mut latest = None;
        let restore_seen = Instant::now();
        let mut demand = self.config.demand();
        // The newest posted upload still being filled. HEAD is polled between bounded fill
        // slices, so a newer publication supersedes it instead of waiting for it to finish.
        let mut filling: Option<Filler> = None;
        let mut restore_demand = None;
        let mut refused_restore = None;
        #[cfg(feature = "staging-probe")]
        let mut filling_publication = None;
        while !stop.load(Ordering::Relaxed) {
            let requested = self.config.demand();
            let mut prepare = requested != demand;
            demand = requested;
            while let Ok(set) = resident.try_recv() {
                confirmed = Confirmed::for_set(&set);
                // A newer HEAD may have been prepared behind this publication while it
                // waited to switch. Replan against the resources that actually won.
                prepare = true;
            }
            let head = match self.config.pinned {
                Some(head) => Ok(latest.is_none().then_some(head)),
                None => watcher.poll(),
            };
            match head {
                Ok(Some(head)) => {
                    latest = Some((head, Instant::now()));
                    prepare = true;
                }
                Ok(None) => {}
                Err(error) => self.fail(stop, &error.to_string()),
            }
            if let Some(attempt) = &restore {
                if attempt.refused() {
                    refused_restore = Some(attempt.head);
                    restore = None;
                    // HEAD may already have advanced while the restore had priority.
                    prepare = true;
                } else if Some(attempt.head) == confirmed.head {
                    restore = None;
                } else {
                    // New HEADs cannot supersede the first complete frame on this device.
                    prepare = restore_demand.as_ref() != Some(&demand);
                }
            }
            if let Some((head, seen)) = restore
                .as_ref()
                .map(|attempt| (attempt.head, restore_seen))
                .or(latest)
                && prepare
                && Some(head) != refused_restore
                && (Some(head) != confirmed.head || demand != confirmed.demand)
            {
                if restore.is_some() {
                    restore_demand = Some(demand.clone());
                }
                let store = watcher.store();
                let prepared = self
                    .config
                    .cache()
                    .publication(head)
                    .manifest(store)
                    .map_err(|error| error.to_string())
                    .and_then(|manifest| {
                        self.prepare(Source::Store(store, &manifest), &head, &demand, &confirmed)
                    });
                match prepared {
                    Ok((set, upload, filler)) => {
                        report(&self.stats, stop, |stats| {
                            stats.staged = Some(head.generation);
                        });
                        let pending = PendingSet {
                            base_head: confirmed.head,
                            base_demand: confirmed.demand.clone(),
                            set,
                            upload,
                            head_seen: seen,
                            staged: Instant::now(),
                            restore: restore.clone(),
                        };
                        mailbox.post(pending);
                        filling = Some(filler);
                        #[cfg(feature = "staging-probe")]
                        {
                            filling_publication =
                                Some((head.generation, confirmed.head.map(|base| base.generation)));
                        }
                    }
                    Err(error) => {
                        mailbox.refuse();
                        filling = None;
                        self.fail(stop, &format!("generation {}: {error}", head.generation));
                        if let Some(attempt) = &restore {
                            attempt.refuse();
                            continue;
                        }
                    }
                }
            }
            // Fill the bounded staging as the render thread frees it, for at most one poll
            // interval before looking at HEAD again.
            let Some(filler) = filling.as_mut() else {
                std::thread::park_timeout(self.config.poll_interval);
                continue;
            };
            let progress = filler.fill_until(stop, Instant::now() + self.config.poll_interval);
            // Done is reached after the final filled chunk is queued and its lock released.
            #[cfg(feature = "staging-probe")]
            if progress == Progress::Done {
                report(&self.stats, stop, |stats| {
                    stats.filled_staging = filling_publication;
                });
            }
            match progress {
                Progress::Waiting => {}
                Progress::Failed(reason) => {
                    self.fail(stop, &reason);
                    filling = None;
                    if let Some(attempt) = &restore {
                        attempt.refuse();
                    }
                }
                Progress::Done | Progress::Stopped => filling = None,
            }
        }
    }

    /// Prepare a fetched generation on this thread and post it, as the loader thread would.
    /// Products of `confirmed` (the drawn set) are reused rather than staged again. The caller
    /// fills the returned staging without waiting, as chunks free up.
    pub(crate) fn prepare_remote(
        &self,
        generation: &Arc<RemoteGeneration>,
        demand: &Demand,
        confirmed: &Confirmed,
        mailbox: &Mailbox,
        stop: &AtomicBool,
        restore: Option<RestoreAttempt>,
    ) -> Option<Filler> {
        let head = generation.head();
        if self.config.pinned.is_some_and(|pinned| pinned != head) {
            self.fail(
                stop,
                "fetched generation does not match the pinned publication",
            );
            return None;
        }
        let seen = Instant::now();
        let prepare = || self.prepare(Source::Remote(generation), &head, demand, confirmed);
        match self.config.notes.time(
            Work::Load,
            || "models and pictures that arrived".into(),
            prepare,
        ) {
            Ok((mut set, upload, filler)) => {
                if !set.row_base_colours.is_empty() || !set.skins.is_empty() {
                    set.remote_generation = Some(Arc::clone(generation));
                }
                report(&self.stats, stop, |stats| {
                    stats.staged = Some(head.generation);
                });
                mailbox.post(PendingSet {
                    base_head: confirmed.head,
                    base_demand: confirmed.demand.clone(),
                    set,
                    upload,
                    head_seen: seen,
                    staged: Instant::now(),
                    restore,
                });
                Some(filler)
            }
            Err(error) => {
                mailbox.refuse();
                self.fail(stop, &format!("generation {}: {error}", head.generation));
                if let Some(attempt) = restore {
                    attempt.refuse();
                }
                None
            }
        }
    }

    /// Note a fetched generation refused because it was chosen for another device generation
    /// or another profile choice. It never publishes, and is not a loader failure.
    pub(crate) fn refuse_choice(&self, choice: Option<&thrum_asset::ProfileChoice>) {
        if let Ok(mut stats) = self.stats.lock() {
            stats
                .refused_choices
                .push(choice.map(thrum_asset::ProfileChoice::generation));
        }
    }

    /// Record a failure once: a repeating error (an unreadable HEAD polled every interval) is
    /// kept as one entry, and the list stays bounded.
    pub(crate) fn fail(&self, stop: &AtomicBool, reason: &str) {
        const MAX_ERRORS: usize = 64;
        report(&self.stats, stop, |stats| {
            if stats.errors.last().is_some_and(|last| last == reason) {
                return;
            }
            if stats.errors.len() == MAX_ERRORS {
                stats.errors.remove(0);
            }
            stats.errors.push(reason.to_owned());
            stats.failures += 1;
        });
    }

    fn open_texture(
        &self,
        source: Source<'_>,
        confirmed: &Confirmed,
        hash: &ContentHash,
        kind: ProductKind,
    ) -> Result<Option<OpenedTexture>, AssetError> {
        let volume = kind == ProductKind::Volume;
        let sheet = kind == ProductKind::SpriteSheet;
        let wrong_kind = || AssetError::Malformed("texture dimension does not match its use");
        if let Some(texture) = confirmed.textures.get(hash) {
            let dimension = if volume {
                wgpu::TextureDimension::D3
            } else {
                wgpu::TextureDimension::D2
            };
            if texture.texture.dimension() != dimension || texture.sheet.is_some() != sheet {
                return Err(wrong_kind());
            }
            return Ok(None);
        }
        let bytes = source.map(hash)?;
        let opened = if sheet {
            OpenedTexture::Sheet(Arc::new(SheetProduct::open(bytes)?))
        } else {
            OpenedTexture::Image(Ktx2::open(bytes)?)
        };
        thrum_render::products::check_texture(&self.device, opened.texture(), volume, sheet)?;
        Ok(Some(opened))
    }

    fn open_font(
        &self,
        source: Source<'_>,
        confirmed: &Confirmed,
        hash: &ContentHash,
        scale: u32,
    ) -> Result<Option<OpenedTexture>, AssetError> {
        let old = confirmed.fonts.get(hash);
        if let Some(texture) = old
            && (scale == confirmed.demand.font_scale
                || texture
                    .font
                    .as_ref()
                    .is_some_and(|font| font.sizes()[0].pixel == 1))
        {
            return Ok(None);
        }
        let font = old
            .and_then(|texture| texture.font.clone())
            .map_or_else(|| FontProduct::open(source.map(hash)?).map(Arc::new), Ok)?;
        let sheet_scale = if font.sizes()[0].pixel == 1 { 1 } else { scale };
        let sheet = font.sheet(sheet_scale).cloned().ok_or_else(|| {
            AssetError::Io(std::io::Error::other(format!(
                "font scale {scale} was not cooked"
            )))
        })?;
        let opened = OpenedTexture::Font(font, sheet);
        thrum_render::products::check_texture(&self.device, opened.texture(), false, true)?;
        Ok(Some(opened))
    }

    fn open(
        &self,
        source: Source<'_>,
        demand: &Demand,
        confirmed: &Confirmed,
    ) -> Result<(Opened, Option<Profile>, Option<Profile>), AssetError> {
        let mut opened = Opened {
            hit_colours: HitColours::default(),
            leased: Vec::new(),
            meshes: Vec::new(),
            details: HashMap::new(),
            volume: None,
        };
        let mut texture_profile = None;
        let mut seen_meshes = HashSet::new();
        let mut seen_textures = HashSet::new();
        let pinned = self.config.pinned.is_some();
        for placement in self.config.held(&demand.models).0 {
            let mesh = source
                .resolve(&placement.mesh, &[Profile::Portable])
                .ok_or_else(|| {
                    self.target()
                        .unavailable("mesh", &placement.mesh, &[Profile::Portable])
                })?
                .product;
            if placement.own_materials {
                let product = MeshProduct::open(source.map(&mesh)?)?;
                let model = OpenedModel::open(
                    &self.target(),
                    source,
                    &placement.mesh,
                    &product.materials()?,
                    product.submeshes(),
                    [product.indices().len(), product.meshlets().len()],
                    confirmed,
                    &mut opened.details,
                )
                .map_err(|error| named_failure("model", &placement.mesh, error))?;
                texture_profile = model.profile.or(texture_profile);
                let resident =
                    confirmed.meshes.contains_key(&mesh) || (pinned && !seen_meshes.insert(mesh));
                opened.meshes.push(OpenedPlacement {
                    products: PlacementProducts::of_model(mesh),
                    mesh: (!resident).then_some(product),
                    look: OpenedLook::Model(model),
                });
                continue;
            }
            let texture = source
                .resolve(&placement.texture, self.choice.textures())
                .ok_or_else(|| {
                    self.target().unavailable(
                        "base colour",
                        &placement.texture,
                        self.choice.textures(),
                    )
                })?;
            texture_profile = Some(texture.profile);
            let mesh_product =
                if confirmed.meshes.contains_key(&mesh) || (pinned && !seen_meshes.insert(mesh)) {
                    None
                } else {
                    let product = MeshProduct::open(source.map(&mesh)?)?;
                    Some(product)
                };
            let texture_product = if pinned && !seen_textures.insert(texture.product) {
                None
            } else {
                self.open_texture(source, confirmed, &texture.product, ProductKind::Texture)?
            };
            let detail_normal = placement
                .detail_normal
                .as_deref()
                .map(|name| {
                    self.target()
                        .open_detail(source, name, confirmed, &mut opened.details)
                        .map_err(|error| named_failure("detail normal", name, error))
                })
                .transpose()?;
            let occlusion_texture = placement
                .occlusion_texture
                .as_deref()
                .map(|name| {
                    let details = &mut opened.details;
                    self.target()
                        .open_map(source, "occlusion", false, name, confirmed, details)
                        .map_err(|error| named_failure("occlusion texture", name, error))
                })
                .transpose()?;
            let mean_rgb = if self.rays.colours() {
                opened.hit_colours.named(
                    &confirmed.hit_colours,
                    source,
                    &placement.texture,
                    texture.product,
                    texture_product.as_ref(),
                )?
            } else {
                None
            };
            opened.meshes.push(OpenedPlacement {
                products: PlacementProducts {
                    mesh,
                    base_colour: texture.product,
                    detail_normal,
                    occlusion_texture,
                },
                mesh: mesh_product,
                look: OpenedLook::Named(texture_product, mean_rgb),
            });
        }
        let mut volume_profile = None;
        if let Some(placement) = &self.config.volume {
            let entry = source
                .resolve(&placement.name, self.choice.volumes())
                .ok_or_else(|| {
                    self.target()
                        .unavailable("volume", &placement.name, self.choice.volumes())
                })?;
            volume_profile = Some(entry.profile);
            let product =
                self.open_texture(source, confirmed, &entry.product, ProductKind::Volume)?;
            opened.volume = Some((entry.product, product));
        }
        for request in &self.config.leased {
            let kind = match request.dimension {
                wgpu::TextureDimension::D2 if self.config.leases_font(&request.name) => {
                    ProductKind::Font
                }
                wgpu::TextureDimension::D2 if self.config.leases_sheet(&request.name) => {
                    ProductKind::SpriteSheet
                }
                wgpu::TextureDimension::D2 => ProductKind::Texture,
                wgpu::TextureDimension::D3 => ProductKind::Volume,
                wgpu::TextureDimension::D1 => {
                    return Err(AssetError::UnsupportedTexture("leases require D2 or D3"));
                }
            };
            let profiles = if kind == ProductKind::Volume {
                self.choice.volumes()
            } else {
                self.choice.textures()
            };
            let entry = source
                .resolve(&request.name, profiles)
                .ok_or_else(|| self.target().unavailable("lease", &request.name, profiles))?;
            if entry.kind != kind {
                return Err(AssetError::Io(std::io::Error::other(format!(
                    "lease {}: expected {kind:?}, found {:?}",
                    request.name, entry.kind
                ))));
            }
            let product = if kind == ProductKind::Font {
                self.open_font(source, confirmed, &entry.product, demand.font_scale)
            } else {
                self.open_texture(source, confirmed, &entry.product, kind)
            }
            .map_err(|error| {
                AssetError::Io(std::io::Error::other(format!(
                    "lease {}: {error}",
                    request.name
                )))
            })?;
            let portable_hash = source.portable_hash(&request.name).ok_or_else(|| {
                self.target().unavailable(
                    "lease portable companion",
                    &request.name,
                    &[Profile::Portable],
                )
            })?;
            opened
                .leased
                .push((entry.product, portable_hash, entry.profile, product));
        }
        Ok((opened, texture_profile, volume_profile))
    }

    fn prepare(
        &self,
        source: Source<'_>,
        head: &Head,
        demand: &Demand,
        confirmed: &Confirmed,
    ) -> Result<(ResidentSet, StagedUpload, Filler), String> {
        let prepared = self.prepare_demand(source, head, demand, confirmed);
        if let Some(list) = &self.config.instances {
            list.refuse(prepared.is_err().then(|| Arc::clone(&demand.models)));
        }
        prepared
    }

    fn prepare_demand(
        &self,
        source: Source<'_>,
        head: &Head,
        demand: &Demand,
        confirmed: &Confirmed,
    ) -> Result<(ResidentSet, StagedUpload, Filler), String> {
        let (opened, texture_profile, volume_profile) = self
            .open(source, demand, confirmed)
            .map_err(|error| error.to_string())?;
        let mut plan = StagingPlan::new(
            #[cfg(all(feature = "draw-probe", target_os = "macos"))]
            self.ray_build_probe.clone(),
        );
        let mut set = ResidentSet {
            hit_colours: opened.hit_colours,
            rows: Vec::new(),
            row_base_colours: Vec::new(),
            remote_generation: None,
            head: *head,
            demand: demand.clone(),
            leased: Vec::new(),
            generation: head.generation,
            meshes: Vec::new(),
            skins: Vec::new(),
            volume: None,
            texture_profile,
            volume_profile,
            staged_mesh_table_bytes: 0,
        };
        if let Some(rows) = &self.config.rows {
            let shown = rows
                .shown
                .lock()
                .map_or_else(|_| Vec::default(), |shown| shown.clone());
            let retained: HashMap<_, _> = shown.iter().cloned().collect();
            for (index, name) in rows.names.iter().enumerate() {
                let hash = source
                    .resolve(name, &[Profile::Portable])
                    .ok_or_else(|| {
                        self.target()
                            .unavailable("mesh row", name, &[Profile::Portable])
                            .to_string()
                    })?
                    .product;
                let geometry = if let Some((_, geometry)) =
                    shown.get(index).filter(|(previous, _)| *previous == hash)
                {
                    geometry.clone()
                } else if let Some(geometry) =
                    confirmed.rows.get(&hash).or_else(|| retained.get(&hash))
                {
                    geometry.clone()
                } else if let Some((_, geometry)) =
                    rows.initial.iter().find(|(initial, _)| *initial == hash)
                {
                    geometry.clone()
                } else {
                    let product = MeshProduct::open(
                        source
                            .map(&hash)
                            .map_err(|error| format!("mesh row {name}: {error}"))?,
                    )
                    .map_err(|error| format!("mesh row {name}: {error}"))?;
                    crate::rows::mesh_row(
                        &product,
                        self.device.limits().max_storage_buffer_binding_size,
                    )
                    .map_err(|error| format!("mesh row {name}: {error}"))?
                };
                set.rows.push((hash, geometry));
            }
        }
        let mut textures = HashMap::new();
        let mut details = DetailUpload::with_opened(opened.details);
        let (placements, skinned) = self.config.held(&demand.models);
        set.meshes = OpenedPlacement::stage_all(
            &self.target(),
            &mut plan,
            &placements,
            confirmed,
            opened.meshes,
            &mut details,
            &mut textures,
        )?;
        if let Some((hash, product)) = opened.volume {
            let volume = self.target().resident_texture(
                &mut plan,
                confirmed,
                &mut textures,
                hash,
                product,
            )?;
            set.volume = Some((hash, volume));
        }
        // Reuse placement textures and repeated lease names within this publication too.
        for ((hash, portable_hash, profile, product), request) in
            opened.leased.into_iter().zip(&self.config.leased)
        {
            let texture = match product {
                Some(OpenedTexture::Font(_, _)) => crate::device::share_device(
                    self.target()
                        .stage_texture(&mut plan, product.ok_or("lost font")?),
                ),
                Some(product) => textures.get(&hash).cloned().unwrap_or_else(|| {
                    crate::device::share_device(self.target().stage_texture(&mut plan, product))
                }),
                None if self.config.leases_font(&request.name) => {
                    Arc::clone(confirmed.fonts.get(&hash).ok_or("lost leased font")?)
                }
                None => Arc::clone(
                    textures
                        .get(&hash)
                        .or_else(|| confirmed.textures.get(&hash))
                        .ok_or("lost leased texture")?,
                ),
            };
            if texture.texture.dimension() != request.dimension {
                return Err(format!(
                    "lease {}: texture dimension does not match its use",
                    request.name
                ));
            }
            if texture.font.is_none() {
                textures.insert(hash, Arc::clone(&texture));
            }
            set.leased.push((hash, portable_hash, profile, texture));
        }
        if let Some(rows) = self
            .config
            .rows
            .as_ref()
            .filter(|rows| rows.has_base_colours())
        {
            let mut selected = HashMap::new();
            for name in &rows.base_colours {
                let binding = name
                    .as_ref()
                    .map(|name| {
                        self.row_base_colour(
                            source,
                            name,
                            confirmed,
                            &textures,
                            &mut selected,
                            &mut plan,
                        )
                        .map(|(binding, profile)| {
                            set.texture_profile.get_or_insert(profile);
                            binding
                        })
                        .map_err(|error| match error {
                            AssetError::Unavailable(unavailable) => unavailable.to_string(),
                            error => format!("row base colour {name}: {error}"),
                        })
                    })
                    .transpose()?;
                set.row_base_colours.push(binding);
            }
        }
        set.skins = self.prepare_skins(
            &self.config.cache().publication(*head),
            source,
            &skinned,
            confirmed,
            &mut textures,
            &mut details,
            &mut plan,
        )?;
        set.staged_mesh_table_bytes = plan.mesh_table_bytes;
        let (upload, filler) = plan.finish(&self.ring)?;
        Ok((set, upload, filler))
    }

    fn prepare_skins(
        &self,
        catalog: &RigCatalog,
        source: Source<'_>,
        skinned: &[&crate::SkinnedPlacement],
        confirmed: &Confirmed,
        textures: &mut HashMap<ContentHash, Arc<GpuTexture>>,
        details: &mut DetailUpload,
        plan: &mut StagingPlan,
    ) -> Result<Vec<ResidentSkin>, String> {
        let mut placements = Vec::with_capacity(skinned.len());
        let mut skins = HashMap::<RigKey, Arc<SkinResident>>::new();
        for placement in skinned {
            let moved = placement.locomoted.as_ref().map(|locomoted| &locomoted.set);
            let clips = std::iter::once(&placement.clip).chain(&placement.extra_clips);
            let hashes = RigKey::resolve(
                source,
                &placement.skeleton,
                &placement.geometry.mesh,
                clips.map(String::as_str),
                moved.or(placement.gaits.as_ref()).map(String::as_str),
                placement.cloths.iter().map(String::as_str),
            )
            .map_err(|error| match error {
                AssetError::Unavailable(missing) => self
                    .target()
                    .unavailable(missing.reader, &missing.name, &missing.attempts)
                    .to_string(),
                error => error.to_string(),
            })?;
            let resident = if let Some(resident) =
                skins.get(&hashes).or_else(|| confirmed.skins.get(&hashes))
            {
                Arc::clone(resident)
            } else {
                let rig = catalog
                    .rig(source, &hashes)
                    .map_err(|error| error.to_string())?;
                crate::device::share_device(SkinResident::stage(&self.device, plan, &rig)?)
            };
            let (products, look) = self.prepare_skin_look(
                source,
                &placement.geometry,
                hashes.skin(),
                resident.product.skin(),
                confirmed,
                textures,
                details,
                plan,
            )?;
            skins.insert(hashes.clone(), Arc::clone(&resident));
            placements.push(ResidentSkin {
                hashes,
                products,
                skin: resident,
                look,
            });
        }
        Ok(placements)
    }

    /// Resolve and stage what one skinned placement wears.
    fn prepare_skin_look(
        &self,
        source: Source<'_>,
        geometry: &crate::MeshPlacement,
        mesh: ContentHash,
        skin: &Skin,
        confirmed: &Confirmed,
        textures: &mut HashMap<ContentHash, Arc<GpuTexture>>,
        details: &mut DetailUpload,
        plan: &mut StagingPlan,
    ) -> Result<(PlacementProducts, ResidentLook), String> {
        if geometry.own_materials {
            let model = skin
                .materials()
                .and_then(|table| {
                    OpenedModel::open(
                        &self.target(),
                        source,
                        // A moving model's skin shares the maps of its still mesh.
                        geometry
                            .mesh
                            .strip_suffix("#skin")
                            .unwrap_or(&geometry.mesh),
                        &table,
                        skin.submeshes(),
                        [skin.indices().len(), 0],
                        confirmed,
                        &mut details.opened,
                    )
                })
                .map_err(|error| named_failure("model", &geometry.mesh, error).to_string())?;
            let model = model.stage(&self.target(), plan, confirmed, textures, details)?;
            return Ok((
                PlacementProducts::of_model(mesh),
                ResidentLook::Model(model),
            ));
        }
        let profiles = self.choice.textures();
        let entry = source.resolve(&geometry.texture, profiles).ok_or_else(|| {
            self.target()
                .unavailable("cooked skin", &geometry.texture, profiles)
                .to_string()
        })?;
        if entry.kind != ProductKind::Texture {
            return Err(format!(
                "cooked skin {}: expected {:?}, found {:?}",
                geometry.texture,
                ProductKind::Texture,
                entry.kind
            ));
        }
        let opened = if textures.contains_key(&entry.product) {
            None
        } else {
            self.open_texture(source, confirmed, &entry.product, ProductKind::Texture)
                .map_err(|error| error.to_string())?
        };
        let base_colour =
            self.target()
                .resident_texture(plan, confirmed, textures, entry.product, opened)?;
        let detail_normal = geometry
            .detail_normal
            .as_deref()
            .map(|name| {
                self.target()
                    .open_detail(source, name, confirmed, &mut details.opened)
                    .map_err(|error| format!("detail normal {name}: {error}"))
            })
            .transpose()?;
        let detail = detail_normal
            .map(|(hash, _)| {
                self.target()
                    .stage_detail(plan, confirmed, textures, details, hash)
            })
            .transpose()?;
        let occlusion_texture = geometry
            .occlusion_texture
            .as_deref()
            .map(|name| {
                self.target()
                    .open_map(
                        source,
                        "occlusion",
                        false,
                        name,
                        confirmed,
                        &mut details.opened,
                    )
                    .map_err(|error| format!("occlusion texture {name}: {error}"))
            })
            .transpose()?;
        let occlusion = occlusion_texture
            .map(|(hash, _)| {
                self.target()
                    .stage_detail(plan, confirmed, textures, details, hash)
            })
            .transpose()?;
        Ok((
            PlacementProducts {
                mesh,
                base_colour: entry.product,
                detail_normal,
                occlusion_texture,
            },
            ResidentLook::Named {
                base_colour,
                mean: None,
                detail,
                occlusion,
            },
        ))
    }

    fn row_base_colour(
        &self,
        source: Source<'_>,
        name: &str,
        confirmed: &Confirmed,
        textures: &HashMap<ContentHash, Arc<GpuTexture>>,
        selected: &mut HashMap<(ContentHash, ContentHash), RowBaseColour>,
        plan: &mut StagingPlan,
    ) -> Result<(RowBaseColour, Profile), AssetError> {
        let entry = source
            .resolve(name, self.choice.textures())
            .ok_or_else(|| {
                self.target()
                    .unavailable("row base colour", name, self.choice.textures())
            })?;
        let portable = source.resolve(name, &[Profile::Portable]).ok_or_else(|| {
            self.target()
                .unavailable("row opacity companion", name, &[Profile::Portable])
        })?;
        if entry.kind != ProductKind::Texture || portable.kind != ProductKind::Texture {
            return Err(AssetError::Malformed("expected a 2D colour texture"));
        }
        let hash = entry.product;
        let opaque = portable.product;
        if let Some(binding) = selected.get(&(hash, opaque)).or_else(|| {
            confirmed
                .row_base_colours
                .get(&hash)
                .filter(|binding| binding.opaque == opaque)
        }) {
            return Ok((binding.clone(), entry.profile));
        }

        // All cooked profiles originate in the same RGBA mip chain. Check the
        // portable product's alpha, including when the sampled profile is compressed.
        let rgba = Ktx2::open(source.map(&opaque)?)?;
        if rgba.format() != Ktx2Format::Rgba8Srgb
            || rgba.is_3d()
            || rgba.array_layers() != 0
            || rgba.levels().iter().any(|mip| {
                rgba.level_data(mip)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] != 255)
            })
        {
            return Err(AssetError::UnsupportedTexture(
                "row base colour must be opaque sRGB",
            ));
        }
        let mean_linear_rgb = (self.rays.colours())
            .then(|| mean_linear_rgb_from_ktx(&rgba))
            .flatten();
        let texture = if let Some(texture) = textures
            .get(&hash)
            .or_else(|| confirmed.textures.get(&hash))
        {
            Arc::clone(texture)
        } else {
            let opened = OpenedTexture::Image(if hash == opaque {
                rgba
            } else {
                Ktx2::open(source.map(&hash)?)?
            });
            thrum_render::products::check_texture(&self.device, opened.texture(), false, false)?;
            crate::device::share_device(self.target().stage_texture(plan, opened))
        };
        let gpu = &texture.texture;
        if gpu.dimension() != wgpu::TextureDimension::D2
            || gpu.depth_or_array_layers() != 1
            || texture.sheet.is_some()
            || !gpu.format().is_srgb()
            || gpu.mip_level_count() != gpu.width().max(gpu.height()).ilog2() + 1
        {
            return Err(AssetError::UnsupportedTexture(
                "row base colour requires a mipmapped 2D sRGB texture",
            ));
        }
        let array_view = gpu.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let binding = RowBaseColour {
            hash,
            opaque,
            texture,
            array_view,
            mean_linear_rgb,
        };
        selected.insert((hash, opaque), binding.clone());
        Ok((binding, entry.profile))
    }
}

/// `error` with the binding it belongs to; an unavailable name already carries its own.
fn named_failure(what: &str, name: &str, error: AssetError) -> AssetError {
    match error {
        AssetError::Unavailable(_) => error,
        error => AssetError::Io(std::io::Error::other(format!("{what} {name}: {error}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_display_checks_without_taking_a_loader_message() {
        let mailbox = Mailbox::default();
        assert!(mailbox.settled());
        let posting = mailbox.0.lock().unwrap();
        assert!(!mailbox.settled(), "a writer holds the slot");
        drop(posting);
        mailbox.refuse();
        assert!(!mailbox.settled());
        assert!(matches!(mailbox.take(), Some(Err(()))));
        assert!(mailbox.settled());
    }

    #[test]
    fn a_retired_loader_publishes_no_observation() {
        let stats = Mutex::new(CookedStats::default());
        let stop = AtomicBool::new(false);
        report(&stats, &stop, |stats| stats.staged = Some(2));
        retire(&stats, &stop);
        // A retired loader finishing an older HEAD, or failing on its old device, after retirement.
        report(&stats, &stop, |stats| {
            stats.staged = Some(1);
            stats.errors.push("old device".into());
        });
        let stats = stats.lock().expect("stats");
        assert_eq!(stats.staged, Some(2));
        assert_eq!(stats.errors, Vec::<String>::new());
    }
}
