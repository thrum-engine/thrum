//! The declaration a linked record contributes before a description is compiled.
use std::any::TypeId;

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy;
/// let _ = thrum::__derive::IdDeclaration::new::<Enemy>("bat", module_path!(), "BAT");
/// ```
pub struct IdDeclaration {
    pub(crate) name: &'static str,
    pub(crate) location: &'static str,
    pub(crate) constant: &'static str,
    pub(crate) kind: fn() -> TypeId,
    pub(crate) water: fn() -> bool,
    pub(crate) spatial: fn() -> bool,
}

impl IdDeclaration {
    /// The module and the line it stands on.
    pub(crate) const fn place(&self) -> &'static str {
        self.location
    }
}
