//! Stable declarations and the two read-only indexes a compiled game gives its readers.
use super::schema_id;
use std::collections::HashMap;

#[doc(hidden)]
/// ```
/// use thrum::{Prefab, __derive::Declaration};
/// static BAT: Declaration = Declaration::new("bat", module_path!(), "BAT", Prefab::<()>::__requirement());
/// assert_eq!(format!("{:?}", Prefab::<()>::__declared(&BAT)), "Prefab(\"bat\")");
/// ```
pub struct Declaration {
    key: u128,
    name: &'static str,
    block: &'static str,
    constant: &'static str,
    requirement: u128,
    requirement_name: &'static str,
}

impl Declaration {
    /// Describe one declaration for startup validation.
    #[doc(hidden)]
    /// ```
    /// use thrum::{Data, __derive::Declaration};
    /// let _ = Declaration::new("bat", module_path!(), "BAT", <()>::SCHEMA_ID);
    /// ```
    pub const fn new(
        name: &'static str,
        block: &'static str,
        constant: &'static str,
        requirement: u128,
    ) -> Self {
        Self {
            key: schema_id(name, &[]),
            name,
            block,
            constant,
            requirement,
            requirement_name: "()",
        }
    }

    /// The module and the line it stands on.
    pub(crate) const fn place(&self) -> &'static str {
        self.block
    }

    /// Attach the readable name of the required component type for diagnostics.
    #[doc(hidden)]
    /// ```
    /// use thrum::{Data, __derive::Declaration};
    /// let _ = Declaration::new("bat", module_path!(), "BAT", <()>::SCHEMA_ID)
    ///     .with_requirement_name(<()>::SCHEMA);
    /// ```
    #[must_use]
    pub const fn with_requirement_name(mut self, requirement_name: &'static str) -> Self {
        self.requirement_name = requirement_name;
        self
    }

    pub(crate) const fn key(&self) -> u128 {
        self.key
    }
    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }
    pub(crate) const fn constant(&self) -> &'static str {
        self.constant
    }
    pub(crate) const fn requirement(&self) -> u128 {
        self.requirement
    }
    pub(crate) const fn requirement_name(&self) -> &'static str {
        self.requirement_name
    }
}
/// An immutable directory owned by one description. The two indexes share
/// the same ordered declaration slice, including in portable readers.
///
/// ```
/// let _names = thrum::__derive::PrefabNames::default();
/// ```
#[derive(Default)]
#[doc(hidden)]
pub struct PrefabNames {
    declarations: Vec<&'static Declaration>,
    by_key: HashMap<u128, usize>,
}

impl PrefabNames {
    pub(crate) fn build(mut declarations: Vec<&'static Declaration>) -> Self {
        declarations.sort_unstable_by_key(|item| (item.name, item.block, item.constant));
        let by_key = declarations
            .iter()
            .enumerate()
            .map(|(index, item)| (item.key, index))
            .collect();
        Self {
            declarations,
            by_key,
        }
    }
    pub(crate) fn index(&self, key: u128) -> Option<usize> {
        self.by_key.get(&key).copied()
    }
    pub(crate) fn lookup(&self, key: u128) -> Option<&'static Declaration> {
        self.index(key).map(|index| self.declarations[index])
    }

    pub(crate) fn declarations(&self) -> &[&'static Declaration] {
        &self.declarations
    }
    pub(crate) fn find(&self, name: &str) -> Option<&'static Declaration> {
        self.declarations
            .binary_search_by_key(&name, |value| value.name)
            .ok()
            .map(|index| self.declarations[index])
    }
}
