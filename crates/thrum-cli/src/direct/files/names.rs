//! Ordinary ways Rust refers to an include within one source file.
//! Token expansion and computed paths belong to the compiler.

use super::Root;
use std::collections::BTreeMap;
use syn::{Expr, Lit, Token, ext::IdentExt as _, punctuated::Punctuated, visit::Visit};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Include {
    Source,
    Data,
}

// A use can follow the call, appear inside a group or expose the name
// through a local module. Gather the names before following any calls.
#[derive(Default)]
pub(super) struct Names(BTreeMap<String, Include>);

impl Names {
    pub(super) fn lookup(&self, name: &syn::Ident) -> Option<Include> {
        match name.unraw().to_string().as_str() {
            "include" => Some(Include::Source),
            "include_bytes" | "include_str" => Some(Include::Data),
            name => self.0.get(name).copied(),
        }
    }
}

impl<'s> Visit<'s> for Names {
    fn visit_use_rename(&mut self, rename: &'s syn::UseRename) {
        if let Some(kind) = self.lookup(&rename.ident) {
            let item = self
                .0
                .entry(rename.rename.unraw().to_string())
                .or_insert(kind);
            // With both bindings in the file, follow a possible source's
            // own children as well as reading the file itself.
            if kind == Include::Source {
                *item = kind;
            }
        }
    }
}

pub(super) fn literal(expr: &Expr, root: &Root) -> Option<String> {
    match expr {
        Expr::Lit(expression) => match &expression.lit {
            Lit::Str(value) => Some(value.value()),
            _ => None,
        },
        Expr::Macro(expr) if expr.mac.path.is_ident("stringify") => {
            Some(expr.mac.parse_body::<syn::Ident>().ok()?.to_string())
        }
        Expr::Macro(expr) if expr.mac.path.is_ident("concat") => {
            let parts = expr
                .mac
                .parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
                .ok()?;
            parts.iter().map(|part| literal(part, root)).collect()
        }
        Expr::Macro(expr) if expr.mac.path.is_ident("env") => {
            let key = expr.mac.parse_body::<syn::LitStr>().ok()?.value();
            match key.as_str() {
                "CARGO_MANIFEST_DIR" => Some(root.manifest.parent()?.to_str()?.to_owned()),
                "CARGO_MANIFEST_PATH" => Some(root.manifest.to_str()?.to_owned()),
                _ => None,
            }
        }
        _ => None,
    }
}
