use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;

use crate::{
    ClipAsset, Error, Model, ModelAsset, ModelClip, Result, Sprite, SpriteAsset, data::schema_id,
    definition::model::Solid,
};

#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
type FrameMetrics = ([f32; 2], [f32; 2], f32);

#[derive(Default)]
pub(super) struct Assets {
    /// Wire values carry keys. A pending question keeps the names of the
    /// catalog used to draw its picture, even through a hot replacement.
    #[cfg(feature = "dev")]
    pub(super) picture_names: std::sync::Arc<BTreeMap<u128, String>>,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) metrics: Vec<Option<FrameMetrics>>,
    pub(super) shaders: BTreeMap<String, String>,
    pub(super) effects: BTreeMap<u128, thrum_schema::effect::EffectSpec>,
    pub(super) sheets: Vec<String>,
    pub(super) frames: BTreeMap<u128, Frame>,
    pub(super) clips: BTreeMap<u128, Clip>,
    pub(super) tiles: BTreeMap<String, BTreeMap<String, Tile>>,
    pub(super) store: Option<PathBuf>,
    /// The catalog's models, in the order the renderer is given them.
    pub(super) models: Models,
    /// The catalog's cooked sounds, by name.
    pub(crate) sounds: Vec<String>,
    /// The catalog's tracks, each with the layer names its `Music(..)` file lists.
    pub(crate) tracks: Vec<(String, Vec<String>)>,
}

/// One catalog record, told apart by its key: a serde untagged enum would lose a sheet's numbered cells.
enum Record {
    Sheet(SheetRecord),
    Sound {
        sound: String,
    },
    Shader(ShaderRecord),
    Effect(EffectRecord),
    Music {
        music: String,
        layers: Vec<String>,
    },
    Model(ModelRecord),
    /// The renderer finds a soil by its name.
    Soil {
        soil: String,
    },
    /// A map is compiled into the game.
    Map,
    /// What stands in a level is in `src/art.world`.
    Level {
        level: String,
    },
}

#[derive(Deserialize)]
struct ModelRecord {
    model: String,
    low: [f32; 3],
    high: [f32; 3],
    clips: Vec<ModelClipRecord>,
    /// Why a [`Figure`](crate::Figure) cannot walk it, when its clips say that it should.
    #[serde(default)]
    no_figure: Option<String>,
    #[serde(default)]
    cloths: Vec<ClothRecord>,
    #[serde(default)]
    stances: Vec<String>,
    #[serde(default)]
    sockets: Vec<SocketRecord>,
    /// What it falls with, which only its constant reads.
    #[serde(default)]
    limbs: Vec<[f32; 9]>,
}

#[derive(Deserialize)]
struct SocketRecord {
    name: String,
}

#[derive(Deserialize)]
struct ClothRecord {
    name: String,
    /// Why it follows the bones, when it does.
    #[serde(default)]
    left: Option<String>,
}

#[derive(Deserialize)]
struct ModelClipRecord {
    name: String,
    /// A gait's own speed in metres a second.
    #[serde(default)]
    pace: Option<f32>,
}

/// Catalog order fixes the renderer's model and clip rows. Keep the records immutable
/// once the index has been built. A compatible reload can replace bounds while a
/// prepared list and its loader keep the same row numbers.
#[derive(Default)]
pub(super) struct Models {
    records: Vec<CatalogModel>,
    order: ModelOrder,
}

#[derive(Default, Clone)]
pub(super) struct ModelOrder(Option<std::sync::Arc<Positions>>);

#[derive(Default)]
struct Positions {
    models: BTreeMap<u128, usize>,
    clips: BTreeMap<(usize, u128), usize>,
}

impl From<Vec<CatalogModel>> for Models {
    fn from(records: Vec<CatalogModel>) -> Self {
        if records.is_empty() {
            return Self::default();
        }
        let mut positions = Positions::default();
        for (index, model) in records.iter().enumerate() {
            // Generated catalogs and old stores both use the first matching ID.
            positions.models.entry(model.id).or_insert(index);
            for (position, clip) in model.clips.iter().enumerate() {
                positions.clips.entry((index, clip.id)).or_insert(position);
            }
        }
        Self {
            records,
            order: ModelOrder(Some(std::sync::Arc::new(positions))),
        }
    }
}

impl Models {
    pub(super) fn order(&self) -> &ModelOrder {
        &self.order
    }
}

