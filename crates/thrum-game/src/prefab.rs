mod access;
mod patch;
pub(crate) mod staging;

#[cfg(test)]
mod defaults;

use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    marker::PhantomData,
    sync::{Arc, Mutex},
};

use thrum_core::{
    profile::StateEncode,
    sim::{EntityWriter, RegisteredWorldError},
};

use crate::{
    Angle, Component, Data, Entity, Error, Num, Result, Transform2d, Transform3d, Vec2, Vec3,
    content::Catalog as ContentCatalog,
    data::value::Value,
    data::{DataReader, DataWriter, InvalidData, Stored, WritableComponent, schema_id},
    definition::column::{Column, add},
};

/// A tuple of components with which to spawn an entity.
/// ```
/// use thrum::{Component, Entities, Spawn};
/// #[derive(Component)] struct Health(u32);
/// fn actor() -> impl Spawn { (Health(3),) }
/// fn start(mut entities: Entities) { entities.spawn(actor()); }
/// ```
#[expect(private_bounds, reason = "spawn bundles are implemented by the SDK")]
pub trait Spawn: SpawnValue + Sized + 'static {}

pub(crate) trait SpawnValue: Send + Sync {
    /// Export checks a spawn's type before there is an entity to inspect.
    fn needs_spatial_set() -> bool
    where
        Self: Sized,
    {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn fill(&self, writer: &mut EntityWriter<'_>)
    -> core::result::Result<(), RegisteredWorldError>;
    fn columns(&self, expect: &mut dyn FnMut(Column));
    fn fields(&self, add: &mut dyn FnMut(&dyn Field));
    fn patch(&self, _: &mut dyn SpawnPatches) -> Result {
        Ok(())
    }
    fn children(&self, _: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        Ok(())
    }
    fn prefab(&self) -> Option<&SpawnSpec> {
        None
    }
    /// The name that it has under what it is spawned under.
    fn part(&self) -> Option<crate::Part> {
        None
    }
}

impl Spawn for () {}
impl SpawnValue for () {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn fill(&self, _: &mut EntityWriter<'_>) -> core::result::Result<(), RegisteredWorldError> {
        Ok(())
    }
    fn columns(&self, _: &mut dyn FnMut(Column)) {}
    fn fields(&self, _: &mut dyn FnMut(&dyn Field)) {}
}

macro_rules! bundle {
    ($(($($ty:ident $index:tt),+)),+ $(,)?) => {$(
        impl<$($ty: WritableComponent),+> Spawn for ($($ty,)+) {}
        impl<$($ty: WritableComponent),+> SpawnValue for ($($ty,)+) {
            fn needs_spatial_set() -> bool { Self::fields_need_spatial_set() }
            fn as_any_mut(&mut self) -> &mut dyn Any { self }
            fn fill(&self, writer: &mut EntityWriter<'_>) -> core::result::Result<(), RegisteredWorldError> {
                $(add(writer, self.$index.clone())?;)+
                Ok(())
            }
            fn columns(&self, expect: &mut dyn FnMut(Column)) {
                $(expect(Column::of::<$ty>());)+
            }
            fn fields(&self, add: &mut dyn FnMut(&dyn Field)) {
                $(add(&Stored(self.$index.clone()));)+
            }
        }
    )+};
}

bundle!((A 0), (A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3), (A 0, B 1, C 2, D 3, E 4), (A 0, B 1, C 2, D 3, E 4, F 5), (A 0, B 1, C 2, D 3, E 4, F 5, G 6), (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7));

/// A typed prefab name declared by the game.
/// ```
/// use thrum::prelude::*;
/// fn bat(name: Prefab) -> impl Spawn { name.at(2, 3) }
/// ```
pub struct Prefab<N = ()> {
    declaration: &'static Declaration,
    need: PhantomData<fn() -> N>,
}

impl<N> Clone for Prefab<N> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<N> Copy for Prefab<N> {}
impl<N> PartialEq for Prefab<N> {
    fn eq(&self, other: &Self) -> bool {
        self.declaration.key() == other.declaration.key()
    }
}
impl<N> fmt::Debug for Prefab<N> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_tuple("Prefab")
            .field(&self.declaration.name())
            .finish()
    }
}
impl<N: Data> Data for Prefab<N> {
    const SCHEMA: &'static str = "thrum::Prefab";
    const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[N::SCHEMA_ID]);
    const SPATIAL: bool = N::SPATIAL;
    const FORMER_SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[N::FORMER_SCHEMA_ID]);
    const SAVED_ID: u128 = schema_id(Self::SCHEMA, &[N::SAVED_ID]);
    const SAVED_WITH_CONTENT_PATHS: u128 = schema_id(Self::SCHEMA, &[N::SAVED_WITH_CONTENT_PATHS]);

    fn __spatial_content(path: &mut Vec<TypeId>) -> bool {
        N::__spatial_content(path)
    }

    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }
    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.declaration.key().write(writer);
    }
    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        self.declaration.name().into()
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result<Self> {
        let name: String = crate::dev::scalar(&[], value)?;
        content
            .prefabs
            .named(&name)
            .map_err(|why| Error::invalid(name, why))
    }

    fn read(reader: &mut DataReader<'_, '_>) -> std::result::Result<Self, InvalidData> {
        let key = u128::read(reader)?;
        if let Some(item) = reader
            .content()
            .and_then(|content| content.prefabs().lookup(key))
        {
            if item.requirement() == Self::__requirement() {
                return Ok(Self::__declared(item));
            }
            return Err(reader.mismatched_prefab(item.name(), item.requirement_name()));
        }
        Err(reader.missing("prefab"))
    }
}

pub(crate) use crate::ids::prefab::{Declaration, PrefabNames};

impl PrefabNames {
    #[cfg(not(thrum_flat))]
    pub(crate) fn linked() -> Self {
        Self::for_set(crate::library::current())
    }
    fn for_set(set: usize) -> Self {
        Self::build(crate::library::prefabs(set))
    }
    fn named<N: Data>(&self, name: &str) -> std::result::Result<Prefab<N>, String> {
        if let Some(item) = self.find(name)
            && item.requirement() == N::SCHEMA_ID
        {
            return Ok(Prefab::__declared(item));
        }
        let matching = self
            .declarations()
            .iter()
            .filter(|item| item.requirement() == N::SCHEMA_ID);
        let nearest = crate::content::nearest(name, matching.map(|item| item.name()));
        Err(crate::content::missing("prefab", name, nearest))
    }
}

impl Prefab {
    /// Count the names already linked into the game, independent of its definitions.
    ///
    /// # Panics
    /// Only if an internal declaration registration panicked.
    ///
    /// ```
    /// let _already_linked = thrum::Prefab::registered_names();
    /// ```
    pub fn registered_names() -> usize {
        crate::library::prefab_count(crate::library::current())
    }
}

impl Declaration {
    /// Register the backing declaration from a program constructor.
    ///
    /// ```
    /// use thrum::__derive::Declaration;
    /// let _: fn(&'static Declaration) = Declaration::__register;
    /// ```
    ///
    /// # Panics
    /// Only if the startup declaration lock is poisoned.
    #[doc(hidden)]
    pub fn __register(&'static self) {
        crate::library::register_prefab(self);
    }
}

