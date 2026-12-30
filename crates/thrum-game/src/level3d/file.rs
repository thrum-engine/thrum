//! A level that a modelling program saved, as a scene takes it: which layer its models are solid
//! on, which objects are spawned as prefabs, and which are left out.
//!
//! Each scene takes a snapshot of the level from its own game definition.
//! A replacement only changes a live game after the new definition is accepted.

use crate::ids::scenery::{SceneryCatalog, ScenerySource};
use std::sync::Arc;

use thrum_core::profile::Digest;
use thrum_scenery::{Kind, Lamp, Level, LevelModel, Place, Thing, Value, Wish};

use super::{Feel, Solid};
use crate::{
    __derive::{ContentField, WritableComponent},
    Camera3d, Collider3d, Data, Light3d, Mark, Model, ModelAsset, Prefab, Result, SolidLayer,
    Transform3d, Vec3,
    data::{DataWriter, schema_id},
    definition::clip::Name,
    ids::location::Made,
    prefab::{self, FieldTweak, Prepared},
    scenery,
    transform::Rot3,
};

mod bring;
mod check;
mod held;

use check::PREFAB;
use held::Held;

pub(crate) use bring::{FromFile, Known, Standing, Taken, bring_in, stands};

/// A level of the asset catalog, such as `art::VILLAGE` for `assets/village.level.glb`.
///
/// ```
/// use thrum::prelude::*;
/// const VILLAGE: LevelAsset = LevelAsset::new("village");
/// const WALLS: Layer = Layer::new("walls");
/// fn village(scene: &mut Scene) { scene.level(VILLAGE, WALLS); }
/// ```
#[derive(Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::LevelAsset", "level3d::file")]
pub struct LevelAsset {
    pub(crate) name: Name,
}

impl LevelAsset {
    /// Name a level of the asset catalog. The catalog writes this.
    ///
    /// ```
    /// const VILLAGE: thrum::LevelAsset = thrum::LevelAsset::new("village");
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self {
            name: Name {
                id: schema_id(name, &[]),
                label: Some(name),
            },
        }
    }
}

/// A camera that a level file holds, such as `art::village::OVERVIEW`.
///
/// ```
/// use thrum::prelude::*;
/// const OVERVIEW: LevelCamera = LevelCamera::new("village", "Overview");
/// fn village(scene: &mut Scene) { scene.camera(OVERVIEW); }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct LevelCamera {
    source: Option<&'static ScenerySource>,
    level: &'static str,
    name: &'static str,
}

impl LevelCamera {
    /// Bind a camera to the file from which the catalog was generated.
    /// ```
    /// use thrum::{LevelCamera, __derive::{NO_SCENERY,ScenerySource}};
    /// static SOURCE: ScenerySource = ScenerySource::new(|| NO_SCENERY.as_slice().into());
    /// const C: LevelCamera = LevelCamera::__linked(&SOURCE,"m","view");
    /// ```
    #[doc(hidden)]
    pub const fn __linked(
        source: &'static ScenerySource,
        level: &'static str,
        name: &'static str,
    ) -> Self {
        Self {
            level,
            name,
            source: Some(source),
        }
    }

    /// Name a camera of a level file. The catalog writes this.
    ///
    /// ```
    /// const OVERVIEW: thrum::LevelCamera = thrum::LevelCamera::new("village", "Overview");
    /// ```
    pub const fn new(level: &'static str, name: &'static str) -> Self {
        Self {
            level,
            name,
            source: None,
        }
    }

    /// The camera where the file has it, looking where it looks there.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const OVERVIEW: LevelCamera = LevelCamera::new("village", "Overview");
    /// fn wide(scene: &mut Scene) { scene.camera(OVERVIEW.camera().fov(70.0)); }
    /// ```
    pub fn camera(self) -> Camera3d {
        let level = self
            .source
            .and_then(|source| source.level(schema_id(self.level, &[])));
        let found = level.as_ref().and_then(|level| {
            let mut things = level.things.iter();
            things.find_map(|thing| match thing.kind {
                Kind::Camera { tall, near } if plain(&thing.name) == self.name => {
                    Some((thing.place, tall, near))
                }
                _ => None,
            })
        });
        let Some((place, tall, near)) = found else {
            log::warn!(
                "the level {:?} has no camera {:?} now; run thrum check --cook",
                self.level,
                self.name
            );
            return Camera3d::default();
        };
        let pose = posed(place, false);
        let ahead = (pose.position + pose.rotation.forward() * 10).f32();
        Camera3d::looking_at(pose.position.f32(), ahead)
            .fov(tall.to_degrees())
            .near(near.max(0.001))
    }
}