impl std::ops::Deref for Models {
    type Target = [CatalogModel];

    fn deref(&self) -> &Self::Target {
        &self.records
    }
}

impl ModelOrder {
    pub(super) fn position(&self, id: u128) -> Option<usize> {
        self.0.as_ref()?.models.get(&id).copied()
    }

    pub(super) fn clip(&self, model: usize, id: u128) -> Option<usize> {
        self.0.as_ref()?.clips.get(&(model, id)).copied()
    }
}

/// A model as its file was last cooked: the box it fills at rest, and its clips.
pub(super) struct CatalogModel {
    pub(super) name: String,
    pub(super) id: u128,
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
    pub(super) clips: Vec<CatalogClip>,
    /// Why a [`Figure`](crate::Figure) cannot walk it, or `None` for one cooked with gaits.
    pub(super) no_figure: Option<String>,
    /// The names of its meshes that swing.
    pub(super) cloths: Vec<String>,
    /// The identities of its stances and of the places on its body.
    pub(super) parts: Vec<CatalogClip>,
}

pub(super) struct CatalogClip {
    pub(super) name: String,
    pub(super) id: u128,
}

impl CatalogModel {
    pub(super) fn new(name: String, low: [f32; 3], high: [f32; 3], clips: Vec<String>) -> Self {
        let id = schema_id(&name, &[]);
        let clip = |name: String| CatalogClip {
            id: ModelClip::id(id, &name),
            name,
        };
        Self {
            name,
            id,
            low,
            high,
            no_figure: Some(if clips.is_empty() {
                "it has no clips".into()
            } else {
                format!(
                    "it has no clip named Idle beside a gait such as Walk or Run, only {}",
                    clips.join(", ")
                )
            }),
            clips: clips.into_iter().map(clip).collect(),
            cloths: Vec::new(),
            parts: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
struct ShaderRecord {
    shader: String,
    wgsl: String,
}

use thrum_schema::{effect::EffectRecord, sheet::SheetRecord};

#[derive(Deserialize)]
struct SoundRecord {
    sound: String,
}

#[derive(Deserialize)]
struct SoilRecord {
    soil: String,
}

#[derive(Deserialize)]
struct MusicRecord {
    music: String,
    layers: Vec<String>,
}

impl Record {
    fn read(value: serde_json::Value) -> serde_json::Result<Self> {
        if value.get("shader").is_some() {
            serde_json::from_value(value).map(Self::Shader)
        } else if value.get("effect").is_some() {
            serde_json::from_value(value).map(Self::Effect)
        } else if value.get("sound").is_some() {
            let SoundRecord { sound } = serde_json::from_value(value)?;
            Ok(Self::Sound { sound })
        } else if value.get("music").is_some() {
            let MusicRecord { music, layers } = serde_json::from_value(value)?;
            Ok(Self::Music { music, layers })
        } else if value.get("soil").is_some() {
            let SoilRecord { soil } = serde_json::from_value(value)?;
            Ok(Self::Soil { soil })
        } else if value.get("map").is_some() {
            Ok(Self::Map)
        } else if value.get("model").is_some() {
            serde_json::from_value(value).map(Self::Model)
        } else if let Some(level) = value.get("level").and_then(|level| level.as_str()) {
            let level = level.to_owned();
            Ok(Self::Level { level })
        } else {
            serde_json::from_value(value).map(Self::Sheet)
        }
    }
}

#[derive(Clone)]
pub(super) struct Frame {
    pub(super) sheet: usize,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) metrics_sheet: usize,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) name: String,
    pub(super) cooked_name: String,
}

pub(super) struct Clip {
    pub(super) frames: Vec<Frame>,
    pub(super) fps: f32,
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl Clip {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the elapsed clip loop selects a bounded nonnegative frame"
    )]
    pub(super) fn frame(&self, elapsed: f32) -> Option<&Frame> {
        if self.frames.is_empty() {
            return None;
        }
        let index = (elapsed * self.fps).floor() as usize % self.frames.len();
        self.frames.get(index)
    }
}

pub(super) struct Tile {
    pub(super) fill: Frame,
    pub(super) top: Option<Frame>,
}

