//! Names of assets in one definition. Source declarations own the literal
//! strings and outlive every handle. An image still carries only the ID.
use super::schema_id;
#[cfg(not(thrum_flat))]
use crate::SoilAsset;
use crate::ids::model::Names;
impl Default for Names {
    fn default() -> Self {
        let mut names = Self::empty();
        #[cfg(thrum_flat)]
        let builtin = std::iter::empty::<&str>();
        #[cfg(not(thrum_flat))]
        let builtin = SoilAsset::MADE.iter().filter_map(|(soil, _)| soil.label());
        for name in builtin {
            names.keep(schema_id(name, &[]), name);
        }
        names
    }
}
