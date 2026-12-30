//! Which sources are rules, and the identities a checked game puts in its recordings.

use crate::{Result, catalog, fs, source};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use syn::{Attribute, Item, spanned::Spanned as _};
use thrum_build_id::rules::fingerprint;

pub(super) const PROFILE: &[u8] = include_bytes!("../../support/portable-profile.toml");

pub(super) fn validate_package(package: &Value) -> Result<()> {
    if package["features"]
        .as_object()
        .is_some_and(|features| !features.is_empty())
    {
        return Err("a rules package cannot declare features".into());
    }
    if package["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|dep| {
            let whole = dep["uses_default_features"] == true
                || dep["features"]
                    .as_array()
                    .is_some_and(|features| !features.is_empty());
            !source::is_sdk(&dep["name"])
                || !dep["kind"].is_null()
                || dep["name"] == source::SDK && whole
        })
    {
        return Err("the rules package depends on thrum alone".into());
    }
    Ok(())
}

/// The Rust in `source`, which came from `path`, or the place in it that nothing can read.
pub(super) fn parsed(path: &Path, source: &str) -> Result<syn::File> {
    syn::parse_file(source).map_err(|error| {
        let at = error.span().start();
        let place = format!("{}:{}:{}", path.display(), at.line, at.column + 1);
        // What the parser says of a bracket is about itself.
        let why = match error.to_string().as_str() {
            "cannot parse string into token stream" => {
                "a bracket or a quote here has no partner".to_owned()
            }
            why => why.to_owned(),
        };
        format!("{place}: {why}").into()
    })
}

pub(super) fn read_local(
    root: &Path,
    source: &str,
    files: &mut BTreeMap<String, String>,
    digest_files: &mut BTreeMap<String, String>,
) -> Result<bool> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let parsed = parsed(root, source)?;
    let expanded_root = parsed.items.iter().any(root_can_expand);
    let mut modules = parsed.items.iter().filter_map(|item| match item {
        Item::Mod(module) if module.ident == "rules" => Some(module),
        _ => None,
    });
    let module = modules.next().ok_or_else(|| {
        format!(
            "{}: define mod rules in the game and add .add(rules_module!(crate::rules)).",
            root.display()
        )
    })?;
    if modules.next().is_some() {
        return Err(format!("{}: declare one rules module", root.display()).into());
    }
    if module.attrs.iter().any(|attr| {
        !["doc", "deprecated", "warn", "deny", "forbid"]
            .iter()
            .any(|name| attr.path().is_ident(name))
    }) {
        return Err(format!(
            "{}:{}: attributes cannot change the rules declaration",
            root.display(),
            module.span().start().line
        )
        .into());
    }
    for item in &parsed.items {
        let name = match item {
            Item::Fn(item) => &item.sig.ident,
            Item::Const(item) => &item.ident,
            Item::Static(item) => &item.ident,
            _ => continue,
        };
        if name == "rules" {
            return Err(format!(
                "{}:{}: root item rules conflicts with the rules module. Give it another name.",
                root.display(),
                name.span().start().line
            )
            .into());
        }
    }
    if let Some((brace, _)) = &module.content {
        let start = brace.span.open().byte_range().end;
        let end = brace.span.close().byte_range().start;
        let line = brace.span.open().end().line;
        let body = &source[start..end];
        digest_files.insert("lib.rs".to_owned(), body.to_owned());
        files.insert(
            "lib.rs".to_owned(),
            format!("pub mod rules {{{}{body}}}", "\n".repeat(line - 1)),
        );
    } else {
        let directory = root.parent().ok_or("game source has no folder")?;
        read_sources(directory, &directory.join("rules"), files)?;
        if let Ok(bytes) = fs::read_to_string(directory.join("rules.rs")) {
            files.insert("rules.rs".to_owned(), bytes);
        } else if !files.contains_key("rules/mod.rs") {
            return Err(format!(
                "{}: define mod rules in rules.rs or rules/mod.rs",
                root.display()
            )
            .into());
        }
        digest_files.clone_from(files);
        files.insert("lib.rs".to_owned(), "pub mod rules;\n".to_owned());
    }
    Ok(expanded_root)
}