/// Declare the typed names a game defines before play.
///
/// ```standalone_crate
/// use thrum::prelude::*;
/// prefabs! { const BIRD: Prefab = "bird"; }
/// let mut game = Game::new("Birds").prefab(BIRD, ()).scene(|_: &mut Scene| {}).test().unwrap();
/// let bird = game.spawn(BIRD.at(2, 3)).unwrap();
/// assert!(game.alive(bird));
/// ```
#[macro_export]
macro_rules! prefabs {
    ($($visibility:vis const $constant:ident: $ty:ty = $name:literal;)+) => {$(
        $visibility const $constant: $ty = {
            static DECLARATION: $crate::__derive::Declaration = $crate::__derive::Declaration::new(
                $name,
                concat!(module_path!(), " at ", file!(), ":", line!()),
                stringify!($constant),
                <$ty>::__requirement(),
            )
            .with_requirement_name(<$ty>::__requirement_name());
            extern "C" fn register() {
                DECLARATION.__register();
            }

            // SAFETY: Each section expects a pointer to a C-ABI startup
            // function. The pointer and declaration both have static storage.
            #[used]
            #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs"))]
            #[cfg_attr(any(target_os = "linux", target_os = "android", target_family = "wasm"), unsafe(link_section = ".init_array"))]
            #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
            static REGISTER: extern "C" fn() = register;
            <$ty>::__declared(&DECLARATION)
        };
    )+};
}

impl<N: Data> Prefab<N> {
    pub(crate) fn content_name(
        names: &PrefabNames,
        name: &str,
    ) -> std::result::Result<Self, String> {
        names.named(name)
    }
}

impl<N> Prefab<N> {
    /// Construct a constant emitted by `prefabs!`.
    #[doc(hidden)]
    /// ```
    /// use thrum::{Data, Prefab, __derive::Declaration};
    /// static BAT: Declaration = Declaration::new("bat", module_path!(), "BAT", <()>::SCHEMA_ID);
    /// assert_eq!(Prefab::<()>::__declared(&BAT), Prefab::<()>::__declared(&BAT));
    /// ```
    pub const fn __declared(declaration: &'static Declaration) -> Self {
        Self {
            declaration,
            need: PhantomData,
        }
    }

    /// The required component schema emitted by `prefabs!`.
    #[doc(hidden)]
    /// ```
    /// use thrum::{Data, Prefab};
    /// assert_eq!(Prefab::<()>::__requirement(), <()>::SCHEMA_ID);
    /// ```
    pub const fn __requirement() -> u128
    where
        N: Data,
    {
        N::SCHEMA_ID
    }

    /// The required component name emitted by `prefabs!`.
    #[doc(hidden)]
    /// ```
    /// use thrum::{Data, Prefab};
    /// assert_eq!(Prefab::<()>::__requirement_name(), <()>::SCHEMA);
    /// ```
    pub const fn __requirement_name() -> &'static str
    where
        N: Data,
    {
        N::SCHEMA
    }

    /// What a spawn of it is, with nothing of its spawner's.
    pub(crate) fn spec(self) -> SpawnSpec {
        SpawnSpec {
            declaration: self.declaration,
            pending: PlacementEdits::default(),
            parent: None,
            disabled: false,
        }
    }

    pub(crate) const fn kept_name(self) -> &'static str {
        self.declaration.name()
    }
    pub(crate) const fn kept_key(self) -> u128 {
        self.declaration.key()
    }

    /// Use this prefab as a definition's base.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// fn elite(base: Prefab) -> PrefabDef { base.variant().with(Health(8)) }
    /// ```
    pub fn variant(self) -> PrefabDef {
        PrefabDef {
            base: Some(self.declaration.key()),
            ..PrefabDef::default()
        }
    }

    /// Supply the spawn's components, including the ones required by the prefab.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Shot(u32);
    /// fn shot(name: Prefab<Shot>) -> impl Spawn { name.with(Shot(2)).at(1, 3) }
    /// ```
    pub fn with<I>(self, components: I) -> PrefabSpawn<N, I> {
        PrefabSpawn {
            spec: self.spec(),
            input: components,
            additions: (),
            need: PhantomData,
            proof: PhantomData,
        }
    }

    /// Start a two-dimensional spawn at the given coordinates.
    /// ```
    /// use thrum::prelude::*;
    /// fn bat(name: Prefab) -> impl Spawn { name.at(2, 3) }
    /// ```
    pub fn at(self, x: impl Into<Num>, y: impl Into<Num>) -> PrefabSpawn<N> {
        self.with(()).at(x, y)
    }

    /// Start a spawn at a point.
    /// ```
    /// use thrum::prelude::*;
    /// fn relic(name: Prefab) -> impl Spawn { name.at_point(vec3(2, 0, 3)) }
    /// ```
    pub fn at_point(self, point: impl Into<Place>) -> PrefabSpawn<N> {
        self.with(()).at_point(point)
    }

    /// Start a two-dimensional spawn at coordinates local to its parent.
    /// ```
    /// use thrum::prelude::*;
    /// fn socket(name: Prefab) -> PrefabDef { PrefabDef::new(()).child(name.at_local(0, 2)) }
    /// ```
    pub fn at_local(self, x: impl Into<Num>, y: impl Into<Num>) -> PrefabSpawn<N> {
        self.at(x, y)
    }
}

/// A 2D or 3D position supplied to a prefab spawn.
#[doc(hidden)]
/// ```
/// use thrum::{Place, vec2};
/// assert!(matches!(Place::from(vec2(2, 3)), Place::Two(_)));
/// ```
#[derive(Clone, Copy)]
pub enum Place {
    /// A 2D point.
    /// ```
    /// use thrum::{Place, vec2};
    /// let _ = Place::Two(vec2(1, 2));
    /// ```
    Two(
        /// The 2D value.
        /// ```
        /// use thrum::{Place, vec2};
        /// let _ = Place::Two(vec2(1, 2));
        /// ```
        Vec2,
    ),
    /// A 3D point.
    /// ```
    /// use thrum::{Place, vec3};
    /// let _ = Place::Three(vec3(1, 2, 3));
    /// ```
    Three(
        /// The 3D value.
        /// ```
        /// use thrum::{Place, vec3};
        /// let _ = Place::Three(vec3(1, 2, 3));
        /// ```
        Vec3,
    ),
}

impl From<Vec2> for Place {
    fn from(value: Vec2) -> Self {
        Self::Two(value)
    }
}
impl From<Vec3> for Place {
    fn from(value: Vec3) -> Self {
        Self::Three(value)
    }
}

#[derive(Component)]
#[thrum_schema("thrum::__internal::prefab::Origin", "prefab")]
pub(crate) struct Origin {
    pub(crate) prefab: u128,
    pub(crate) child: bool,
    pub(crate) part: Option<crate::Part>,
}

