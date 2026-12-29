#[cfg(not(thrum_flat))]
use crate::Car;
use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;

use crate::{
    ClipAsset, Error, Model, ModelAsset, ModelClip, Result, Sprite, SpriteAsset,
    data::{Stored, schema_id},
    frame::model::Solid,
    prefab::Prepared,
    rule::access::Column,
};

use super::{RulesModule, TestGame};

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
    pub(super) effects: BTreeMap<u128, crate::frame::particle::EffectSpec>,
    pub(super) sheets: Vec<String>,
    pub(super) frames: BTreeMap<u128, Frame>,
    pub(super) clips: BTreeMap<u128, Clip>,
    pub(super) tiles: BTreeMap<String, BTreeMap<String, Tile>>,
    pub(super) store: Option<PathBuf>,
    /// CPU products survive renderer and view replacements.
    #[cfg(not(thrum_flat))]
    pub(super) cache: std::sync::Arc<thrum_animation::AssetCache>,
    /// The catalog's models, in the order the renderer is given them.
    pub(super) models: Vec<CatalogModel>,
    /// The catalog's cooked sounds, by name.
    pub(crate) sounds: Vec<String>,
    /// The catalog's tracks, each with the layer names its `Music(..)` file lists.
    pub(crate) tracks: Vec<(String, Vec<String>)>,
    /// Who the shell's launch options let hear the mix.
    #[cfg(all(
        feature = "sound",
        thrum_play,
        any(target_os = "macos", target_os = "ios")
    ))]
    pub(crate) hearer: crate::sound::output::Hearer,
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
            && self.models.iter().zip(&next.models).all(|(old, new)| {
                let ids = |clip: &CatalogClip| clip.id;
                old.id == new.id
                    && old.cloths == new.cloths
                    && old.clips.iter().map(ids).eq(new.clips.iter().map(ids))
            })
            && self.frames.is_empty() == next.frames.is_empty()
            && has_tiles(self) == has_tiles(next)
    }

    pub(super) fn load(module: RulesModule) -> Result<Self> {
        let folder = build_folder(module.package(), module.store());
        let store = store(folder.as_deref());
        let local =
            folder.and_then(|folder| std::fs::read_to_string(folder.join("catalog.json")).ok());
        let Some(raw) = module.assets().or(local.as_deref()) else {
            return Ok(Self::default());
        };
        let catalog = Self::read(raw, store)?;
        #[cfg(all(thrum_play, feature = "dev", target_arch = "wasm32"))]
        if let Some(hooks) = super::play::web::dev_string("thrumShaders") {
            let mut catalog = catalog;
            catalog.shaders = serde_json::from_str(&hooks)
                .map_err(|why| Error::invalid("development shaders", why.to_string()))?;
            return Ok(catalog);
        }
        Ok(catalog)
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
        for record in records {
            let description = match record {
                Record::Sheet(description) => description,
                Record::Shader(ShaderRecord { shader, wgsl }) => {
                    assets.shaders.insert(shader, wgsl);
                    continue;
                }
                Record::Effect(EffectRecord { effect, spec }) => {
                    let id = schema_id(&effect, &[]);
                    #[cfg(feature = "dev")]
                    std::sync::Arc::make_mut(&mut assets.picture_names).insert(id, effect);
                    assets.effects.insert(id, spec);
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
                    assets.models.push(read);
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
                let cooked_name = if grouped {
                    format!("{sheet}/{name}")
                } else {
                    name.clone()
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
        Ok(assets)
    }

    /// Whether pictures wait for the store: it has sheets or models, and not only sounds.
    #[cfg(thrum_play)]
    pub(super) fn has_pictures(&self) -> bool {
        !(self.sheets.is_empty() && self.models.is_empty())
    }

    /// Keep the shaders that a scene names, and every surface shader of a 3D game, which its materials name.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn keep_shaders(&mut self, game: &TestGame) {
        use thrum_shader_check::Function;
        let deep = game.is_3d();
        self.shaders.retain(|name, text| {
            let mut scenes = game.definition.views.iter().filter_map(|view| view.shader);
            deep && Function::of(text) == Some(Function::Surface)
                || scenes.any(|asset| asset.0 == name)
        });
    }

    pub(super) fn verify_shaders(&self, game: &TestGame) -> Result {
        for view in &game.definition.views {
            let Some(shader) = view.shader else { continue };
            let file = || format!("assets/{}.wgsl", shader.0);
            let Some(text) = self.shaders.get(shader.0) else {
                return Err(Error::refused(
                    "T0617",
                    file(),
                    "the scene's shader is missing from the asset catalog",
                    "Restore the WGSL asset or change Scene::shader and run thrum run.",
                ));
            };
            let (function, kind) = if game.is_3d() {
                ("shade_picture", "3D")
            } else {
                ("shade_sprite", "2D")
            };
            let found = thrum_shader_check::Function::of(text)
                .map(thrum_shader_check::Function::name)
                == Some(function);
            if !found {
                return Err(Error::refused(
                    "T0221",
                    file(),
                    format!(
                        "scene.shader(..) of a {kind} scene names a file with no fn {function}"
                    ),
                    "Name a file that has it. The things in a 3D scene wear a shade_surface file with Material::shaded(..).",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn verify(&self, game: &TestGame) -> Result {
        self.verify_shaders(game)?;
        for view in &game.definition.views {
            for model in &view.models {
                self.model(&Model::new(*model), &format!("scene {}", view.label))?;
            }
        }
        for prefab in game.definition.program.prefabs.prepared() {
            self.prefab(prefab)?;
        }
        if let Some(page) = game.session.world.runtime.latest() {
            let mut result = Ok(());
            page.visit(|handle, identity| {
                if result.is_ok()
                    && let Some(sprite) = page.component::<Stored<Sprite>>(handle)
                {
                    result = self.sprite(&sprite.0, &format!("entity {}", identity.0));
                }
                if result.is_ok()
                    && let Some(model) = page.component::<Stored<Model>>(handle)
                {
                    result = self.model(&model.0, &format!("entity {}", identity.0));
                }
                #[cfg(not(thrum_flat))]
                if result.is_ok()
                    && let Some(wheel) = page
                        .component::<Stored<Car>>(handle)
                        .and_then(|car| car.0.wheel_model())
                {
                    result = self.model(&wheel, &format!("the wheels of entity {}", identity.0));
                }
            });
            result?;
        }
        #[cfg(not(thrum_flat))]
        for (_, drawn) in game
            .session
            .world
            .authority
            .state
            .environment
            .level3d
            .drawn()
        {
            #[cfg(not(thrum_flat))]
            if let crate::level3d::Drawn::Model(model, _) = drawn {
                self.model(model, "the level")?;
            }
        }
        #[cfg(not(thrum_flat))]
        for (_, wood) in game
            .session
            .world
            .authority
            .state
            .environment
            .level3d
            .woods()
        {
            self.model(wood.model(), "the level")?;
        }
        let cooked = !self.sheets.is_empty() || !self.models.is_empty();
        if cooked && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.verify_music()?;
        Ok(())
    }

    /// A store cooked with other layers than the game was built with would route a layer's
    /// volume to the wrong recording, so the game does not start.
    #[cfg(not(target_arch = "wasm32"))]
    fn verify_music(&self) -> Result {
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
                .and_then(|head| self.cache.publication(head).manifest(&store).ok())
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
            if !crate::sound::layers_agree(layers, &cooked) {
                return Err(other_layers(track, layers, &cooked));
            }
        }
        Ok(())
    }

    fn prefab(&self, prefab: &Prepared) -> Result {
        if let Some(sprite) = prefab
            .field(Column::of::<Sprite>())
            .and_then(|field| field.read().downcast_ref::<Sprite>())
        {
            self.sprite(sprite, &format!("prefab {}", prefab.name()))?;
        }
        if let Some(model) = prefab
            .field(Column::of::<Model>())
            .and_then(|field| field.read().downcast_ref::<Model>())
        {
            self.model(model, &format!("prefab {}", prefab.name()))?;
        }
        #[cfg(not(thrum_flat))]
        if let Some(wheel) = wheel_of(prefab) {
            self.model(&wheel, &format!("the wheels of prefab {}", prefab.name()))?;
        }
        Ok(())
    }

    fn model(&self, model: &Model, owner: &str) -> Result {
        let Solid::Asset(asset) = model.solid else {
            return Ok(());
        };
        if self.models.is_empty() && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        let file = self
            .models
            .iter()
            .find(|model| model.id == asset.name.id())
            .ok_or_else(|| missing_model(owner, asset))?;
        if let Some(clip) = model.played.map(|played| played.clip())
            && !file.clips.iter().any(|own| own.id == clip.clip.id)
        {
            return Err(missing_model_clip(owner, asset, clip));
        }
        Ok(())
    }

    fn sprite(&self, sprite: &Sprite, owner: &str) -> Result {
        if self.sheets.is_empty() && !available(self.store.as_ref()) {
            return Err(missing_store());
        }
        if !self.frames.contains_key(&sprite.asset.id) {
            return Err(missing(owner, sprite.asset));
        }
        if let Some(clip) = sprite.clip
            && !self.clips.contains_key(&clip.id)
        {
            return Err(missing_clip(owner, clip));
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

/// The model that a prefab's car draws its wheels as.
#[cfg(not(thrum_flat))]
pub(crate) fn wheel_of(prefab: &Prepared) -> Option<Model> {
    let car = prefab.field(Column::of::<Car>())?;
    car.read().downcast_ref::<Car>()?.wheel_model()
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
    Assets::read(catalog, Some(store.to_path_buf()))?.verify_music()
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
