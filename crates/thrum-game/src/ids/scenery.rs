//! Immutable collision declarations. A generated constant and a compiled game
//! can share the same model tree, even when called on different threads. The
//! only memoized values are pure functions of one immutable input.
use super::schema_id;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};
use thrum_core::profile::{Digest, Number};
use thrum_scenery::{Level, Scenery, Solids};
use thrum_sim3d::{ConvexHull, Hulls, MeshShape, MeshSource, Vector3};

fn point([x, y, z]: [f32; 3]) -> Vector3 {
    Vector3::new(Number::literal(x), Number::literal(y), Number::literal(z))
}

/// The file carried by one generated module.
/// ```
/// use thrum::__derive::{NO_SCENERY,ScenerySource};
/// static SOURCE: ScenerySource = ScenerySource::new(|| NO_SCENERY.as_slice().into());
/// ```
#[doc(hidden)]
pub struct ScenerySource {
    bytes: FileBytes,
    prepared: OnceLock<Result<File, String>>,
}

enum FileBytes {
    Linked(fn() -> Cow<'static, [u8]>),
    Written(Vec<u8>),
}

impl std::fmt::Debug for ScenerySource {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("art.world")
    }
}

struct File {
    print: u64,
    solids: BTreeMap<u128, Solid>,
    levels: BTreeMap<u128, Arc<Level>>,
}

impl ScenerySource {
    /// Declare a file without decoding it during library loading.
    /// ```
    /// use thrum::__derive::{NO_SCENERY,ScenerySource};
    /// static SOURCE: ScenerySource = ScenerySource::new(|| NO_SCENERY.as_slice().into());
    /// ```
    pub const fn new(bytes: fn() -> Cow<'static, [u8]>) -> Self {
        Self {
            bytes: FileBytes::Linked(bytes),
            prepared: OnceLock::new(),
        }
    }

    /// Declare an in-memory file for a constructed game.
    /// ```
    /// use thrum::__derive::{NO_SCENERY,ScenerySource};
    /// let _file = ScenerySource::written(NO_SCENERY.to_vec());
    /// ```
    pub fn written(bytes: Vec<u8>) -> Self {
        Self {
            bytes: FileBytes::Written(bytes),
            prepared: OnceLock::new(),
        }
    }