impl From<LevelCamera> for crate::SceneCamera {
    fn from(camera: LevelCamera) -> Self {
        Self::Deep(camera.camera())
    }
}

/// What a scene says of the objects of its level file, each said once for every object whose name
/// fits. `*` stands for any letters, and the number that Blender puts after a copy's name, as in
/// `House.003`, need not be written.
///
/// ```
/// use thrum::prelude::*;
/// const VILLAGE: LevelAsset = LevelAsset::new("village");
/// const WALLS: Layer = Layer::new("walls");
/// const GROUND: Layer = Layer::new("ground");
/// #[derive(Component)] struct Chest { gold: u32 }
/// fn village(scene: &mut Scene, chest: Prefab) {
///     scene
///         .level(VILLAGE, WALLS)
///         .layer("Street*", GROUND)
///         .look_only("Ivy*")
///         .leave_out("Reference*")
///         .spawns("Chest*", chest)
///         .property("gold", |chest: &mut Chest, gold: u32| chest.gold = gold);
/// }
/// ```
pub struct LevelFile<'s> {
    pub(crate) plan: &'s mut Plan,
}

impl LevelFile<'_> {
    fn wish(self, names: &str, wish: Wished) -> Self {
        self.plan.says.wishes.push((names.to_owned(), wish));
        self
    }

    /// Put the objects whose names fit, and what hangs under them, on another layer.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const ICE: Layer = Layer::new("ice");
    /// fn pond(file: LevelFile) { file.layer("Pond*", ICE.friction(0.02)); }
    /// ```
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each saying takes effect even when it ends the chain"
    )]
    pub fn layer(self, names: &str, layer: impl Into<SolidLayer>) -> Self {
        self.wish(names, Wished::Layer(layer.into()))
    }

    /// Draw the objects whose names fit, and what hangs under them, and let everything through them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn overgrown(file: LevelFile) { file.look_only("Ivy*"); }
    /// ```
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each saying takes effect even when it ends the chain"
    )]
    pub fn look_only(self, names: &str) -> Self {
        self.wish(names, Wished::LookOnly)
    }

    /// Leave out the objects whose names fit, and what hangs under them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn clean(file: LevelFile) { file.leave_out("Reference*"); }
    /// ```
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each saying takes effect even when it ends the chain"
    )]
    pub fn leave_out(self, names: &str) -> Self {
        self.wish(names, Wished::LeaveOut)
    }

    /// Spawn this prefab for each object whose name fits, where the object stands and turned as it
    /// is. An object that is a model becomes the entity's [`Model`], if the prefab has none, and a lamp
    /// its [`Light3d`]. What hangs under the object is spawned with it as parts of the entity, each a
    /// [`Part`](crate::Part) by its name. The entity is as solid as all of them look, if the prefab has no
    /// [`Collider3d`]. With a [`Body3d`](crate::Body3d) in the prefab it falls, rolls and stacks.
    ///
    /// An object with a property `prefab` in Blender is spawned as the prefab of that name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn guarded(file: LevelFile, guard: Prefab) { file.spawns("Guard*", guard); }
    /// ```
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each saying takes effect even when it ends the chain"
    )]
    pub fn spawns(self, names: &str, prefab: Prefab) -> Self {
        self.plan.says.spawns.push((names.to_owned(), prefab));
        self
    }

    /// Give a property that objects have in Blender to the entities spawned for them. One without the
    /// property keeps what its prefab says.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Guard { courage: Num }
    /// fn brave(file: LevelFile) {
    ///     file.property("courage", |guard: &mut Guard, courage: Num| guard.courage = courage);
    /// }
    /// ```
    #[expect(
        clippy::return_self_not_must_use,
        reason = "each saying takes effect even when it ends the chain"
    )]
    pub fn property<T: WritableComponent, V: ContentField>(
        self,
        name: &str,
        give: impl Fn(&mut T, V) + Send + Sync + 'static,
    ) -> Self {
        let give = Arc::new(give);
        let prefabs = Arc::clone(&self.plan.says.prefabs);
        self.plan.says.properties.push(Property {
            water: V::declares_water(&mut Vec::new()),
            name: name.to_owned(),
            component: crate::names::registered::<T>(),
            check: |value, names, accepted| read::<V>(value, names, accepted).map(drop),
            held: |prefab| prefab.get::<T>().is_some(),
            tweak: Box::new(move |value| {
                let (give, value, prefabs) =
                    (Arc::clone(&give), value.clone(), Arc::clone(&prefabs));
                Box::new(prefab::tweak(move |own: &mut T| {
                    if let Ok(value) = read::<V>(
                        &value,
                        &prefabs,
                        &mut crate::content::PropertyNames::default(),
                    ) {
                        give(own, value);
                    }
                }))
            }),
        });
        self
    }
}