pub(crate) trait Field: Send + Sync {
    fn column(&self) -> Column;
    fn any(&mut self) -> &mut dyn Any;
    fn read(&self) -> &dyn Any;
    fn value(&self) -> &dyn Value;
    fn copy_field(&self) -> Box<dyn Field>;
    fn is_finite(&self) -> bool;
    fn fill(&self, writer: &mut EntityWriter<'_>) -> std::result::Result<(), RegisteredWorldError>;
}

impl<T: Component> Field for Stored<T> {
    fn column(&self) -> Column {
        Column::of::<T>()
    }
    fn any(&mut self) -> &mut dyn Any {
        &mut self.0
    }
    fn read(&self) -> &dyn Any {
        &self.0
    }
    fn value(&self) -> &dyn Value {
        &self.0
    }
    fn is_finite(&self) -> bool {
        StateEncode::is_finite(self)
    }
    fn copy_field(&self) -> Box<dyn Field> {
        Box::new(Stored(self.0.clone()))
    }
    fn fill(&self, writer: &mut EntityWriter<'_>) -> std::result::Result<(), RegisteredWorldError> {
        writer.add(Stored(self.0.clone())).map(|_| ())
    }
}

#[expect(
    private_bounds,
    reason = "only SDK bundles and components supply prefab fields"
)]
/// The tuple of components used as a prefab definition.
/// ```
/// use thrum::prelude::*;
/// fn definition(bundle: impl Bundle) -> PrefabDef { PrefabDef::new(bundle) }
/// let _ = definition(());
/// ```
pub trait Bundle: Fields {}
impl<T: Spawn + Fields> Bundle for T {}

pub(crate) trait Fields: Send + Sync + 'static {
    fn fields_need_spatial_set() -> bool;
    const TYPES: &'static [InputType];
    fn fields(&self, add: &mut dyn FnMut(&dyn Field));
    fn field_columns(add: &mut dyn FnMut(Column));
}
impl Fields for () {
    fn fields_need_spatial_set() -> bool {
        false
    }
    const TYPES: &'static [InputType] = &[];
    fn fields(&self, _: &mut dyn FnMut(&dyn Field)) {}
    fn field_columns(_: &mut dyn FnMut(Column)) {}
}
impl<T: WritableComponent> Fields for T {
    fn fields_need_spatial_set() -> bool {
        crate::data::needs_spatial_set::<Self>()
    }
    const TYPES: &'static [InputType] = &[InputType::of::<T>()];
    fn fields(&self, add: &mut dyn FnMut(&dyn Field)) {
        add(&Stored(self.clone()));
    }
    fn field_columns(add: &mut dyn FnMut(Column)) {
        add(Column::of::<T>());
    }
}
macro_rules! fields {
    ($(($($ty:ident $index:tt),+)),+ $(,)?) => {$(
        impl<$($ty: WritableComponent),+> NonEmptyFields for ($($ty,)+) {}
        impl<N: NonEmptyFields, $($ty: WritableComponent),+> Supplies<N, ($($ty,)+)> for Required<N, ($($ty,)+)> {}
        impl<$($ty: WritableComponent),+> Fields for ($($ty,)+) {
            fn fields_need_spatial_set() -> bool { crate::data::needs_spatial_set::<Self>() }
            const TYPES: &'static [InputType] = &[$(InputType::of::<$ty>()),+];
            fn fields(&self, add: &mut dyn FnMut(&dyn Field)) {
                $(self.$index.fields(add);)+
            }
            fn field_columns(add: &mut dyn FnMut(Column)) {
                $(<$ty as Fields>::field_columns(add);)+
            }
        }
    )+};
}
fields!((A 0), (A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3), (A 0, B 1, C 2, D 3, E 4), (A 0, B 1, C 2, D 3, E 4, F 5), (A 0, B 1, C 2, D 3, E 4, F 5, G 6), (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7));

pub(crate) struct InputType {
    schema: u128,
    id: TypeId,
}

impl InputType {
    const fn of<T: Component>() -> Self {
        Self {
            schema: T::SCHEMA_ID,
            id: TypeId::of::<T>(),
        }
    }
}

pub(crate) struct Required<N, I>(PhantomData<(N, I)>);

#[diagnostic::on_unimplemented(
    message = "T0110: prefab spawn is missing required components `{N}`",
    label = "this prefab spawn does not supply its required components",
    note = "Call Prefab::with, or .with on the placed spawn, with the required components before spawning."
)]
pub(crate) trait Supplies<N, I> {}
impl<I> Supplies<(), I> for Required<(), I> {}
impl<T: Component> Supplies<T, T> for Required<T, T> {}
impl<N: NonEmptyFields> Supplies<N, MultipleInputs> for Required<N, MultipleInputs> {}
impl<T: WritableComponent> NonEmptyFields for T {}

pub(crate) trait NonEmptyFields: Fields {}

/// Records when a spawn has inputs from more than one call.
#[doc(hidden)]
/// ```
/// use thrum::prelude::*;
/// #[derive(Component)] struct Health(u32);
/// #[derive(Component)] struct Tint(u32);
/// let _: Option<<Health as thrum::__derive::SpawnInput<Tint>>::Input> = None;
/// ```
pub struct MultipleInputs;

/// Tracks the input shape as a spawn adds values.
#[doc(hidden)]
/// ```
/// use thrum::prelude::*;
/// #[derive(Component)] struct Health(u32);
/// let _: Option<<() as thrum::__derive::SpawnInput<Health>>::Input> = Some(Health(3));
/// ```
pub trait SpawnInput<B> {
    /// The input shape presented to the required-input check.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// let _: <Health as thrum::__derive::SpawnInput<()>>::Input = Health(3);
    /// ```
    type Input;
}

impl<B> SpawnInput<B> for () {
    type Input = B;
}
impl<I: NonEmptyFields> SpawnInput<()> for I {
    type Input = I;
}
impl<I: NonEmptyFields, B: NonEmptyFields> SpawnInput<B> for I {
    type Input = MultipleInputs;
}
impl<B> SpawnInput<B> for MultipleInputs {
    type Input = Self;
}

// A borrow of constants describes every component carried by an input chain.
// Values in the same column may be supplied repeatedly, and the last edit wins.
pub(crate) struct InputTypes {
    earlier: Option<&'static Self>,
    fields: &'static [InputType],
}

impl InputTypes {
    const fn includes_schema(&self, schema: u128) -> bool {
        let mut chain = Some(self);
        while let Some(input) = chain {
            let mut index = 0;
            while index < input.fields.len() {
                if input.fields[index].schema == schema {
                    return true;
                }
                index += 1;
            }
            chain = input.earlier;
        }
        false
    }

    fn includes_type(&self, id: TypeId) -> bool {
        std::iter::successors(Some(self), |input| input.earlier)
            .any(|input| input.fields.iter().any(|field| field.id == id))
    }

    const fn require(&self, required: &[InputType]) {
        let mut index = 0;
        while index < required.len() {
            assert!(
                self.includes_schema(required[index].schema),
                "T0110: prefab spawn is missing required components. Call Prefab::with or .with on the placed spawn with the required components before spawning."
            );
            index += 1;
        }
    }
}

type ApplyTweak = dyn Fn(&mut dyn Any) + Send + Sync;

enum Change {
    Set(Box<dyn Field>),
    Tweak(Column, Box<ApplyTweak>),
}

impl Change {
    fn tweak<T: Component>(apply: impl Fn(&mut T) + Send + Sync + 'static) -> Self {
        Self::Tweak(
            Column::of::<T>(),
            Box::new(move |field| {
                apply(field.downcast_mut().expect("type checked prefab tweak"));
            }),
        )
    }
}

#[derive(Clone, Copy)]
#[doc(hidden)]
/// A dimensional transform supplied to a hierarchy edit.
/// ```
/// use thrum::{Pose, Transform2d};
/// assert!(matches!(Pose::from(Transform2d::ORIGIN), Pose::Two(_)));
/// ```
pub enum Pose {
    /// A 2D transform.
    /// ```
    /// use thrum::{Pose, Transform2d};
    /// let _ = Pose::Two(Transform2d::ORIGIN);
    /// ```
    Two(
        /// The 2D value.
        /// ```
        /// use thrum::{Pose, Transform2d};
        /// let _ = Pose::Two(Transform2d::ORIGIN);
        /// ```
        Transform2d,
    ),
    /// A 3D transform.
    /// ```
    /// use thrum::{Pose, Transform3d};
    /// let _ = Pose::Three(Transform3d::ORIGIN);
    /// ```
    Three(
        /// The 3D value.
        /// ```
        /// use thrum::{Pose, Transform3d};
        /// let _ = Pose::Three(Transform3d::ORIGIN);
        /// ```
        Transform3d,
    ),
}

