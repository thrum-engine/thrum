//! Check a rule against each enabled or disabled projection it could see.
//! The compiled template itself carries no rule signature or rule state.

use super::{Catalog, Origin, Prepared};
use crate::{Result, definition::column::Column, rule::access::Signature};

impl Catalog {
    pub(crate) fn check_access(&self, name: &str, signature: &Signature) -> Result {
        for node in &self.nodes {
            for disabled in [false, true] {
                if node.contexts & (1 << u8::from(disabled)) != 0 {
                    node.prepared
                        .check_access(name, signature, disabled, node.owner)?;
                }
            }
        }
        Ok(())
    }
}
impl Prepared {
    fn check_access(
        &self,
        name: &str,
        signature: &Signature,
        disabled: bool,
        owner: &str,
    ) -> Result {
        signature.validate_projection(
            name,
            || format!("prefab {owner}"),
            disabled,
            |key| {
                self.fields.iter().any(|field| field.column().key == key)
                    || self.required.iter().any(|column| column.key == key)
                    || key == Column::of::<Origin>().key
            },
        )
    }
}
