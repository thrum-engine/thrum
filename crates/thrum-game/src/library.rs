//! Per-library registration of `prefabs!` and `ids!` declarations.
//!
//! A single-binary game registers every constructor into set `0`. When a
//! persistent Mac development host loads a rebuilt game library with `dlopen`,
//! it opens a fresh set before the load and closes it when the load returns so
//! each build's declarations stay isolated from earlier libraries still loaded
//! in the process.

use std::{
    any::Any,
    sync::{LazyLock, Mutex, PoisonError},
    thread::{self, ThreadId},
};

use crate::ids::{content::IdDeclaration, prefab::Declaration};

/// The browser supplies development declarations beside the library.
/// Read them at load time just as a native development build reads its files.
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
pub(crate) fn dev_string(key: &str) -> Option<String> {
    js_sys::Reflect::get(web_sys::window()?.as_ref(), &key.into())
        .ok()?
        .as_string()
}

#[derive(Default)]
struct Declarations {
    #[cfg(not(thrum_flat))]
    scenery: Vec<&'static crate::ids::scenery::ScenerySource>,
    prefabs: Vec<&'static Declaration>,
    ids: Vec<&'static IdDeclaration>,
    art: Constructors,
}

/// Different declarations make different types. The loader can store them
/// without importing the optional drawing and animation implementations.
/// Only the composition root reads these pointers, once per definition.
#[derive(Clone, Default)]
pub(crate) struct Constructors(Vec<&'static (dyn Any + Send + Sync)>);

impl Constructors {
    pub(crate) fn get<T: Copy + 'static>(&self) -> Option<T> {
        self.0
            .iter()
            .find_map(|value| value.downcast_ref().copied())
    }
}

/// A generated constructor may run before the entry point, while the
/// dynamic loader is still attaching an untrusted replacement.
pub(crate) fn register_art<T: Copy + Send + Sync + 'static>(factory: &'static T) {
    let mut registry = lock_registry();
    let index = registry.active().unwrap_or(0);
    let constructors = &mut registry.sets[index].art;
    if constructors.get::<T>().is_none() {
        constructors.0.push(factory);
    }
}

pub(crate) fn constructors(set: usize) -> Constructors {
    lock_registry().sets[set].art.clone()
}

struct Registry {
    sets: Vec<Declarations>,
    // Only the loader consults this stack. The compiled definition
    // owns every table its rules can read.
    constructing: Vec<(ThreadId, usize)>,
    seen: std::collections::HashSet<(usize, usize)>,
}

impl Registry {
    fn active(&self) -> Option<usize> {
        if self.constructing.is_empty() {
            return None;
        }
        let thread = thread::current().id();
        self.constructing
            .iter()
            .rev()
            .find(|(owner, _)| *owner == thread)
            .map(|(_, set)| *set)
    }
    fn enter(&mut self, set: usize) {
        self.constructing.push((thread::current().id(), set));
    }
    fn leave(&mut self, set: usize) {
        let thread = thread::current().id();
        let index = self
            .constructing
            .iter()
            .rposition(|(owner, _)| *owner == thread)
            .expect("an active game library");
        assert_eq!(
            self.constructing[index].1, set,
            "mismatched game library load scope"
        );
        self.constructing.remove(index);
    }

    fn new() -> Self {
        Self {
            sets: vec![Declarations::default()],
            constructing: Vec::new(),
            seen: std::collections::HashSet::new(),
        }
    }
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(|| Mutex::new(Registry::new()));

fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(not(thrum_flat))]
pub(crate) fn register_scenery(source: &'static crate::ids::scenery::ScenerySource) {
    let mut registry = lock_registry();
    let index = registry.active().unwrap_or(0);
    if registry
        .seen
        .insert((index, std::ptr::from_ref(source).addr()))
    {
        registry.sets[index].scenery.push(source);
    }
}