/// Read a property as the type that takes it. Blender writes a tick box as a number in some
/// versions, and the name of a variant as words.
fn read<V: ContentField>(
    value: &Value,
    prefabs: &prefab::PrefabNames,
    accepted: &mut crate::content::PropertyNames,
) -> Result<V> {
    let mut texts = vec![ron(value)];
    match value {
        Value::Words(words) => texts.push(words.clone()),
        Value::Whole(whole @ 0..=1) => texts.push((*whole == 1).to_string()),
        _ => {}
    }
    let mut read = texts
        .iter()
        .map(|text| crate::content::property::<V>(text, prefabs, accepted));
    let first = read.next().expect("one text at least");
    first.or_else(|error| read.find_map(Result::ok).ok_or(error))
}

/// A property as a record writes it.
fn ron(value: &Value) -> String {
    let joined = |parts: Vec<String>| parts.join(", ");
    match value {
        Value::Bool(is) => is.to_string(),
        Value::Whole(whole) => whole.to_string(),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "Blender holds a property as an f32 and writes the digits of an f64"
        )]
        Value::Number(number) => format!("{:?}", *number as f32),
        Value::Words(words) => format!("{words:?}"),
        Value::List(list) => format!("[{}]", joined(list.iter().map(ron).collect())),
        Value::Group(group) => {
            let fields = group
                .iter()
                .map(|(name, value)| format!("{name}: {}", ron(value)));
            format!("({})", joined(fields.collect()))
        }
    }
}

#[derive(Clone, Copy)]
enum Wished {
    Layer(SolidLayer),
    LookOnly,
    LeaveOut,
}

type Given = Box<dyn FieldTweak + Send + Sync>;

/// A property that a component takes.
struct Property {
    water: bool,
    name: String,
    component: &'static str,
    /// Whether the type that takes it can read a value.
    check: fn(&Value, &prefab::PrefabNames, &mut crate::content::PropertyNames) -> Result,
    /// Whether a prefab has the component.
    held: fn(&Prepared) -> bool,
    tweak: Box<dyn Fn(&Value) -> Given + Send + Sync>,
}

/// What a scene says of its file.
struct Says {
    prefabs: Arc<prefab::PrefabNames>,
    wishes: Vec<(String, Wished)>,
    spawns: Vec<(String, Prefab)>,
    properties: Vec<Property>,
}

/// A scene's level file, with what the scene says of it.
pub(crate) struct Plan {
    pub(crate) level: LevelAsset,
    layer: SolidLayer,
    pub(crate) made: Made,
    says: Says,
    labels: Arc<crate::ids::model::Names>,
    scenery: Arc<SceneryCatalog>,
    print: u64,
}

/// A model, a lamp or an unseen shape of a file, as the level holds it.
struct Part {
    from: FromFile,
    solid: Solid,
    feel: Feel,
}

