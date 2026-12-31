//! Root items of this source file. Examples, block locals and trait methods
//! cannot establish a contributor route to an owner or its constructor.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use syn::{Fields, ImplItem, Item, Type, Visibility, spanned::Spanned};

use super::util::{name, path, production};

pub(super) fn in_file(file: &syn::File) -> Value {
    let mut records = BTreeMap::<String, Vec<usize>>::new();
    let mut methods = BTreeSet::new();
    for item in &file.items {
        match item {
            Item::Struct(record)
                if production(&record.attrs) && matches!(record.fields, Fields::Named(_)) =>
            {
                let lines = records.entry(name(&record.ident)).or_default();
                for field in &record.fields {
                    let wide = match &field.vis {
                        Visibility::Inherited => false,
                        Visibility::Restricted(restriction) => !restriction.path.is_ident("self"),
                        Visibility::Public(_) => true,
                    };
                    if wide && production(&field.attrs) {
                        lines.push(field.vis.span().start().line);
                    }
                }
            }
            Item::Impl(block) if block.trait_.is_none() && production(&block.attrs) => {
                let Type::Path(ty) = &*block.self_ty else {
                    continue;
                };
                if ty.qself.is_some() {
                    continue;
                }
                let owner = path(&ty.path);
                for method in &block.items {
                    if let ImplItem::Fn(function) = method
                        && production(&function.attrs)
                    {
                        methods.insert(format!("{owner}::{}", name(&function.sig.ident)));
                    }
                }
            }
            _ => {}
        }
    }
    json!({"records":records, "methods":methods})
}