impl Assets {
    /// The caller checks entity capacity and UI presence. These are the remaining
    /// inputs that decide world slot ranges, sheet leases and fragment pipelines.
    /// Sprite frames, clips and tile definitions are read from the new catalog.
    #[cfg(any(test, all(feature = "dev", thrum_play, target_os = "macos")))]
    pub(super) fn matches_prepared(&self, next: &Self) -> bool {
        let has_tiles = |assets: &Assets| assets.tiles.values().any(|tiles| !tiles.is_empty());
        self.store == next.store
            && self.sheets == next.sheets
            && self.shaders == next.shaders
            && self.models.len() == next.models.len()
            && self
                .models
                .iter()
                .zip(next.models.iter())
                .all(|(old, new)| {
                    let ids = |clip: &CatalogClip| clip.id;
                    old.id == new.id
                        && old.cloths == new.cloths
                        && old.clips.iter().map(ids).eq(new.clips.iter().map(ids))
                })
            && self.frames.is_empty() == next.frames.is_empty()
            && has_tiles(self) == has_tiles(next)
    }

    pub(super) fn load_from(
        package: &str,
        location: Option<&str>,
        embedded: Option<&str>,
    ) -> Result<Self> {
        let folder = build_folder(package, location);
        let store = store(folder.as_deref());
        let local =
            folder.and_then(|folder| std::fs::read_to_string(folder.join("catalog.json")).ok());
        let catalog = match embedded.or(local.as_deref()) {
            Some(raw) => Self::read(raw, store)?,
            None => Self::default(),
        };
        #[cfg(all(thrum_play, feature = "dev", target_arch = "wasm32"))]
        let catalog = {
            let mut catalog = catalog;
            if let Some(hooks) = crate::library::page::shaders() {
                catalog.shaders = serde_json::from_str(&hooks)
                    .map_err(|why| Error::invalid("development shaders", why.to_string()))?;
            }
            if let Some(saved) = crate::library::page::effects() {
                catalog.page_effects(&saved)?;
            }
            catalog
        };
        Ok(catalog)
    }

    fn effect(&mut self, EffectRecord { effect, spec }: EffectRecord) {
        let id = schema_id(&effect, &[]);
        #[cfg(feature = "dev")]
        std::sync::Arc::make_mut(&mut self.picture_names).insert(id, effect);
        self.effects.insert(id, spec);
    }

    /// A page starts with its compiled catalog. A saved set supersedes that whole set,
    /// even if the last edit removed the last effect.
    #[cfg(any(test, all(thrum_play, feature = "dev", target_arch = "wasm32")))]
    fn page_effects(&mut self, raw: &str) -> Result<()> {
        let saved: Option<BTreeMap<String, thrum_schema::effect::EffectSpec>> =
            serde_json::from_str(raw)
                .map_err(|why| Error::invalid("development effects", why.to_string()))?;
        let Some(saved) = saved else {
            return Ok(());
        };
        // A model or sprite can use the same picture name as an effect.
        #[cfg(feature = "dev")]
        for id in self.effects.keys() {
            if !self.frames.contains_key(id)
                && !self.clips.contains_key(id)
                && self.models.order().position(*id).is_none()
            {
                std::sync::Arc::make_mut(&mut self.picture_names).remove(id);
            }
        }
        self.effects.clear();
        for (effect, spec) in saved {
            self.effect(EffectRecord { effect, spec });
        }
        Ok(())
    }