/// The identity that a game compiled from these saved rules records in its runs, read from the files
/// alone. `library` is the root of the crate that holds them, and `package` says that it is a
/// package of rules.
pub(crate) fn saved_identity(library: &Path, package: bool) -> Result<String> {
    let mut selected = BTreeMap::new();
    if package {
        let folder = library.parent().ok_or("rules target has no folder")?;
        read_sources(folder, folder, &mut selected)?;
    } else {
        read_local(
            library,
            &fs::read_to_string(library)?,
            &mut BTreeMap::new(),
            &mut selected,
        )?;
    }
    Ok(source_identity(&selected))
}

// Trust built-ins and the SDK's inert derives. An arbitrary derive or
// attribute can introduce root items, just like a macro invocation.
fn passive(attr: &Attribute) -> bool {
    let path = attr.path();
    if path.is_ident("derive") {
        return attr
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|paths| {
                paths.iter().all(|derive| {
                    let Some(last) = derive.segments.last() else {
                        return false;
                    };
                    let name = last.ident.to_string();
                    let prefix = derive.segments.first().map(|s| s.ident.to_string());
                    let own = derive.segments.len() == 1
                        || derive.segments.len() == 2 && prefix.as_deref() == Some("thrum");
                    own && matches!(
                        name.as_str(),
                        "Clone"
                            | "Copy"
                            | "Debug"
                            | "Default"
                            | "PartialEq"
                            | "Eq"
                            | "PartialOrd"
                            | "Ord"
                            | "Hash"
                            | "Data"
                            | "Component"
                            | "Resource"
                            | "Save"
                            | "Event"
                            | "Command"
                            | "Scene"
                            | "Phase"
                            | "Actions"
                            | "LocalActions"
                            | "Params"
                            | "Content"
                            | "Settings"
                    )
                })
            });
    }
    [
        "doc",
        "allow",
        "warn",
        "deny",
        "forbid",
        "expect",
        "deprecated",
        "cfg",
        "repr",
        "non_exhaustive",
        "inline",
        "cold",
        "must_use",
        "test",
        "ignore",
        "should_panic",
        "track_caller",
        "automatically_derived",
        "path",
        "params",
        "content",
        "save",
        "data",
        "context",
    ]
    .iter()
    .any(|name| path.is_ident(name))
}
fn known_macro(path: &syn::Path) -> bool {
    let from = |name: &str| {
        path.segments.len() == 1 || path.segments.len() == 2 && path.segments[0].ident == name
    };
    path.segments
        .last()
        .is_some_and(|last| match last.ident.to_string().as_str() {
            "prefabs" | "ids" | "rules_module" => from("thrum"),
            "thread_local" => from("std"),
            _ => false,
        })
}

fn root_can_expand(item: &Item) -> bool {
    let attrs = match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        Item::Macro(item) if item.ident.is_none() && known_macro(&item.mac.path) => &item.attrs,
        // An invocation, or syntax syn doesn't recognise, needs the compiler.
        _ => return true,
    };
    attrs.iter().any(|attr| !passive(attr))
}

pub(super) fn read_sources(
    root: &Path,
    folder: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<()> {
    for path in catalog::files(folder)?
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
    {
        let relative = path
            .strip_prefix(root)?
            .to_str()
            .ok_or("non-UTF-8 rules file")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        out.insert(relative, fs::read_to_string(path)?);
    }
    Ok(())
}

pub(super) fn digest(files: &BTreeMap<String, String>) -> String {
    fingerprint(PROFILE, files).tokens
}

pub(super) fn source_identity(files: &BTreeMap<String, String>) -> String {
    fingerprint(PROFILE, files).source
}

pub(super) fn source_path(root: &Path, name: &str) -> PathBuf {
    if name == "lib.rs" {
        root.to_owned()
    } else {
        root.with_file_name(name)
    }
}
