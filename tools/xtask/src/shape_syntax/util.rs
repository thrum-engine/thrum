//! Small syntax-tree attribute and identifier helpers shared across `shape_syntax`.

use syn::{Attribute, Ident, Meta, Token, punctuated::Punctuated};

type Arguments = Punctuated<Meta, Token![,]>;

pub(super) fn condition(meta: &Meta) -> Option<bool> {
    if meta.path().is_ident("test") {
        return Some(false);
    }
    let Meta::List(list) = meta else { return None };
    let args = list.parse_args_with(Arguments::parse_terminated).ok()?;
    if list.path.is_ident("not") {
        return condition(args.first()?).map(|v| !v);
    }
    let all = list.path.is_ident("all");
    if !all && !list.path.is_ident("any") {
        return None;
    }
    let mut result = Some(all);
    for term in args {
        match condition(&term) {
            Some(value) if value != all => return Some(value),
            None => result = None,
            _ => {}
        }
    }
    result
}

pub(super) fn absent(attr: &Meta) -> bool {
    if attr.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = attr else { return false };
    if list.path.is_ident("cfg") {
        return list.parse_args::<Meta>().ok().as_ref().and_then(condition) == Some(false);
    }
    if list.path.is_ident("cfg_attr")
        && let Ok(args) = list.parse_args_with(Arguments::parse_terminated)
    {
        return args.first().and_then(condition) == Some(true) && args.iter().skip(1).any(absent);
    }
    false
}

pub(super) fn production(attrs: &[Attribute]) -> bool {
    !attrs.iter().any(|a| absent(&a.meta))
}

pub(super) fn name(id: &Ident) -> String {
    id.to_string().trim_start_matches("r#").to_owned()
}

pub(super) fn path(p: &syn::Path) -> String {
    p.segments
        .iter()
        .map(|s| name(&s.ident))
        .collect::<Vec<_>>()
        .join("::")
}