impl From<Transform2d> for Pose {
    fn from(value: Transform2d) -> Self {
        Self::Two(value)
    }
}
impl From<Transform3d> for Pose {
    fn from(value: Transform3d) -> Self {
        Self::Three(value)
    }
}

impl Pose {
    fn field(self, apply: impl FnOnce(&dyn Field) -> Result) -> Result {
        match self {
            Self::Two(value) => apply(&Stored(value)),
            Self::Three(value) => apply(&Stored(value)),
        }
    }

    pub(crate) fn column(self) -> Column {
        match self {
            Self::Two(_) => Column::of::<Transform2d>(),
            Self::Three(_) => Column::of::<Transform3d>(),
        }
    }

    pub(crate) fn fill(
        self,
        writer: &mut EntityWriter<'_>,
    ) -> std::result::Result<(), RegisteredWorldError> {
        match self {
            Self::Two(pose) => writer.add(Stored(pose)).map(|_| ()),
            Self::Three(pose) => writer.add(Stored(pose)).map(|_| ()),
        }
    }

    pub(crate) fn get<T: Component>(self) -> Option<T> {
        let pose: &dyn Any = match &self {
            Self::Two(pose) => pose,
            Self::Three(pose) => pose,
        };
        pose.downcast_ref::<T>().cloned()
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlacementEdits {
    point: Option<Place>,
    three: Option<bool>,
    turn: Option<Angle>,
    scale: Option<Num>,
}

impl PlacementEdits {
    fn resolve(
        self,
        two: impl FnOnce() -> Option<Transform2d>,
        three: impl FnOnce() -> Option<Transform3d>,
    ) -> Option<Pose> {
        let mut pose = if let Some(point) = self.point {
            match point {
                Place::Two(position) => Pose::Two(Transform2d {
                    position,
                    ..two().unwrap_or(Transform2d::ORIGIN)
                }),
                Place::Three(position) => Pose::Three(Transform3d {
                    position,
                    ..three().unwrap_or(Transform3d::ORIGIN)
                }),
            }
        } else {
            if self.turn.is_none() && self.scale.is_none() {
                return None;
            }
            match self.three {
                Some(true) => Pose::Three(three().unwrap_or(Transform3d::ORIGIN)),
                Some(false) => Pose::Two(two().unwrap_or(Transform2d::ORIGIN)),
                None => two()
                    .map(Pose::Two)
                    .or_else(|| three().map(Pose::Three))
                    .unwrap_or(Pose::Two(Transform2d::ORIGIN)),
            }
        };
        if let Some(turn) = self.turn {
            pose = match pose {
                Pose::Two(value) => Pose::Two(value.turned(turn)),
                Pose::Three(value) => Pose::Three(value.turned_y(turn)),
            };
        }
        if let Some(scale) = self.scale {
            pose = match pose {
                Pose::Two(value) => Pose::Two(value.scaled(scale)),
                Pose::Three(value) => Pose::Three(value.scaled(scale)),
            };
        }
        Some(pose)
    }
}

pub(crate) struct SpawnSpec {
    declaration: &'static Declaration,
    pending: PlacementEdits,
    pub(crate) parent: Option<Entity>,
    pub(crate) disabled: bool,
}

impl SpawnSpec {
    pub(crate) const fn kept_key(&self) -> u128 {
        self.declaration.key()
    }
}

/// A spawn made from a prefab, with the components supplied by its caller.
#[must_use]
/// ```
/// use thrum::prelude::*;
/// fn bat(name: Prefab) -> thrum::PrefabSpawn { name.at(2, 3) }
/// ```
pub struct PrefabSpawn<N = (), I = (), A = (), P = I> {
    spec: SpawnSpec,
    input: I,
    additions: A,
    need: PhantomData<fn() -> N>,
    proof: PhantomData<fn() -> P>,
}

impl<N, I, A: SpawnEdits, P> PrefabSpawn<N, I, A, P> {
    /// Set a two-dimensional spawn's place.
    /// ```
    /// use thrum::prelude::*;
    /// fn set_place(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.at(2, 3) }
    /// ```
    pub fn at(self, x: impl Into<Num>, y: impl Into<Num>) -> Self {
        self.at_point(crate::vec2(x, y))
    }

    /// Set the spawn's point, keeping the other fields of its transform in that dimension.
    /// ```
    /// use thrum::prelude::*;
    /// fn set_place(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.at_point(vec3(2, 0, 3)) }
    /// ```
    pub fn at_point(mut self, point: impl Into<Place>) -> Self {
        let point = point.into();
        self.spec.pending.point = Some(point);
        self.spec.pending.three = Some(matches!(point, Place::Three(_)));
        self
    }

    /// Set coordinates local to the owning entity.
    /// ```
    /// use thrum::prelude::*;
    /// fn add_child(parent: thrum::PrefabSpawn, child: thrum::PrefabSpawn) -> impl Spawn {
    ///     parent.child(child.at_local(0, 2))
    /// }
    /// ```
    pub fn at_local(self, x: impl Into<Num>, y: impl Into<Num>) -> Self {
        self.at(x, y)
    }

    /// Set the turn at the spawn's place.
    /// ```
    /// use thrum::prelude::*;
    /// fn turn(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.turned(Angle::degrees(90)) }
    /// ```
    pub fn turned(mut self, angle: Angle) -> Self {
        self.spec.pending.turn = Some(angle);
        self
    }

    /// Set the scale at the spawn's place.
    /// ```
    /// use thrum::prelude::*;
    /// fn enlarge(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.scaled(2) }
    /// ```
    pub fn scaled(mut self, scale: impl Into<Num>) -> Self {
        self.spec.pending.scale = Some(scale.into());
        self
    }

    /// Add or replace a component on this spawn.
    ///
    /// The spawn can supply its required components across calls to `.with(...)`.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// fn shield(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.with(Health(8)) }
    /// ```
    #[expect(
        private_bounds,
        reason = "spawn inputs are components and component tuples"
    )]
    pub fn with<B: Fields>(
        self,
        value: B,
    ) -> PrefabSpawn<N, I, impl SpawnEdits, <P as SpawnInput<B>>::Input>
    where
        P: SpawnInput<B>,
    {
        self.add(Set(value))
    }

    /// Modify one of the spawn's components.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// fn heal(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.tweak(|health: &mut Health| health.0 += 1) }
    /// ```
    pub fn tweak<T: WritableComponent>(
        self,
        apply: impl Fn(&mut T) + Send + Sync + 'static,
    ) -> PrefabSpawn<N, I, impl SpawnEdits, P> {
        self.add(Tweak {
            apply,
            component: PhantomData,
        })
    }

    /// Make this spawn a child of an existing or reserved entity.
    /// ```
    /// use thrum::prelude::*;
    /// fn add_child(spawn: thrum::PrefabSpawn, owner: Entity) -> impl Spawn { spawn.under(owner) }
    /// ```
    pub fn under(mut self, parent: Entity) -> Self {
        self.spec.parent = Some(parent);
        self
    }