/// An object that is spawned.
struct Spawned {
    object: u64,
    name: String,
    /// One number for where it stands, and one for everything else.
    place: u64,
    rest: u64,
    pose: Transform3d,
    model: Option<Model>,
    light: Option<Light3d>,
    /// What hangs under it.
    held: Vec<Held>,
    /// The layer that it is solid on, and by what.
    on: Option<SolidLayer>,
    solids: held::Solids,
    /// How solid it is with what hangs under it, for a prefab that says nothing of it.
    collider: Option<Collider3d>,
    prefab: Prefab,
    values: Vec<(String, Value)>,
}

/// Everything a scene takes from its file.
#[derive(Default)]
pub(crate) struct Objects {
    /// One number for all of it.
    print: u64,
    parts: Vec<Part>,
    spawned: Vec<Spawned>,
    marks: Vec<(Mark, Transform3d)>,
}

impl Plan {
    pub(crate) fn new(level: LevelAsset, layer: SolidLayer, made: Made) -> Self {
        Self {
            level,
            layer,
            made,
            says: Says {
                prefabs: Arc::new(prefab::PrefabNames::linked()),
                wishes: Vec::new(),
                spawns: Vec::new(),
                properties: Vec::new(),
            },
            labels: Arc::default(),
            scenery: Arc::default(),
            print: 0,
        }
    }

    pub(crate) fn bind(
        &mut self,
        labels: &Arc<crate::ids::model::Names>,
        scenery: &Arc<SceneryCatalog>,
    ) {
        self.labels = Arc::clone(labels);
        self.scenery = Arc::clone(scenery);
        self.print = self.objects().print;
    }

    fn says(&self) -> &Says {
        &self.says
    }

    fn file(&self) -> Option<Arc<Level>> {
        self.scenery.level(self.level.name.id)
    }

    fn objects(&self) -> Objects {
        let level = self.file().unwrap_or_default();
        self.sorted(&self.says, &level)
    }

    fn sorted(&self, says: &Says, level: &Level) -> Objects {
        says.sorted(
            BoundLevel {
                level,
                scenery: &self.scenery,
                labels: &self.labels,
            },
            self.layer,
        )
    }

    fn print(&self) -> u64 {
        self.print
    }

    pub(crate) fn declares_water(&self) -> bool {
        self.says().properties.iter().any(|property| property.water)
    }

    /// How many pieces a scene keeps room for: those the file has, and more, so that few saves of it
    /// need a scene made anew.
    pub(crate) fn places(&self) -> usize {
        let level = self.file().unwrap_or_default();
        let pieces = |thing: &&Thing| !matches!(thing.kind, Kind::Mark | Kind::Camera { .. });
        let count = level.things.iter().filter(pieces).count() + 1;
        (count + count / 4 + 32).next_multiple_of(64)
    }

    /// The models that a picture of the level needs.
    pub(crate) fn models(&self) -> Vec<ModelAsset> {
        let level = self.file();
        let level = level.iter().flat_map(|level| &level.models);
        level
            .filter(|model| model.drawn)
            .map(|model| asset(model, &self.scenery))
            .collect()
    }
}

#[derive(Clone, Copy)]
struct BoundLevel<'a> {
    level: &'a Level,
    scenery: &'a SceneryCatalog,
    labels: &'a crate::ids::model::Names,
}

impl std::ops::Deref for BoundLevel<'_> {
    type Target = Level;
    fn deref(&self) -> &Level {
        self.level
    }
}

impl Says {
    /// The last wish for an object, or for what it hangs under.
    fn wish(&self, thing: &Thing) -> Option<Wished> {
        let fitting = |(names, _): &&(String, Wished)| {
            let own = std::iter::once(&thing.name).chain(&thing.under);
            own.into_iter().any(|name| fits(names, name))
        };
        let wish = self.wishes.iter().rev().find(fitting);
        wish.map(|&(_, wish)| wish)
    }