    pub(crate) fn read(raw: &str, store: Option<PathBuf>) -> Result<Self> {
        let records = serde_json::from_str::<Vec<serde_json::Value>>(raw)
            .and_then(|records| {
                records
                    .into_iter()
                    .map(Record::read)
                    .collect::<serde_json::Result<Vec<_>>>()
            })
            .map_err(|error| Error::invalid("asset catalog", error.to_string()))?;
        if records.is_empty() {
            return Ok(Self::default());
        }
        let mut assets = Self {
            store,
            ..Self::default()
        };
        let mut models = Vec::new();
        for record in records {
            let description = match record {
                Record::Sheet(description) => description,
                Record::Shader(ShaderRecord { shader, wgsl }) => {
                    assets.shaders.insert(shader, wgsl);
                    continue;
                }
                Record::Effect(record) => {
                    assets.effect(record);
                    continue;
                }
                Record::Soil { soil } | Record::Level { level: soil } => {
                    if soil.is_empty() {
                        return Err(Error::invalid("asset catalog", "an asset has no name"));
                    }
                    continue;
                }
                Record::Map => continue,
                Record::Sound { sound } => {
                    assets.sounds.push(sound);
                    continue;
                }
                Record::Music { music, layers } => {
                    assets.tracks.push((music, layers));
                    continue;
                }
                Record::Model(model) => {
                    let walks = model.clips.iter().any(|clip| clip.pace.is_some());
                    let clips = model.clips.into_iter().map(|clip| clip.name).collect();
                    let mut read = CatalogModel::new(model.model, model.low, model.high, clips);
                    if walks || model.no_figure.is_some() {
                        read.no_figure = model.no_figure;
                    }
                    let swing = model
                        .cloths
                        .into_iter()
                        .filter(|cloth| cloth.left.is_none());
                    read.cloths = swing.map(|cloth| cloth.name).collect();
                    let sockets = model.sockets.into_iter().map(|own| own.name);
                    let limbs = (!model.limbs.is_empty()).then(|| "LIMBS".to_owned());
                    let parts = model.stances.into_iter().chain(sockets).chain(limbs);
                    let part = |name: String| CatalogClip {
                        id: ModelClip::id(read.id, &name),
                        name,
                    };
                    read.parts = parts.map(part).collect();
                    #[cfg(feature = "dev")]
                    std::sync::Arc::make_mut(&mut assets.picture_names)
                        .insert(read.id, read.name.clone());
                    models.push(read);
                    continue;
                }
            };
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            let metrics_ordinal = {
                let index = assets.metrics.len();
                assets.metrics.push(description.metrics);
                index
            };
            let sheet = description.sheet;
            let (product_name, grouped) = match description.product {
                Some(product) => (product, true),
                None => (sheet.clone(), false),
            };
            let ordinal = if let Some(existing) = assets
                .sheets
                .iter()
                .position(|existing| existing == &product_name)
            {
                existing
            } else {
                let index = assets.sheets.len();
                assets.sheets.push(product_name);
                index
            };
            let frame = |name: String| {
                #[cfg(all(
                    feature = "dev",
                    thrum_ui,
                    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                ))]
                let cooked_name = if grouped {
                    format!("{sheet}/{name}")
                } else {
                    name.clone()
                };
                #[cfg(not(all(
                    feature = "dev",
                    thrum_ui,
                    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                )))]
                let cooked_name = if grouped {
                    format!("{sheet}/{name}")
                } else {
                    name
                };
                Frame {
                    sheet: ordinal,
                    #[cfg(all(
                        feature = "dev",
                        thrum_ui,
                        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                    ))]
                    metrics_sheet: metrics_ordinal,
                    #[cfg(all(
                        feature = "dev",
                        thrum_ui,
                        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                    ))]
                    name,
                    cooked_name,
                }
            };
            let id = |name: &str| {
                let name = format!("{sheet}/{name}");
                schema_id(&name, &[])
            };
            for name in description.frames {
                #[cfg(feature = "dev")]
                std::sync::Arc::make_mut(&mut assets.picture_names)
                    .insert(id(&name), format!("{sheet}/{name}"));
                assets.frames.insert(id(&name), frame(name));
            }
            for (name, clip) in description.clips {
                #[cfg(feature = "dev")]
                std::sync::Arc::make_mut(&mut assets.picture_names)
                    .insert(id(&name), format!("{sheet}/{name}"));
                assets.clips.insert(
                    id(&name),
                    Clip {
                        frames: clip.frames.into_iter().map(frame).collect(),
                        fps: clip.fps,
                    },
                );
            }
            let mut tiles = BTreeMap::new();
            for (name, tile) in description.tiles {
                let cell = |index: u32| {
                    description
                        .cells
                        .get(&index)
                        .cloned()
                        .map(frame)
                        .ok_or_else(|| Error::invalid(&sheet, format!("missing tile cell {index}")))
                };
                tiles.insert(
                    name,
                    Tile {
                        fill: cell(tile.fill)?,
                        top: tile.top.map(cell).transpose()?,
                    },
                );
            }
            assets.tiles.insert(sheet, tiles);
        }
        assets.models = models.into();
        Ok(assets)
    }

    /// Whether pictures wait for the store: it has sheets or models, and not only sounds.
    #[cfg(thrum_play)]
    pub(super) fn has_pictures(&self) -> bool {
        !(self.sheets.is_empty() && self.models.is_empty())
    }

    pub(super) fn verify_store(
        &self,
        #[cfg(not(target_arch = "wasm32"))] cache: &thrum_animation::AssetCache,
    ) -> Result {
        let cooked = !self.sheets.is_empty() || !self.models.is_empty();
        if cooked && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.verify_music(cache)?;
        Ok(())
    }

    /// A store cooked with other layers than the game was built with would route a layer's
    /// volume to the wrong recording, so the game does not start.
    #[cfg(not(target_arch = "wasm32"))]
    fn verify_music(&self, cache: &thrum_animation::AssetCache) -> Result {
        if let Some(path) = &self.store
            && !self.tracks.is_empty()
        {
            use thrum_asset::AssetStore;
            let store = AssetStore::new(path);
            // Resolve every layer list from one published manifest, even if a cook publishes during verification.
            let Some(manifest) = store
                .read_head()
                .ok()
                .flatten()
                .and_then(|head| cache.publication(head).manifest(&store).ok())
            else {
                return Ok(());
            };
            return self.verify_tracks(thrum_asset::Products::Store(&store, &manifest));
        }
        Ok(())
    }

    /// The published catalog and music layer order must agree also on a fetched page.
    #[cfg(any(not(target_arch = "wasm32"), thrum_play))]
    pub(super) fn verify_tracks(&self, products: thrum_asset::Products<'_>) -> Result {
        use thrum_asset::{Profile, audio::MusicProduct};
        for (track, layers) in &self.tracks {
            let Some(entry) = products.resolve(track, &[Profile::Portable]) else {
                continue;
            };
            let Ok(bytes) = products.map(&entry.product) else {
                continue;
            };
            let Ok(music) = MusicProduct::open(&bytes) else {
                continue;
            };
            let cooked: Vec<_> = music
                .layout()
                .layer_names(&bytes)
                .into_iter()
                .flatten()
                .map(str::to_owned)
                .collect();
            if !crate::definition::layers_agree(layers, &cooked) {
                return Err(other_layers(track, layers, &cooked));
            }
        }
        Ok(())
    }

    pub(super) fn model(&self, model: &Model, owner: impl Fn() -> String) -> Result {
        let Solid::Asset(asset) = model.solid else {
            return Ok(());
        };
        if self.models.is_empty() && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        let index = self
            .models
            .order()
            .position(asset.name.id())
            .ok_or_else(|| missing_model(&owner(), asset))?;
        if let Some(clip) = model.played.map(|played| played.clip())
            && self.models.order().clip(index, clip.clip.id).is_none()
        {
            return Err(missing_model_clip(&owner(), asset, clip));
        }
        Ok(())
    }

    pub(super) fn sprite(&self, sprite: &Sprite, owner: impl Fn() -> String) -> Result {
        if self.sheets.is_empty() && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        if !self.frames.contains_key(&sprite.asset.id) {
            return Err(missing(&owner(), sprite.asset));
        }
        if let Some(clip) = sprite.clip
            && !self.clips.contains_key(&clip.id)
        {
            return Err(missing_clip(&owner(), clip));
        }
        Ok(())
    }
}

