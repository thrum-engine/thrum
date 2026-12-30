//! Material rows and packed values submitted for one picture.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use thrum_shader_check::{
    BLOCK, HookValue, MAX_SURFACE_SHADERS, OWN_VALUES, SurfacePicture, SurfaceShader, field_key,
    pack_shader_inputs,
};

/// The surface shader that one thing wears, by its place in the scene's list, and the values it has of its
/// own: the [`field_key`] of a field of one `f32`, or zero for none, and the value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Worn {
    /// Which of [`SurfaceShaders`]' shaders.
    pub shader: usize,
    /// Its own values, over those that every thing with this shader has.
    pub own: [(u32, f32); OWN_VALUES],
    /// It is ground that is laid under the camera again and again: its own places are the world's.
    pub ground: bool,
}

impl Worn {
    /// Whether it has a value of its own.
    #[must_use]
    pub fn has_own(&self) -> bool {
        self.own.iter().any(|(field, _)| *field != 0)
    }
}

/// How a row of the scene's material table is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Part {
    /// By the scene, whole.
    #[default]
    Plain,
    /// Its shader says what the camera sees. Its shadow is the plain shape's.
    Lit,
    /// Its shader says what is there at all, and where.
    Shaped,
}

#[derive(Default)]
struct Held {
    shaders: Vec<SurfaceShader>,
    /// Goes up when a shader is replaced.
    version: u64,
    picture: SurfacePicture,
    /// The values of every thing with each shader, packed as the shader lays them out.
    blocks: Vec<Block>,
    /// What the things of each material row wear.
    rows: Vec<Option<Worn>>,
    /// Goes up when a row is drawn in another part.
    parted: u64,
}

/// The bytes that a shader reads its `Inputs` from.
pub type Block = [u8; BLOCK];

/// The surface shaders of a running 3D scene, and what this picture gives them. Clones share it: a game
/// writes one, the scene and whatever draws in it read the others.
#[derive(Clone, Default)]
pub struct SurfaceShaders(Arc<Mutex<Held>>);

impl std::fmt::Debug for SurfaceShaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.held();
        f.debug_struct("SurfaceShaders")
            .field("shaders", &held.shaders.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for SurfaceShaders {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl SurfaceShaders {
    /// The shaders that things in a scene may wear, in the order that [`Worn::shader`] counts.
    ///
    /// # Panics
    /// More than [`MAX_SURFACE_SHADERS`] of them.
    #[must_use]
    pub fn new(shaders: Vec<SurfaceShader>) -> Self {
        assert!(
            shaders.len() <= MAX_SURFACE_SHADERS,
            "too many surface shaders"
        );
        Self(Arc::new(Mutex::new(Held {
            blocks: vec![[0; BLOCK]; shaders.len()],
            shaders,
            ..Held::default()
        })))
    }

    /// A time-dependent hook needs a new sample even over a still world.
    #[must_use]
    pub(crate) fn keeps_changing(&self) -> bool {
        self.held()
            .shaders
            .iter()
            .any(SurfaceShader::keeps_changing)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give the next picture its clocks.
    pub fn show(&self, picture: SurfacePicture) {
        self.held().picture = picture;
    }

    /// The values that every thing with a shader has, unless it has its own.
    pub fn give(&self, shader: usize, values: &[HookValue<'_>]) {
        let mut held = self.held();
        let held = &mut *held;
        if let (Some(shader), Some(block)) = (held.shaders.get(shader), held.blocks.get_mut(shader))
        {
            pack_shader_inputs(shader.inputs(), values, block);
        }
    }

    /// Say what the things of one row of the scene's material table wear.
    pub fn wear(&self, row: usize, worn: Option<Worn>) {
        let mut held = self.held();
        let held = &mut *held;
        if row >= held.rows.len() {
            if worn.is_none() {
                return;
            }
            held.rows.resize(row + 1, None);
        }
        let before = part(&held.shaders, held.rows[row].as_ref());
        held.rows[row] = worn;
        if part(&held.shaders, worn.as_ref()) != before {
            held.parted += 1;
        }
    }

    /// Draw with these from the next picture on, in the same places. Every one was checked.
    ///
    /// # Panics
    /// Another number of shaders than before.
    pub fn install(&self, shaders: Vec<SurfaceShader>) {
        let mut held = self.held();
        assert_eq!(
            held.shaders.len(),
            shaders.len(),
            "a scene keeps its shaders' places"
        );
        held.shaders = shaders;
        held.version += 1;
        held.parted += 1;
    }

    /// The shaders, and a number that is another when any of them was replaced.
    #[must_use]
    pub fn shaders(&self) -> (u64, Vec<SurfaceShader>) {
        let held = self.held();
        (held.version, held.shaders.clone())
    }

    /// The number of [`Self::shaders`] alone.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.held().version
    }

    /// What the next picture gives them.
    #[must_use]
    pub fn picture(&self) -> SurfacePicture {
        self.held().picture
    }

    /// What the things of a row of the material table wear.
    #[must_use]
    pub fn worn(&self, row: usize) -> Option<Worn> {
        self.held().rows.get(row).copied().flatten()
    }

    /// Extra world space a moving vertex can cover beyond the shape's own box.
    pub(crate) fn reach(&self, row: usize) -> Option<f32> {
        let held = self.held();
        let worn = held.rows.get(row)?.as_ref()?;
        held.shaders.get(worn.shader)?.reach()
    }

    /// The bytes that a thing's shader reads its `Inputs` from.
    #[must_use]
    pub fn block(&self, worn: &Worn) -> Block {
        let held = self.held();
        let mut block = held.blocks.get(worn.shader).copied().unwrap_or([0; BLOCK]);
        let fields = held
            .shaders
            .get(worn.shader)
            .map_or(&[][..], SurfaceShader::inputs);
        for (key, value) in worn.own.iter().filter(|(key, _)| *key != 0) {
            let mut fields = fields.iter().filter(|field| field.components == 1);
            if let Some(field) = fields.find(|field| field_key(&field.name) == *key) {
                let at = field.offset as usize;
                block[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        block
    }

    /// How the rows of the material table are drawn, if any of them is drawn in another way than when
    /// `parted` was the answer's number.
    pub(crate) fn parts(&self, parted: Option<u64>) -> Option<(u64, Vec<Part>)> {
        let held = self.held();
        if parted == Some(held.parted) {
            return None;
        }
        let parts = held
            .rows
            .iter()
            .map(|worn| part(&held.shaders, worn.as_ref()));
        Some((held.parted, parts.collect()))
    }
}

fn part(shaders: &[SurfaceShader], worn: Option<&Worn>) -> Part {
    match worn.and_then(|worn| shaders.get(worn.shader)) {
        None => Part::Plain,
        Some(shader) if shader.casts_its_own() => Part::Shaped,
        Some(_) => Part::Lit,
    }
}