    /// Add a child after the definition's own children.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Orb;
    /// fn armed(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.child((Orb,)) }
    /// ```
    pub fn child(self, spawn: impl Spawn) -> PrefabSpawn<N, I, impl SpawnEdits, P> {
        self.add(OwnChild(spawn))
    }

    fn add<E: Decorations, Q>(mut self, edit: E) -> PrefabSpawn<N, I, impl SpawnEdits, Q> {
        let pending = self.spec.pending;
        self.spec.pending = PlacementEdits {
            three: pending.three,
            ..PlacementEdits::default()
        };
        PrefabSpawn {
            spec: self.spec,
            input: self.input,
            additions: Then(self.additions, pending, edit),
            need: self.need,
            proof: PhantomData,
        }
    }

    /// Spawn disabled, also hiding its children from ordinary queries.
    /// ```
    /// use thrum::prelude::*;
    /// fn sleep(spawn: thrum::PrefabSpawn) -> impl Spawn { spawn.disabled() }
    /// ```
    pub fn disabled(mut self) -> Self {
        self.spec.disabled = true;
        self
    }
}

impl<N: Fields, I: Fields, A: SpawnEdits, P: 'static> Spawn for PrefabSpawn<N, I, A, P> where
    Required<N, P>: Supplies<N, P>
{
}

impl<N: Fields, I: Fields, A: SpawnEdits, P: 'static> SpawnValue for PrefabSpawn<N, I, A, P> {
    fn needs_spatial_set() -> bool {
        N::fields_need_spatial_set() || I::fields_need_spatial_set() || A::edits_need_spatial_set()
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn fill(&self, _: &mut EntityWriter<'_>) -> std::result::Result<(), RegisteredWorldError> {
        unreachable!("prefab spawn is resolved before landing")
    }
    fn columns(&self, expect: &mut dyn FnMut(Column)) {
        I::field_columns(expect);
    }
    fn fields(&self, add: &mut dyn FnMut(&dyn Field)) {
        self.input.fields(add);
    }
    fn prefab(&self) -> Option<&SpawnSpec> {
        Some(&self.spec)
    }

    fn patch(&self, builder: &mut dyn SpawnPatches) -> Result {
        // No input and mismatched single components fail the trait check.
        // For tuples and chains, the build checks the accumulated inputs.
        let inputs = const {
            let inputs = InputTypes {
                earlier: Some(A::INPUTS),
                fields: I::TYPES,
            };
            inputs.require(N::TYPES);
            inputs
        };
        // Schema fingerprints are the portable compile-time identities. Also
        // compare Rust identities so distinct local types cannot supply each
        // other even if their derived schema declarations coincide.
        if N::TYPES.iter().any(|field| !inputs.includes_type(field.id)) {
            return Err(Error::refused(
                "T0110",
                self.spec.declaration.name(),
                format!(
                    "missing required components {}",
                    crate::names::type_name::<N>()
                ),
                "Call Prefab::with or .with on the placed spawn with the required components before spawning.",
            ));
        }
        self.additions.patch(builder)?;
        builder.place(self.spec.pending)
    }

    fn children(&self, add: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        self.additions.children(add)
    }
}

/// Values available while applying placement and component edits to a single spawn.
pub(crate) struct SpawnPatch<'a> {
    pub(crate) staging: &'a Mutex<staging::Staging>,
    pub(crate) entity: Entity,
    pub(crate) template: Option<&'a Prepared>,
    pub(crate) changed: bool,
}

pub(crate) trait SpawnPatches {
    fn place(&mut self, placement: PlacementEdits) -> Result;
    fn set(&mut self, field: &dyn Field) -> Result;
    /// A file contributes a default only for fields the prefab and
    /// earlier edits left unspecified.
    fn set_if_missing(&mut self, field: &dyn Field) -> Result;
    fn tweak(&mut self, tweak: &dyn FieldTweak) -> Result;
}

pub(crate) trait FieldTweak {
    fn column(&self) -> Column;
    fn apply(&self, field: &mut dyn Any);
    fn stage(&self, patch: &mut SpawnPatch<'_>) -> Result;
}

/// The statically typed edits attached to a prefab spawn.
#[doc(hidden)]
#[expect(
    private_bounds,
    reason = "only SDK spawn edits may implement this trait"
)]
/// ```
/// use thrum::prelude::*;
/// fn start_asleep<A: thrum::SpawnEdits>(spawn: thrum::PrefabSpawn<(), (), A>) -> impl Spawn { spawn.disabled() }
/// ```
pub trait SpawnEdits: Decorations {}
impl<T: Decorations> SpawnEdits for T {}

pub(crate) trait Decorations: Send + Sync + 'static {
    fn edits_need_spatial_set() -> bool {
        false
    }
    const INPUTS: &'static InputTypes = &InputTypes {
        earlier: None,
        fields: &[],
    };

    fn patch(&self, _: &mut dyn SpawnPatches) -> Result {
        Ok(())
    }
    fn children(&self, _: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        Ok(())
    }
}

impl Decorations for () {}
struct Then<P, E>(P, PlacementEdits, E);
struct Set<T>(T);
struct Tweak<T, F> {
    apply: F,
    component: PhantomData<fn() -> T>,
}
struct OwnChild<S>(S);

impl<P: Decorations, E: Decorations> Decorations for Then<P, E> {
    fn edits_need_spatial_set() -> bool {
        P::edits_need_spatial_set() || E::edits_need_spatial_set()
    }
    const INPUTS: &'static InputTypes = &InputTypes {
        earlier: Some(P::INPUTS),
        fields: E::INPUTS.fields,
    };

    fn patch(&self, builder: &mut dyn SpawnPatches) -> Result {
        self.0.patch(builder)?;
        builder.place(self.1)?;
        self.2.patch(builder)
    }

    fn children(&self, add: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        self.0.children(add)?;
        self.2.children(add)
    }
}

impl<T: Fields> Decorations for Set<T> {
    fn edits_need_spatial_set() -> bool {
        T::fields_need_spatial_set()
    }
    const INPUTS: &'static InputTypes = &InputTypes {
        earlier: None,
        fields: T::TYPES,
    };

    fn patch(&self, builder: &mut dyn SpawnPatches) -> Result {
        let mut result = Ok(());
        self.0.fields(&mut |field| {
            if result.is_ok() {
                result = builder.set(field);
            }
        });
        result
    }
}

impl<T: Component, F: Fn(&mut T) + Send + Sync + 'static> Decorations for Tweak<T, F> {
    fn edits_need_spatial_set() -> bool {
        crate::data::needs_spatial_set::<T>()
    }
    fn patch(&self, builder: &mut dyn SpawnPatches) -> Result {
        builder.tweak(self)
    }
}
/// A change of one component, for a spawn that is put together while the game runs.
pub(crate) fn tweak<T: WritableComponent>(
    apply: impl Fn(&mut T) + Send + Sync + 'static,
) -> impl FieldTweak + Send + Sync + 'static {
    Tweak {
        apply,
        component: PhantomData::<fn() -> T>,
    }
}

impl<T: Component, F: Fn(&mut T)> FieldTweak for Tweak<T, F> {
    fn column(&self) -> Column {
        Column::of::<T>()
    }
    fn apply(&self, field: &mut dyn Any) {
        (self.apply)(field.downcast_mut().expect("type checked prefab tweak"));
    }