#[cfg(not(thrum_flat))]
pub(crate) fn scenery(set: usize) -> Vec<&'static crate::ids::scenery::ScenerySource> {
    lock_registry().sets[set].scenery.clone()
}

pub(crate) fn register_prefab(declaration: &'static Declaration) {
    let mut registry = lock_registry();
    let index = registry.active().unwrap_or(0);
    if registry
        .seen
        .insert((index, std::ptr::from_ref(declaration).addr()))
    {
        registry.sets[index].prefabs.push(declaration);
    }
}

pub(crate) fn register_id(declaration: &'static IdDeclaration) {
    let mut registry = lock_registry();
    let index = registry.active().unwrap_or(0);
    if registry
        .seen
        .insert((index, std::ptr::from_ref(declaration).addr()))
    {
        registry.sets[index].ids.push(declaration);
    }
}

pub(crate) fn begin_load() -> usize {
    let mut registry = lock_registry();
    assert!(
        registry.active().is_none(),
        "nested game library loads are not supported"
    );
    let index = registry.sets.len();
    registry.sets.push(Declarations::default());
    registry.enter(index);
    index
}

pub(crate) fn end_load(index: usize) {
    lock_registry().leave(index);
}

pub(crate) fn current() -> usize {
    lock_registry().active().unwrap_or(0)
}

pub(crate) fn with_set<R>(set: usize, run: impl FnOnce() -> R) -> R {
    struct Guard(usize);
    impl Drop for Guard {
        fn drop(&mut self) {
            end_load(self.0);
        }
    }
    lock_registry().enter(set);
    let _guard = Guard(set);
    run()
}

pub(crate) fn prefabs(set: usize) -> Vec<&'static Declaration> {
    let registry = lock_registry();
    registry
        .sets
        .get(set)
        .map_or_default(|entry| entry.prefabs.clone())
}

pub(crate) fn prefab_count(set: usize) -> usize {
    let registry = lock_registry();
    registry
        .sets
        .get(set)
        .map_or(0, |entry| entry.prefabs.len())
}

pub(crate) fn ids(set: usize) -> Vec<&'static IdDeclaration> {
    let registry = lock_registry();
    registry
        .sets
        .get(set)
        .map_or_default(|entry| entry.ids.clone())
}

/// Run a closure with the declarations of one module, as if the program had no other.
///
/// ```
/// let value = thrum::__declarations_of("game::birds", || 42);
/// assert_eq!(value, 42);
/// ```
#[doc(hidden)]
pub fn __declarations_of<R>(module: &str, run: impl FnOnce() -> R) -> R {
    // Where a declaration stands is written as `<module> at <file>:<line>`.
    let inside = |place: &str| {
        place
            .strip_prefix(module)
            .is_some_and(|rest| rest.starts_with(" at ") || rest.starts_with("::"))
    };
    let mut registry = lock_registry();
    let linked = &registry.sets[registry.active().unwrap_or(0)];
    let own = Declarations {
        art: linked.art.clone(),
        #[cfg(not(thrum_flat))]
        scenery: linked.scenery.clone(),
        prefabs: linked
            .prefabs
            .iter()
            .copied()
            .filter(|item| inside(item.place()))
            .collect(),
        ids: linked
            .ids
            .iter()
            .copied()
            .filter(|item| inside(item.place()))
            .collect(),
    };
    let set = registry.sets.len();
    registry.sets.push(own);
    drop(registry);
    with_set(set, run)
}

/// Run a closure inside a fresh isolated per-library declaration scope.
///
/// ```
/// let value = thrum::__library_load_scope(|| 42);
/// assert_eq!(value, 42);
/// ```
#[doc(hidden)]
pub fn __library_load_scope<R>(run: impl FnOnce() -> R) -> R {
    struct Guard(usize);
    impl Drop for Guard {
        fn drop(&mut self) {
            end_load(self.0);
        }
    }
    let set = begin_load();
    let _guard = Guard(set);
    run()
}