    /// What an object is spawned as. Its own property comes before the scene's names.
    fn prefab(&self, thing: &Thing) -> std::result::Result<Option<Prefab>, String> {
        let own = thing.values.iter().find(|(name, _)| name == PREFAB);
        if let Some((_, value)) = own {
            let Value::Words(name) = value else {
                return Err(format!(
                    "its property prefab is {}, and no name",
                    ron(value)
                ));
            };
            return Prefab::<()>::content_name(&self.prefabs, name).map(Some);
        }
        let mut spawns = self.spawns.iter().rev();
        let found = spawns.find(|(names, _)| fits(names, &thing.name));
        Ok(found.map(|&(_, prefab)| prefab))
    }

    /// Work out what each object of a file is to the scene.
    fn sorted(&self, level: BoundLevel<'_>, layer: SolidLayer) -> Objects {
        let mut objects = Objects::default();
        let mut whole = Digest::default();
        let mut names = std::collections::HashMap::<&str, u64>::new();
        let mut families = held::Families::default();
        for thing in &level.things {
            let count = names.entry(&thing.name).or_default();
            let object = print(|digest| {
                digest.bytes(level.name.as_bytes());
                digest.bytes(b"/");
                digest.bytes(thing.name.as_bytes());
                digest.bytes(&count.to_le_bytes());
            });
            *count += 1;
            let wish = self.wish(thing);
            if matches!(wish, Some(Wished::LeaveOut)) {
                continue;
            }
            let on = match wish {
                Some(Wished::Layer(layer)) => Some(layer),
                Some(Wished::LookOnly) => None,
                _ => Some(layer),
            };
            // A property that names no prefab is refused before the scene is entered.
            let with_it = if let Ok(Some(prefab)) = self.prefab(thing) {
                families.is_spawned(thing, objects.spawned.len());
                let own = spawned(thing, level, object, prefab, &self.properties);
                objects.spawned.push(Spawned { on, ..own });
                objects.spawned.last_mut()
            } else if let Some(way) = families.above(thing) {
                // It goes where the object above it goes. A shape that is only solid is that one's.
                let own = &mut objects.spawned[way.root];
                let unseen = matches!(
                    &thing.kind,
                    Kind::Model {
                        solid: Wish::Unseen,
                        ..
                    }
                );
                if !unseen && !matches!(thing.kind, Kind::Camera { .. }) {
                    families.hang(thing, level, way, (own.pose, &mut own.held));
                }
                Some(own)
            } else {
                None
            };
            if let Some(own) = with_it {
                if on.is_some() {
                    own.solids.take(thing, level, own.pose);
                }
                if !matches!(thing.kind, Kind::Mark) {
                    continue;
                }
            }
            let solid = match &thing.kind {
                Kind::Mark => {
                    let mark = plain(&thing.name);
                    let named = level
                        .labels
                        .of(schema_id(mark, &[]))
                        .map_or_else(|| Mark::from_name(mark), Mark::new);
                    let pose = posed(thing.place, true);
                    whole.bytes(&print_of(&(named, pose)).to_le_bytes());
                    objects.marks.push((named, pose));
                    continue;
                }
                Kind::Camera { .. } => continue,
                Kind::Lamp(lamp) => Solid::Lamp(light(lamp), posed(thing.place, true)),
                Kind::Model { model, solid } => {
                    let Some(own) = level.models.get(*model as usize) else {
                        continue;
                    };
                    let mut model = stretched(asset(own, level.scenery), thing.place);
                    let mut on = on.map(|on| on.layer);
                    match solid {
                        Wish::AsItLooks => {}
                        Wish::Box => model = model.as_box(),
                        Wish::Nothing => on = None,
                        Wish::Unseen => model.stance.unseen = true,
                    }
                    if on.is_none() && model.stance.unseen {
                        continue;
                    }
                    Solid::Model(model, posed(thing.place, false), on)
                }
            };
            let feel = on.map(|on| on.feel).filter(|_| solid.layer().is_some());
            let feel = feel.unwrap_or_default();
            let print = print(|digest| {
                solid.write(&mut DataWriter::new(digest));
                feel.write(&mut DataWriter::new(digest));
            });
            whole.bytes(&object.to_le_bytes());
            whole.bytes(&print.to_le_bytes());
            objects.parts.push(Part {
                from: FromFile { object, print },
                solid,
                feel,
            });
        }
        for own in &mut objects.spawned {
            own.stand();
            for number in [own.object, own.place, own.rest] {
                whole.bytes(&number.to_le_bytes());
            }
        }
        objects.print = whole.finish();
        objects
    }
}