    fn stage(&self, patch: &mut SpawnPatch<'_>) -> Result {
        let mut value = patch.baseline::<T>()?;
        // User code runs after releasing the scratch lock. A panic only
        // refuses this tick and leaves the staging usable on retry.
        (self.apply)(&mut value);
        patch.set(&Stored(value))
    }
}

impl<S: Spawn> Decorations for OwnChild<S> {
    fn edits_need_spatial_set() -> bool {
        S::needs_spatial_set()
    }
    fn children(&self, add: &mut dyn FnMut(&dyn SpawnValue) -> Result) -> Result {
        add(&self.0)
    }
}

pub(crate) struct Child {
    spatial: bool,
    pub(crate) part: Option<crate::Part>,
    pub(crate) spawn: Box<dyn SpawnValue>,
}

impl Child {
    fn new<S: Spawn>(part: Option<crate::Part>, spawn: S) -> Self {
        Self {
            spatial: S::needs_spatial_set(),
            part,
            spawn: Box::new(spawn),
        }
    }
}

/// The defaults, children and named parts of one prefab.
#[derive(Default)]
#[must_use]
/// ```
/// use thrum::prelude::*;
/// #[derive(Component)] struct Health(u32);
/// let _ = PrefabDef::new((Health(3),)).with(Health(8));
/// ```
pub struct PrefabDef {
    base: Option<u128>,
    changes: Vec<Change>,
    children: Vec<Child>,
}

impl PrefabDef {
    /// Define a prefab from a component tuple.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "prefab definitions take the authored component tuple"
    )]
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// let _ = PrefabDef::new((Health(3),));
    /// ```
    pub fn new(bundle: impl Bundle) -> Self {
        let mut changes = Vec::new();
        bundle.fields(&mut |field| changes.push(Change::Set(field.copy_field())));
        Self {
            changes,
            ..Self::default()
        }
    }

    /// Add or replace a default component.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// let _ = PrefabDef::new((Health(3),)).with(Health(8));
    /// ```
    pub fn with(mut self, value: impl Component) -> Self {
        self.changes.push(Change::Set(Box::new(Stored(value))));
        self
    }

    /// Modify one of the definition's components.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Health(u32);
    /// let _ = PrefabDef::new((Health(3),)).tweak(|health: &mut Health| health.0 += 1);
    /// ```
    pub fn tweak<T: WritableComponent>(
        mut self,
        apply: impl Fn(&mut T) + Send + Sync + 'static,
    ) -> Self {
        self.changes.push(Change::tweak(apply));
        self
    }

    /// Define a child in its local place.
    /// ```
    /// use thrum::prelude::*;
    /// let _ = PrefabDef::new(()).child((Transform2d::at(1, 2),));
    /// ```
    pub fn child(mut self, spawn: impl Spawn) -> Self {
        self.children.push(Child::new(None, spawn));
        self
    }

    /// Define a named child, or a socket from an empty tuple.
    /// ```
    /// use thrum::prelude::*;
    /// let _ = PrefabDef::new(()).part(Part::new("back"), ());
    /// ```
    pub fn part(mut self, part: crate::Part, spawn: impl Spawn) -> Self {
        self.children.push(Child::new(Some(part), spawn));
        self
    }
}

impl<B: Bundle> From<B> for PrefabDef {
    fn from(bundle: B) -> Self {
        Self::new(bundle)
    }
}

pub(crate) struct Authored {
    key: u128,
    definition: PrefabDef,
    required: fn(&mut dyn FnMut(Column)),
}

impl Authored {
    #[cfg(not(thrum_flat))]
    pub(crate) fn needs_spatial_set(&self) -> bool {
        let mut required = false;
        (self.required)(&mut |column| required |= column.needs_spatial_set());
        required
            || self.definition.changes.iter().any(|change| match change {
                Change::Set(field) => field.column().needs_spatial_set(),
                Change::Tweak(column, _) => column.needs_spatial_set(),
            })
            || self.definition.children.iter().any(|child| child.spatial)
    }