    fn file(&self) -> Result<&File, String> {
        self.prepared
            .get_or_init(|| {
                let bytes = match &self.bytes {
                    FileBytes::Linked(read) => read(),
                    FileBytes::Written(bytes) => Cow::Borrowed(bytes.as_slice()),
                };
                let Scenery { models, levels } =
                    Scenery::from_bytes(&bytes).map_err(|why| why.to_string())?;
                let solids = models
                    .into_iter()
                    .map(|model| (schema_id(&model.model, &[]), Solid::new(model)))
                    .collect();
                let levels = levels
                    .into_iter()
                    .map(|level| (schema_id(&level.name, &[]), Arc::new(level)))
                    .collect();
                Ok(File {
                    print: print(&bytes),
                    solids,
                    levels,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn solid(&self, id: u128) -> Option<&Solid> {
        self.file().ok()?.solids.get(&id)
    }

    pub(crate) fn level(&self, id: u128) -> Option<&Level> {
        self.file().ok()?.levels.get(&id).map(Arc::as_ref)
    }
}

fn print(bytes: &[u8]) -> u64 {
    let mut digest = Digest::default();
    digest.bytes(bytes);
    digest.finish()
}

/// A definition's own level contents and the exact libraries that supplied
/// each model. Static references point only into those libraries' data.
#[derive(Default)]
pub(crate) struct SceneryCatalog {
    sources: BTreeMap<u128, &'static ScenerySource>,
    levels: BTreeMap<u128, Arc<Level>>,
    fingerprint: Option<u64>,
    hulls: OnceLock<Arc<Hulls>>,
}

impl SceneryCatalog {
    pub(crate) fn compile(
        files: Vec<&'static ScenerySource>,
        saved: Option<&[u8]>,
    ) -> Result<Self, String> {
        let mut catalog = Self::default();
        for source in files {
            let file = source.file()?;
            catalog
                .sources
                .extend(file.solids.keys().map(|id| (*id, source)));
            catalog.levels.extend(
                file.levels
                    .iter()
                    .map(|(id, level)| (*id, Arc::clone(level))),
            );
            catalog.include(file.print);
        }
        // A live edit of the placement file belongs solely to this candidate.
        if let Some(bytes) = saved
            && catalog.fingerprint != Some(print(bytes))
        {
            let Scenery { models, levels } =
                Scenery::from_bytes(bytes).map_err(|why| why.to_string())?;
            for model in models {
                let id = schema_id(&model.model, &[]);
                if !catalog
                    .source(id)
                    .and_then(|source| source.solid(id))
                    .is_some_and(|solid| solid.from.same_shape(&model))
                {
                    return Err(format!(
                        "the shape of {} changed since its library was built",
                        model.model
                    ));
                }
            }
            catalog.levels = levels
                .into_iter()
                .map(|level| (schema_id(&level.name, &[]), Arc::new(level)))
                .collect();
            catalog.fingerprint = Some(print(bytes));
        }
        Ok(catalog)
    }

    fn include(&mut self, next: u64) {
        self.fingerprint = Some(self.fingerprint.map_or(next, |old| {
            let mut digest = Digest::default();
            digest.bytes(&old.to_le_bytes());
            digest.bytes(&next.to_le_bytes());
            digest.finish()
        }));
    }

    pub(crate) fn level(&self, id: u128) -> Option<Arc<Level>> {
        self.levels.get(&id).cloned()
    }
    pub(crate) fn source(&self, id: u128) -> Option<&'static ScenerySource> {
        self.sources.get(&id).copied()
    }
    pub(crate) fn hulls(&self) -> &Arc<Hulls> {
        self.hulls.get_or_init(|| {
            let solids = self
                .sources
                .iter()
                .filter_map(|(id, source)| source.solid(*id));
            Arc::new(
                solids
                    .flat_map(|solid| solid.hulls().iter().copied())
                    .collect(),
            )
        })
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn print(&self) -> Option<u64> {
        self.fingerprint
    }
}
/// How solid one model is.
pub(crate) struct Solid {
    pub(crate) from: Solids,
    surface: OnceLock<Option<Arc<MeshShape>>>,
    hulls: OnceLock<Vec<&'static ConvexHull>>,
}

impl Solid {
    fn new(from: Solids) -> Self {
        Self {
            from,
            surface: OnceLock::new(),
            hulls: OnceLock::new(),
        }
    }

    #[cfg(thrum_play)]
    fn is_ready(&self) -> bool {
        self.surface.get().is_some() && self.hulls.get().is_some()
    }

    /// The hulls of a copy that moves. None for a model of which nothing is solid.
    pub(crate) fn hulls(&self) -> &[&'static ConvexHull] {
        let build = || {
            let mut hulls = Hulls::default();
            self.from
                .hulls
                .iter()
                .filter_map(|hull| {
                    let corners: Vec<_> = hull.corners.iter().copied().map(point).collect();
                    hulls.keep(&corners, &hull.faces).ok()
                })
                .collect()
        };
        self.hulls.get_or_init(build)
    }

    /// The surface that a copy standing still takes, or none for a model of which nothing is solid.
    pub(crate) fn surface(&self) -> Option<&Arc<MeshShape>> {
        let build = || {
            let surface = self.from.surface.as_ref()?;
            let corners = surface.corners.iter().map(|&corner| point(corner));
            let source = MeshSource::new(corners.collect(), surface.triangles.clone());
            match source {
                Ok(source) => Some(Arc::new(MeshShape::new(source))),
                Err(error) => {
                    log::warn!("the solid shape of {}: {error}", self.from.model);
                    None
                }
            }
        };
        self.surface.get_or_init(build).as_ref()
    }
}

/// Work out the shapes of these models before a scene stands on them: what was read of a file is
/// corners and faces, and what a step searches is a tree over them. Where there are threads one does it
/// all. A page has none for this and takes one model with each picture, so it keeps `left` for the next.
#[cfg(thrum_play)]
impl SceneryCatalog {
    pub(crate) fn make_ready(&self, left: &mut Vec<u128>) {
        #[cfg(target_arch = "wasm32")]
        let now = left.pop().into_iter();
        #[cfg(not(target_arch = "wasm32"))]
        let now = left.drain(..);
        let solids: Vec<_> = now
            .filter_map(|id| self.source(id)?.solid(id))
            .filter(|solid| !solid.is_ready())
            .collect();
        if solids.is_empty() {
            return;
        }
        let make = move || {
            for solid in solids {
                solid.surface();
                solid.hulls();
            }
        };
        #[cfg(target_arch = "wasm32")]
        make();
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(error) = std::thread::Builder::new()
            .name("thrum solids".to_owned())
            .spawn(make)
        {
            log::warn!("the solid shapes are made as they are needed: {error}");
        }
    }
}