impl Spawned {
    /// Make it as solid as it is with everything under it, on its layer.
    fn stand(&mut self) {
        let collider = self.solids.collider().zip(self.on);
        self.collider = collider.map(|(collider, on)| collider.on(on.layer));
        self.rest ^= held::number(&self.held, self.collider.as_ref()).rotate_left(1);
    }
}

fn spawned(
    thing: &Thing,
    level: BoundLevel<'_>,
    object: u64,
    prefab: Prefab,
    properties: &[Property],
) -> Spawned {
    let (model, pose) = held::looks(thing, level);
    let light = match &thing.kind {
        Kind::Lamp(lamp) => Some(light(lamp)),
        _ => None,
    };
    let taken = |name: &String| properties.iter().any(|taker| taker.name == *name);
    let values: Vec<_> = thing
        .values
        .iter()
        .filter(|(name, _)| taken(name))
        .cloned()
        .collect();
    let rest = print(|digest| {
        digest.bytes(&prefab.kept_key().to_le_bytes());
        if let Some(model) = &model {
            model.write(&mut DataWriter::new(digest));
        }
        if let Some(light) = &light {
            light.write(&mut DataWriter::new(digest));
        }
        for (name, value) in &values {
            digest.bytes(name.as_bytes());
            digest.bytes(ron(value).as_bytes());
        }
    });
    Spawned {
        object,
        name: thing.name.clone(),
        place: print_of(&pose),
        rest,
        pose,
        model,
        light,
        held: Vec::new(),
        on: None,
        solids: held::Solids::default(),
        collider: None,
        prefab,
        values,
    }
}

fn print(write: impl FnOnce(&mut Digest<'_>)) -> u64 {
    let mut digest = Digest::default();
    write(&mut digest);
    digest.finish()
}

fn print_of(value: &impl Data) -> u64 {
    print(|digest| value.write(&mut DataWriter::new(digest)))
}

/// An object's name without the number that Blender gives a copy.
fn plain(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((own, number))
            if !own.is_empty()
                && number.len() >= 3
                && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            own
        }
        _ => name,
    }
}

/// Whether an object's name, or that name without its number, fits a pattern.
fn fits(pattern: &str, name: &str) -> bool {
    fn all(pattern: &[u8], name: &[u8]) -> bool {
        match (pattern.split_first(), name.split_first()) {
            (None, None) => true,
            (Some((b'*', rest)), _) => {
                all(rest, name)
                    || name
                        .split_first()
                        .is_some_and(|(_, name)| all(pattern, name))
            }
            (Some((own, pattern)), Some((letter, name))) => own == letter && all(pattern, name),
            _ => false,
        }
    }
    [name, plain(name)]
        .iter()
        .any(|name| all(pattern.as_bytes(), name.as_bytes()))
}

fn alike(place: Place) -> bool {
    let [x, y, z] = place.size;
    (x - y).abs() < 1e-4 && (y - z).abs() < 1e-4
}

/// The place of a copy as its model is stretched for it: one that is larger on every side alike is as
/// large as its model, on an entity that is larger.
fn unstretched(place: Place) -> Place {
    if alike(place) {
        let size = [1.0; 3];
        Place { size, ..place }
    } else {
        place
    }
}

/// Where an object stands, and as large as it is if `scaled` and it is so on every side alike.
fn posed(place: Place, scaled: bool) -> Transform3d {
    let [x, y, z, w] = place.turn;
    let pose = Transform3d::from(scenery::place(place.at)).rotated(Rot3::from_quaternion(
        scenery::place([x, y, z]),
        crate::num(w),
    ));
    if scaled && alike(place) {
        pose.scaled(place.size[0])
    } else {
        pose
    }
}