    pub(crate) fn new<N: Fields>(name: Prefab<N>, definition: PrefabDef) -> Self {
        Self {
            key: name.declaration.key(),
            definition,
            required: N::field_columns,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Prepared {
    key: u128,
    name: &'static str,
    fields: Vec<Arc<dyn Field>>,
    required: Vec<Column>,
    pub(crate) children: Vec<PreparedChild>,
    pub(crate) disabled: bool,
}

#[derive(Clone)]
pub(crate) struct PreparedChild {
    pub(crate) value: Arc<Prepared>,
    pub(crate) part: Option<crate::Part>,
}

impl Prepared {
    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_fields(&self) -> impl Iterator<Item = (u128, &dyn Value)> {
        self.fields
            .iter()
            .map(|field| (field.column().stable_schema().0, field.value()))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn dev_key(&self) -> u128 {
        self.key
    }

    pub(crate) fn fill(
        &self,
        writer: &mut EntityWriter<'_>,
        child: bool,
        part: Option<crate::Part>,
        omitted: impl Fn(Column) -> bool,
    ) -> std::result::Result<(), RegisteredWorldError> {
        for field in &self.fields {
            if !omitted(field.column()) {
                field.fill(writer)?;
            }
        }
        if self.key != 0 || child {
            writer.add(Stored(Origin {
                prefab: self.key,
                child,
                part,
            }))?;
        }
        Ok(())
    }

    pub(crate) fn field(&self, column: Column) -> Option<&dyn Field> {
        self.fields
            .iter()
            .find(|value| value.column().key == column.key)
            .map(Arc::as_ref)
    }

    pub(crate) fn get<T: Component>(&self) -> Option<T> {
        self.field_ref::<T>().cloned()
    }

    /// Borrow the authored value while checking or planning the assets it names.
    pub(crate) fn field_ref<T: Component>(&self) -> Option<&T> {
        self.field(Column::of::<T>())?.read().downcast_ref::<T>()
    }

    pub(crate) const fn key(&self) -> u128 {
        self.key
    }
    pub(crate) fn required(&self) -> &[Column] {
        &self.required
    }

    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    fn own_columns(&self, add: &mut impl FnMut(Column)) {
        for field in &self.fields {
            add(field.column());
        }
        for &column in &self.required {
            add(column);
        }
    }

    pub(crate) fn field_columns(&self) -> impl Iterator<Item = Column> + '_ {
        self.fields.iter().map(|field| field.column())
    }

    fn validate_fields(&self) -> Result {
        if let Some(field) = self.fields.iter().find(|field| !field.is_finite()) {
            return Err(Error::refused(
                "T0213",
                self.name,
                format!("non-finite component {}", field.column().name),
                "Use finite components in the prefab definition.",
            ));
        }
        Ok(())
    }

    /// The fields of this spawn after an imported object has supplied its pose and shape.
    #[cfg(not(thrum_flat))]
    pub(crate) fn with_fields<'a>(&self, given: impl Iterator<Item = &'a dyn Field>) -> Self {
        let mut whole = self.clone();
        for field in given {
            whole.set(field.copy_field().into());
        }
        whole
    }

    fn set(&mut self, field: Arc<dyn Field>) {
        if let Some(slot) = self
            .fields
            .iter_mut()
            .find(|slot| slot.column().key == field.column().key)
        {
            *slot = field;
        } else {
            self.fields.push(field);
        }
    }

    fn change(&mut self, change: &Change) -> Result {
        match change {
            Change::Set(field) => self.set(field.copy_field().into()),
            Change::Tweak(column, apply) => {
                let field = self
                    .fields
                    .iter_mut()
                    .find(|slot| slot.column().key == column.key)
                    .ok_or_else(|| {
                        Error::refused(
                            "T0213",
                            self.name,
                            format!("tweak has no component {}", column.name),
                            "Supply the component with .with before tweaking it.",
                        )
                    })?;
                let mut value = field.copy_field();
                apply(value.any());
                *field = value.into();
            }
        }
        Ok(())
    }

    fn apply(&mut self, spawn: &dyn SpawnValue, spec: &SpawnSpec) -> Result {
        spawn.fields(&mut |field| self.set(field.copy_field().into()));
        spawn.patch(self)?;
        self.disabled = spec.disabled;
        Ok(())
    }
}

impl SpawnPatches for Prepared {
    fn place(&mut self, placement: PlacementEdits) -> Result {
        if let Some(pose) = placement.resolve(|| self.get(), || self.get()) {
            pose.field(|field| SpawnPatches::set(self, field))?;
        }
        Ok(())
    }

    fn set(&mut self, field: &dyn Field) -> Result {
        self.set(field.copy_field().into());
        Ok(())
    }

    fn set_if_missing(&mut self, field: &dyn Field) -> Result {
        if self.field(field.column()).is_none() {
            SpawnPatches::set(self, field)?;
        }
        Ok(())
    }

    fn tweak(&mut self, tweak: &dyn FieldTweak) -> Result {
        let column = tweak.column();
        let field = self
            .field(column)
            .ok_or_else(|| missing_tweak(self.name, column))?;
        let mut value = field.copy_field();
        tweak.apply(value.any());
        self.set(value.into());
        Ok(())
    }
}

pub(crate) fn missing_tweak(name: &str, column: Column) -> Error {
    Error::refused(
        "T0213",
        name,
        format!("tweak has no component {}", column.name),
        "Supply the component with .with before tweaking it.",
    )
}

/// The order is the first encounter from the sorted declarations, then child order.
/// This is an index over the shared definitions. Spawning still visits every occurrence.
struct Node {
    prepared: Arc<Prepared>,
    parent: Option<(usize, usize)>,
    owner: &'static str,
    /// Bit zero for enabled, bit one for disabled, including disabled ancestors.
    contexts: u8,
}

#[derive(Default)]
pub(crate) struct Catalog {
    roots: Vec<Arc<Prepared>>,
    pub(crate) names: Arc<PrefabNames>,
    nodes: Vec<Node>,
}

impl Catalog {
    fn index(roots: Vec<Arc<Prepared>>, names: PrefabNames) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        // Addresses identify already visited shared subtrees only while constructing this catalog.
        // Neither the addresses nor hash iteration order can escape into a match or a saved game.
        let mut seen = HashMap::new();
        let mut pending = Vec::new();
        for root in &roots {
            pending.push((root, None, false, root.name));
            while let Some((prepared, parent, inherited, name)) = pending.pop() {
                let owner = if prepared.name.is_empty() {
                    name
                } else {
                    prepared.name
                };
                let index = *seen.entry(Arc::as_ptr(prepared).addr()).or_insert_with(|| {
                    nodes.push(Node {
                        prepared: Arc::clone(prepared),
                        parent,
                        owner,
                        contexts: 0,
                    });
                    nodes.len() - 1
                });
                let disabled = inherited || prepared.disabled;
                let bit = 1 << u8::from(disabled);
                if nodes[index].contexts & bit != 0 {
                    continue;
                }
                nodes[index].contexts |= bit;
                for (offset, child) in prepared.children.iter().enumerate().rev() {
                    pending.push((&child.value, Some((index, offset)), disabled, owner));
                }
            }
        }
        Self {
            roots,
            names: Arc::new(names),
            nodes,
        }
    }

    pub(crate) fn prepared(&self) -> impl ExactSizeIterator<Item = &Prepared> {
        self.nodes.iter().map(|node| node.prepared.as_ref())
    }

    pub(crate) fn columns(&self, add: &mut impl FnMut(Column)) {
        for node in self.prepared() {
            node.own_columns(add);
        }
    }

    /// Build a path only for the value that failed validation.
    fn path(&self, mut index: usize) -> String {
        let mut steps = Vec::new();
        while let Some((parent, offset)) = self.nodes[index].parent {
            let child = &self.nodes[parent].prepared.children[offset];
            steps.push(child.part.map_or_else(
                || format!(" child {offset}"),
                |part| format!(" part {part:?}"),
            ));
            index = parent;
        }
        let mut path = format!("prefab {:?}", self.nodes[index].prepared.name);
        path.extend(steps.into_iter().rev());
        path
    }

    pub(crate) fn shape_entries(&self) -> Vec<(String, u128)> {
        self.roots
            .iter()
            .map(|prepared| (prepared.name.to_owned(), prepared.key))
            .collect()
    }

    /// `shaped` says of a prefab's key whether a level file gives what it spawns a shape.
    pub(crate) fn compile(
        authored: Vec<Authored>,
        library_set: usize,
        shaped: &dyn Fn(u128) -> bool,
        check_bodies: fn(&Prepared, bool) -> Result,
    ) -> Result<Self> {
        let directory = PrefabNames::for_set(library_set);
        let declarations = directory.declarations();
        let mut names = BTreeMap::new();
        for &declaration in declarations {
            if names.insert(declaration.key(), declaration).is_some() {
                return Err(Error::refused(
                    "T0211",
                    declaration.name(),
                    "prefab name is declared twice",
                    "Give each prefab a unique name in the game.",
                ));
            }
        }
        let mut definitions = BTreeMap::new();
        for entry in authored {
            if definitions.contains_key(&entry.key) {
                return Err(Error::refused(
                    "T0211",
                    names.get(&entry.key).map_or("prefab", |d| d.name()),
                    "two Game::prefab definitions",
                    "Define each prefab once with Game::prefab.",
                ));
            }
            definitions.insert(entry.key, entry);
        }

        for declaration in names.values() {
            if !definitions.contains_key(&declaration.key()) {
                return Err(Error::refused(
                    "T0210",
                    format!(
                        "prefab {} ({}) in prefabs! block {}",
                        declaration.name(),
                        declaration.constant(),
                        declaration.place()
                    ),
                    "declared without a definition",
                    "Define it with Game::prefab before starting the game.",
                ));
            }
        }
        let mut resolver = Resolver {
            names,
            definitions,
            resolved: BTreeMap::new(),
            visiting: BTreeSet::new(),
            shaped,
            check_bodies,
        };
        for &key in &resolver.definitions.keys().copied().collect::<Vec<_>>() {
            resolver.resolve(key)?;
        }
        Ok(Self::index(
            declarations
                .iter()
                .map(|item| Arc::clone(&resolver.resolved[&item.key()]))
                .collect(),
            directory,
        ))
    }

    pub(crate) fn named(&self, name: &str) -> Result<Arc<Prepared>> {
        self.roots
            .binary_search_by_key(&name, |value| value.name)
            .map(|index| Arc::clone(&self.roots[index]))
            .map_err(|_| {
                crate::error::unknown_name(
                    "prefab",
                    name,
                    self.roots.iter().map(|value| value.name),
                )
            })
    }

    #[cfg(feature = "dev")]
    pub(crate) fn spawn_named(&self, name: &str) -> Result<Arc<Prepared>> {
        let value = self.named(name)?;
        if !value.required.is_empty() {
            return Err(Error::invalid(name, "this prefab requires values at spawn"));
        }
        Ok(value)
    }

    #[cfg(feature = "dev")]
    pub(crate) fn keys_and_names(&self) -> impl Iterator<Item = (u128, &'static str)> {
        self.roots.iter().map(|value| (value.key, value.name))
    }

    #[cfg(any(feature = "dev", feature = "multiplayer"))]
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = &Prepared> {
        self.roots.iter().map(Arc::as_ref)
    }

    pub(crate) fn check_content(&self, content: &ContentCatalog) -> Result {
        for (index, prepared) in self.prepared().enumerate() {
            for field in &prepared.fields {
                content.check_value(field.value(), || {
                    format!("{} component {}", self.path(index), field.column().name)
                })?;
            }
        }
        Ok(())
    }

    pub(crate) fn spawn(&self, spec: &SpawnSpec) -> Result<Arc<Prepared>> {
        let key = spec.declaration.key();
        self.names
            .index(key)
            .map(|index| Arc::clone(&self.roots[index]))
            .ok_or_else(|| unknown(key))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}

struct Resolver<'s> {
    names: BTreeMap<u128, &'static Declaration>,
    definitions: BTreeMap<u128, Authored>,
    resolved: BTreeMap<u128, Arc<Prepared>>,
    visiting: BTreeSet<u128>,
    shaped: &'s dyn Fn(u128) -> bool,
    check_bodies: fn(&Prepared, bool) -> Result,
}

impl Resolver<'_> {
    fn resolve(&mut self, key: u128) -> Result<Arc<Prepared>> {
        if let Some(value) = self.resolved.get(&key) {
            return Ok(Arc::clone(value));
        }
        let declaration = self.names.get(&key).copied().ok_or_else(|| unknown(key))?;
        if !self.visiting.insert(key) {
            return Err(Error::refused(
                "T0212",
                declaration.name(),
                "prefab base or child contains a cycle",
                "Remove the circular prefab reference.",
            ));
        }
        let entry = self
            .definitions
            .remove(&key)
            .expect("every declared prefab has a definition");
        let mut prepared = if let Some(base) = entry.definition.base {
            self.resolve(base)?.as_ref().clone()
        } else {
            Prepared::default()
        };
        prepared.key = key;
        prepared.name = declaration.name();
        prepared.required.clear();
        (entry.required)(&mut |column| prepared.required.push(column));
        for change in &entry.definition.changes {
            prepared.change(change)?;
        }
        for child in &entry.definition.children {
            if let Some(part) = child.part
                && prepared
                    .children
                    .iter()
                    .any(|known| known.part == child.part)
            {
                return Err(Error::refused(
                    "T0213",
                    declaration.name(),
                    format!("duplicate part {part:?}"),
                    "Give each part a unique name within the prefab.",
                ));
            }
            prepared.children.push(PreparedChild {
                value: self.child(child.spawn.as_ref())?,
                part: child.part,
            });
        }

        let shaped = (self.shaped)(key);
        prepared.validate_fields()?;
        (self.check_bodies)(&prepared, shaped)?;
        self.visiting.remove(&key);
        let prepared = Arc::new(prepared);
        self.resolved.insert(key, Arc::clone(&prepared));
        Ok(prepared)
    }