/// T0614: a model that the catalog does not have.
pub(super) fn missing_model(owner: &str, asset: ModelAsset) -> Error {
    Error::refused(
        "T0614",
        owner,
        format!("missing model asset {:?}", asset.name),
        "Use a constant of the generated asset catalog, or restore the file and run thrum run.",
    )
}

/// T0614: a clip that the model it plays on does not have.
pub(super) fn missing_model_clip(owner: &str, asset: ModelAsset, clip: ModelClip) -> Error {
    Error::refused(
        "T0614",
        owner,
        format!("model {:?} has no clip {:?}", asset.name, clip.clip),
        "Play a clip from the model's own module of the generated asset catalog.",
    )
}

fn missing_store() -> Error {
    Error::refused(
        "T0613",
        "cooked asset store",
        "there is no cooked store for this game",
        "Run thrum check --cook, or thrum run, to cook the authored assets and write the catalog.",
    )
}

/// Refuse a cooked store whose tracks have other layers than this catalog lists, as a game's startup does.
///
/// ```
/// let catalog = r#"[{"music": "music/night", "layers": ["calm", "boss"]}]"#;
/// assert!(thrum::__verify_cooked_music(catalog, std::path::Path::new("no-store")).is_ok());
/// ```
///
/// # Errors
/// T0615 names the track, the catalog's list, the store's list and the command that cooks it again.
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub fn __verify_cooked_music(catalog: &str, store: &std::path::Path) -> Result {
    Assets::read(catalog, Some(store.to_path_buf()))?
        .verify_music(&thrum_animation::AssetCache::default())
}