fn asset(model: &LevelModel, scenery: &SceneryCatalog) -> ModelAsset {
    let id = schema_id(&model.name, &[]);
    ModelAsset::file_model(
        id,
        scenery,
        scenery::place(model.low),
        scenery::place(model.high),
    )
}

/// A model as large as a copy of it is.
fn stretched(asset: ModelAsset, place: Place) -> Model {
    let mut model = Model::new(asset);
    let by = scenery::place(place.size);
    let own = model.size;
    model.size = Vec3 {
        x: own.x * by.x,
        y: own.y * by.y,
        z: own.z * by.z,
    };
    model
}

/// A lamp as strong as its file has it, and lighting as far as it is seen to.
fn light(lamp: &Lamp) -> Light3d {
    /// What a lamp without a range still gives where it ends, in lux. Less is not seen by day or
    /// under another lamp.
    const LEAST: f32 = 0.2;
    let reach = lamp.reach.unwrap_or_else(|| (lamp.candela / LEAST).sqrt());
    Light3d::from_file(
        {
            let [r, g, b] = lamp.color;
            crate::Color::rgb(r, g, b)
        },
        lamp.candela,
        reach.clamp(0.5, 100.0),
        lamp.cone,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layer, library, prefab::Declaration};

    #[cfg(feature = "dev")]
    #[test]
    fn only_a_valid_property_names_the_layer_in_its_level() {
        let prefabs = prefab::PrefabNames::default();
        let mut names = crate::content::PropertyNames::default();
        let name = "boulders by the waterfall";
        let layer = Layer::new(name);
        let invalid = Value::Words(format!(r#"("{name}",false)"#));
        assert!(read::<(Layer, u32)>(&invalid, &prefabs, &mut names).is_err());
        assert!(layer.word(&names.layers).starts_with("unnamed "));
        let valid = Value::Words(format!(r#"("{name}",42)"#));
        let pair = read::<(Layer, u32)>(&valid, &prefabs, &mut names).unwrap();
        assert_eq!(pair.0, layer);
        assert_eq!(pair.0.word(&names.layers), name);
    }

    fn mark(name: &str, values: &[(&str, &str)]) -> Thing {
        let values = values.iter();
        let words =
            |(name, value): &(&str, &str)| ((*name).to_owned(), Value::Words((*value).to_owned()));
        Thing {
            name: name.to_owned(),
            under: Vec::new(),
            place: Place::default(),
            kind: Kind::Mark,
            values: values.map(words).collect(),
        }
    }

    /// A game that is read again while it runs is a library of its own, and is started and stepped by
    /// a host that is none.
    #[test]
    fn a_prefab_that_the_file_names_is_the_one_of_the_scene_s_own_code() {
        static OWL: Declaration =
            Declaration::new("owl", module_path!(), "OWL", Prefab::<()>::__requirement());
        let set = library::begin_load();
        OWL.__register();
        library::end_load(set);
        let plan = library::with_set(set, || {
            Plan::new(
                LevelAsset::new("file-tests"),
                Layer::new("walls").into(),
                Made::here(),
            )
        });
        let level = Level {
            name: "file-tests".to_owned(),
            things: vec![mark("Perch", &[("prefab", "owl")])],
            ..Level::default()
        };
        let objects = plan.sorted(plan.says(), &level);
        assert_eq!(objects.spawned.len(), 1);
        assert_eq!(objects.marks.len(), 1);
    }

    #[test]
    fn a_name_is_said_once_for_every_copy() {
        for (pattern, name) in [
            ("House*", "House.003"),
            ("House", "House.003"),
            ("House.003", "House.003"),
            ("*post", "Lamppost.012"),
            ("L*post", "Lamppost"),
            ("*", "Anything"),
        ] {
            assert!(fits(pattern, name), "{pattern} fits {name}");
        }
        for (pattern, name) in [
            ("House", "Houseboat"),
            ("House.003", "House.004"),
            ("", "House"),
        ] {
            assert!(!fits(pattern, name), "{pattern} fits no {name}");
        }
    }
}