    fn child(&mut self, child: &dyn SpawnValue) -> Result<Arc<Prepared>> {
        let mut value = Prepared::default();
        if let Some(spec) = child.prefab() {
            value = self.resolve(spec.declaration.key())?.as_ref().clone();
            value.apply(child, spec)?;
            child.children(&mut |child| {
                value.children.push(PreparedChild {
                    value: self.child(child)?,
                    part: None,
                });
                Ok(())
            })?;
        } else {
            child.fields(&mut |field| value.set(field.copy_field().into()));
        }
        value.validate_fields()?;
        (self.check_bodies)(&value, false)?;
        Ok(Arc::new(value))
    }
}

fn unknown(key: u128) -> Error {
    Error::refused(
        "T0210",
        format!("prefab {key:032x}"),
        "no linked prefab declaration with that identity",
        "Declare the name in prefabs! and define it with Game::prefab.",
    )
}

#[cfg(test)]
mod dag {
    use super::{Authored, Catalog, Declaration, Prefab, PrefabDef};
    fn shared(levels: usize) -> Catalog {
        crate::__library_load_scope(|| {
            let mut authored = Vec::new();
            let mut previous: Option<Prefab> = None;
            for step in 0..=levels {
                let name = Box::leak(format!("link{step:02}").into_boxed_str());
                let item = Box::leak(Box::new(Declaration::new(
                    name,
                    "dag",
                    name,
                    Prefab::<()>::__requirement(),
                )));
                item.__register();
                let next = Prefab::__declared(item);
                let mut definition = PrefabDef::new((crate::Transform2d::at(0, 0),));
                if let Some(known) = previous {
                    definition = definition.child(known.at(1, 0)).child(known.at(2, 0));
                }
                authored.push(Authored::new(next, definition));
                previous = Some(next);
            }
            Catalog::compile(
                authored,
                crate::library::current(),
                &|_| false,
                crate::physics::check_prefab,
            )
            .unwrap()
        })
    }

    #[test]
    fn a_shared_hierarchy_walks_the_prepared_graph_once() {
        let levels = 30;
        let catalog = shared(levels);
        let visited = catalog.prepared().count();
        let mut columns = 0;
        catalog.columns(&mut |_| columns += 1);
        catalog
            .check_content(&super::ContentCatalog::default())
            .unwrap();
        catalog
            .check_access("paint", &crate::rule::access::Signature::default())
            .unwrap();
        let base = catalog.named("link30").unwrap();
        assert_eq!(base.children.len(), 2);
        assert!(std::sync::Arc::ptr_eq(
            &base.children[0].value.children[0].value,
            &base.children[1].value.children[0].value
        ));
        let one = base.children[0].value.get::<crate::Transform2d>().unwrap();
        let two = base.children[1].value.get::<crate::Transform2d>().unwrap();
        assert_ne!(one, two);
        let unique = 3 * levels + 1;
        assert_eq!((visited, columns), (unique, unique));
    }

    #[test]
    fn sorting_another_library_cannot_retarget_a_declaration() {
        static FOX: Declaration =
            Declaration::new("fox", "dag", "FOX", Prefab::<()>::__requirement());
        static ANT: Declaration =
            Declaration::new("ant", "dag", "ANT", Prefab::<()>::__requirement());
        let fox: Prefab = Prefab::__declared(&FOX);
        let catalog = |extra: bool| {
            crate::__library_load_scope(|| {
                FOX.__register();
                FOX.__register();
                let mut authored = vec![Authored::new(fox, PrefabDef::default())];
                if extra {
                    ANT.__register();
                    authored.push(Authored::new(
                        Prefab::<()>::__declared(&ANT),
                        PrefabDef::default(),
                    ));
                }
                Catalog::compile(
                    authored,
                    crate::library::current(),
                    &|_| false,
                    crate::physics::check_prefab,
                )
                .unwrap()
            })
        };
        let old = catalog(false);
        let fresh = catalog(true);
        assert_eq!(old.spawn(&fox.spec()).unwrap().name(), "fox");
        assert_eq!(fresh.spawn(&fox.spec()).unwrap().name(), "fox");
    }
}