/// T0615: the cooked store's track has other layers than the catalog the game was built with.
#[cfg(any(not(target_arch = "wasm32"), thrum_play))]
pub(crate) fn other_layers(track: &str, catalog: &[String], store: &[String]) -> Error {
    Error::refused(
        "T0615",
        format!("music {track:?}"),
        format!("the game was built with layers {catalog:?}, but the cooked store has {store:?}"),
        "Cook the store and rebuild the game together with `thrum run`.",
    )
}

fn missing(owner: &str, asset: SpriteAsset) -> Error {
    Error::refused(
        "T0614",
        owner,
        format!(
            "missing sprite asset {}",
            asset.label.unwrap_or("(unnamed)")
        ),
        "Use the generated asset catalog or correct the sheet and run thrum run.",
    )
}

fn missing_clip(owner: &str, asset: ClipAsset) -> Error {
    Error::refused(
        "T0614",
        owner,
        format!("missing clip asset {}", asset.label.unwrap_or("(unnamed)")),
        "Use the generated asset catalog or correct the sheet and run thrum run.",
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn build_folder(package: &str, store: Option<&str>) -> Option<PathBuf> {
    if let Some(store) = store {
        return PathBuf::from(store)
            .parent()
            .map(std::path::Path::to_path_buf);
    }
    // Beside a built game, the build folder's `sdk/<package>`. In an exported game it is inside the
    // bundle: an iPhone app's own folder, or a Mac app's `Contents/Resources`.
    let executable = std::env::current_exe().ok()?;
    executable
        .ancestors()
        .flat_map(|directory| [directory.join("sdk"), directory.join("Resources/sdk")])
        .map(|directory| directory.join(package))
        .find(|directory| directory.join("catalog.json").is_file())
}

#[cfg(target_arch = "wasm32")]
fn build_folder(_: &str, _: Option<&str>) -> Option<PathBuf> {
    None
}

fn store(folder: Option<&std::path::Path>) -> Option<PathBuf> {
    folder
        .map(|folder| folder.join("store"))
        .filter(|store| store.join("HEAD").is_file())
}

#[cfg(not(target_arch = "wasm32"))]
fn available(store: Option<&PathBuf>) -> bool {
    store.is_some()
}

#[cfg(target_arch = "wasm32")]
fn available(_: Option<&PathBuf>) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::{Assets, Frame, Tile};

    #[cfg(feature = "dev")]
    #[test]
    fn removing_an_effect_keeps_the_same_named_model_in_the_picture() -> crate::Result {
        let catalog = serde_json::json!([
            {"model":"dust","low":[0,0,0],"high":[1,1,1],"clips":[]},
            {"effect":"dust","spec":thrum_schema::effect::EffectSpec::default()}
        ]);
        let mut assets = Assets::read(&catalog.to_string(), None)?;
        let dust = assets.models[0].id;
        assert!(assets.effects.contains_key(&dust));
        assets.page_effects("{}")?;
        assert!(assets.effects.is_empty());
        assert_eq!(
            assets.picture_names.get(&dust).map(String::as_str),
            Some("dust")
        );
        Ok(())
    }

    #[test]
    fn a_reopened_page_prefers_the_saved_effects_even_when_the_last_one_was_removed()
    -> crate::Result {
        let spec = thrum_schema::effect::EffectSpec::default();
        let initial = serde_json::json!([{"effect":"fog","spec":spec}]).to_string();
        let mut assets = Assets::read(&initial, None)?;
        let fog = super::schema_id("fog", &[]);
        let dust = super::schema_id("dust", &[]);
        assets.page_effects("null")?;
        assert!(assets.effects.contains_key(&fog));
        let next = serde_json::json!({"dust":spec}).to_string();
        assets.page_effects(&next)?;
        assert!(!assets.effects.contains_key(&fog));
        assert!(assets.effects.contains_key(&dust));
        assert!(assets.page_effects(r#"{"dust":1}"#).is_err());
        assert!(assets.effects.contains_key(&dust));
        assets.page_effects("{}")?;
        assert!(assets.effects.is_empty());
        #[cfg(feature = "dev")]
        assert!(!assets.picture_names.contains_key(&dust));
        Ok(())
    }

    #[test]
    fn a_picture_shader_name_in_a_comment_does_not_change_a_surface_file() {
        let game = crate::Game::new("View")
            .scene(|scene: &mut crate::Scene| {
                scene.camera(crate::Camera3d::looking_at([0.0, 5.0, 5.0], [0.0; 3]));
                scene.shader(crate::ShaderAsset::new("coat"));
            })
            .test()
            .unwrap();
        let mut assets = Assets::default();
        assets.shaders.insert("coat".to_owned(), "// fn shade_picture\nfn shade_surface(s: SurfaceSample) -> Surface { return s.surface; }".to_owned());
        let error = assets.verify_shaders(&game).unwrap_err();
        assert!(error.to_string().contains("T0221"), "{error}");
    }
    #[test]
    fn catalog_positions_keep_first_ids_and_follow_compatible_reloads() -> crate::Result {
        let raw = r#"[{"model":"cart","low":[0,0,0],"high":[1,1,1],"clips":[{"name":"Run"},{"name":"Run"}]},
            {"model":"cart","low":[0,0,0],"high":[2,2,2],"clips":[{"name":"Idle"}]},
            {"model":"tree","low":[0,0,0],"high":[3,3,3],"clips":[]}]"#;
        let old = Assets::read(raw, None)?;
        let order = old.models.order().clone();
        let cart = old.models[0].id;
        assert_eq!(order.position(cart), Some(0));
        assert_eq!(order.position(old.models[2].id), Some(2));
        let run = old.models[0].clips[1].id;
        let idle = old.models[1].clips[0].id;
        assert_eq!(order.clip(0, run), Some(0));
        assert_eq!(order.clip(1, idle), Some(0));
        assert_eq!(order.clip(0, idle), None);
        let new = Assets::read(&raw.replace("[1,1,1]", "[7,7,7]"), None)?;
        assert!(old.matches_prepared(&new));
        let changed = Assets::read(&raw.replace("Idle", "Jump"), None)?;
        assert!(!old.matches_prepared(&changed));
        drop(old);
        assert_eq!(new.models[order.position(cart).unwrap()].high, [7.0; 3]);
        Ok(())
    }

    #[test]
    fn compatible_code_reuses_only_matching_prepared_sprite_inputs() {
        let make = || Assets {
            store: Some("store".into()),
            sheets: vec!["sky".into(), "port".into()],
            shaders: [("tint".into(), "sample.color".into())].into(),
            ..Assets::default()
        };
        let mut old = make();
        assert!(old.matches_prepared(&make()));
        let mut next = make();
        next.store = None;
        assert!(!old.matches_prepared(&next));
        let mut next = make();
        next.sheets.reverse();
        assert!(!old.matches_prepared(&next));
        let mut next = make();
        next.shaders.insert("tint".into(), "sample.tint".into());
        assert!(!old.matches_prepared(&next));
        let mut next = make();
        let frame = Frame {
            sheet: 1,
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            metrics_sheet: 1,
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            name: "flag".into(),
            cooked_name: "flag".into(),
        };
        next.frames.insert(1, frame.clone());
        assert!(!old.matches_prepared(&next));
        old.frames.insert(2, frame.clone());
        assert!(old.matches_prepared(&next));
        next.tiles.entry("port".into()).or_default().insert(
            "sea".into(),
            Tile {
                fill: frame,
                top: None,
            },
        );
        assert!(!old.matches_prepared(&next));
    }

    #[test]
    fn a_catalog_with_a_tiled_sheet_sounds_and_music_reads_whole() {
        let raw = r#"[{"cells":{"0":"ship"},"clips":{},"frames":["ship"],"sheet":"ship","tiles":{}},
            {"layers":["calm","boss"],"loop_from":0.0,"music":"music/night"},{"sound":"sounds/hit"}]"#;
        let assets = Assets::read(raw, None).expect("the catalog reads");
        assert_eq!(assets.sheets, ["ship"]);
        assert_eq!(assets.sounds, ["sounds/hit"]);
        assert_eq!(
            assets.tracks,
            [(
                "music/night".to_owned(),
                vec!["calm".to_owned(), "boss".to_owned()]
            )]
        );
    }
}
