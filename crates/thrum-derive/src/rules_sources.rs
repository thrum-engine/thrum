use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};

use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::Item;

const PROFILE: &[u8] = include_bytes!("../support/portable-profile.toml");

pub(super) fn local(module: &Ident) -> TokenStream {
    let expression = || {
        let root = env::args_os()
            .map(PathBuf::from)
            .find(|argument| is_rust_source(argument) && argument.is_file())?;
        let root = root.canonicalize().ok()?;
        let text = fs::read_to_string(&root).ok()?;
        let (root, (inline, body)) = match inline_module(&text, module) {
            Some(found) => (root, found),
            None => included(&root, &text)?.into_iter().find_map(|file| {
                let text = fs::read_to_string(&file).ok()?;
                Some((file, inline_module(&text, module)?))
            })?,
        };
        let directory = root.parent()?;
        let mut files = BTreeMap::new();
        if inline {
            files.insert("lib.rs".to_owned(), body.into_bytes());
        } else {
            collect(directory, &directory.join("rules"), &mut files).ok()?;
            let source = directory.join("rules.rs");
            if source.is_file() {
                files.insert("rules.rs".to_owned(), fs::read(source).ok()?);
            } else if !files.contains_key("rules/mod.rs") {
                return None;
            }
        }
        let tracked = if inline {
            Vec::new()
        } else {
            files.keys().map(|path| directory.join(path)).collect()
        };
        Some(fingerprint(&files, &tracked))
    };
    expression().unwrap_or_else(|| {
        quote!((
            ::core::option::Option::None,
            ::core::option::Option::None,
            ::core::option::Option::None,
            ::core::option::Option::None
        ))
    })
}

/// The files that a program takes whole with `include!("...")`, one of which may be the game.
fn included(root: &Path, source: &str) -> Option<Vec<PathBuf>> {
    let directory = root.parent()?;
    let items = parse(source)?.items.into_iter();
    Some(
        items
            .filter_map(|item| match item {
                Item::Macro(item) if item.mac.path.is_ident("include") => {
                    let file: syn::LitStr = item.mac.parse_body().ok()?;
                    directory.join(file.value()).canonicalize().ok()
                }
                _ => None,
            })
            .collect(),
    )
}

// syn normally delegates tokenization to the compiler in a proc macro. The
// fallback lexer gives this separately read file byte offsets on stable Rust.
fn parse(source: &str) -> Option<syn::File> {
    proc_macro2::fallback::force();
    let parsed = syn::parse_file(source);
    proc_macro2::fallback::unforce();
    parsed.ok()
}

fn inline_module(source: &str, name: &Ident) -> Option<(bool, String)> {
    let name = name.to_string();
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let source = if source.starts_with("#!") && !source[2..].trim_start().starts_with('[') {
        source.find('\n').map_or("", |newline| &source[newline..])
    } else {
        source
    };
    let mut modules = parse(source)?.items.into_iter().filter_map(|item| {
        let Item::Mod(module) = item else {
            return None;
        };
        (module.ident == name.as_str()).then_some(module)
    });
    let module = modules.next()?;
    // The checker lifts the unadorned declaration. Give no digest to an
    // alternative declaration or an attribute that can select another body.
    if modules.next().is_some()
        || module.attrs.iter().any(|attr| {
            !["doc", "deprecated", "warn", "deny", "forbid"]
                .iter()
                .any(|name| attr.path().is_ident(name))
        })
    {
        return None;
    }
    Some(match module.content {
        Some((brace, _)) => (
            true,
            source[brace.span.open().byte_range().end..brace.span.close().byte_range().start]
                .to_owned(),
        ),
        None => (false, String::new()),
    })
}

pub(super) fn dependency(root: &Path) -> io::Result<TokenStream> {
    let directory = root
        .parent()
        .ok_or(io::Error::other("missing rules directory"))?;
    let mut files = BTreeMap::new();
    collect(directory, directory, &mut files)?;
    let tracked = files
        .keys()
        .map(|path| directory.join(path))
        .collect::<Vec<_>>();
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(io::Error::other("missing rules library filename"))?;
    if name != "lib.rs"
        && let Some(bytes) = files.remove(name)
    {
        files.insert("lib.rs".to_owned(), bytes);
    }
    Ok(fingerprint(&files, &tracked))
}

/// The names that the crate's source gives its layers, as `Layer::new("walls")` writes them.
pub(super) fn layers() -> TokenStream {
    let root = env::args_os()
        .map(PathBuf::from)
        .find(|argument| is_rust_source(argument) && argument.is_file());
    let mut files = BTreeMap::new();
    // What can't be read has no names to give, and the compiler says what else is wrong with it.
    if let Some(root) = root {
        match root.parent() {
            Some(source) if source.ends_with("src") => drop(collect(source, source, &mut files)),
            // A program of one file may lie among anything.
            _ => drop(fs::read(&root).map(|text| files.insert(String::new(), text))),
        }
    }
    let names = files.values().flat_map(|text| layers_of(text));
    let names: BTreeSet<_> = names.collect();
    quote!(&[#(#names),*])
}

fn layers_of(text: &[u8]) -> Vec<String> {
    const MADE: &str = "Layer::new(";
    let text = String::from_utf8_lossy(text);
    let made = text.split(MADE).skip(1).filter_map(|rest| {
        let rest = rest.trim_start().strip_prefix('"')?;
        let (name, _) = rest.split_once('"')?;
        (!name.contains(['\\', '\n'])).then(|| name.to_owned())
    });
    made.collect()
}

fn is_rust_source(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "rs")
}

fn collect(
    directory: &Path,
    folder: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> io::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect(directory, &path, files)?;
        } else if is_rust_source(&path) && path.is_file() {
            let relative = path.strip_prefix(directory).map_err(io::Error::other)?;
            let name = relative
                .to_str()
                .ok_or(io::Error::other("non-UTF-8 rules filename"))?
                .replace(std::path::MAIN_SEPARATOR, "/");
            files.insert(name, fs::read(path)?);
        }
    }
    Ok(())
}

/// The checked rules supply the complete set of files. A write to the level
/// can be spelled as a method, a qualified function or a value passed to a
/// helper. Inspect compiler tokens, including macro arguments, without running
/// those rules. Keep the renderer for unreadable or further included source.
fn declares_water(input: TokenStream) -> bool {
    use proc_macro2::TokenTree;
    input.into_iter().any(|token| match token {
        TokenTree::Group(group) => declares_water(group.stream()),
        TokenTree::Ident(name) => matches!(
            name.to_string().trim_start_matches("r#"),
            "pour" | "Water" | "include"
        ),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

fn fingerprint(files: &BTreeMap<String, Vec<u8>>, tracked: &[PathBuf]) -> TokenStream {
    proc_macro2::fallback::force();
    let thrum_build_id::rules::Fingerprint { source, tokens } =
        thrum_build_id::rules::fingerprint(PROFILE, files);
    let water = files.values().any(|file| {
        std::str::from_utf8(file)
            .ok()
            .and_then(|code| code.parse().ok())
            .is_none_or(declares_water)
    });
    proc_macro2::fallback::unforce();
    let tracked = tracked.iter().map(|path| path.to_string_lossy());
    // Only the CLI's selected dev game has a required game() entry.
    // The dependency crate, examples and standalone SDK users need none.
    let entry = if env::var_os("THRUM_DEV_GAME_ENTRY")
        .is_some_and(|path| Some(path) == env::var_os("CARGO_MANIFEST_DIR"))
    {
        let start = (env::var_os("THRUM_DEV_WEB_LIBRARY").is_some()).then(|| {
            quote! {
                #[cfg(target_arch="wasm32")]
                use ::thrum::__derive::WebBinding as __thrum_web;
                #[cfg(target_arch="wasm32")]
                #[__thrum_web::prelude::wasm_bindgen(start, wasm_bindgen = __thrum_web)]
                pub fn __thrum_start() -> ::core::result::Result<(), __thrum_web::JsValue> {
                    ::thrum::__derive::made(crate::game)
                        .and_then(|game| game.run())
                        .map_err(|why| __thrum_web::JsValue::from_str(&why.to_string()))
                }
            }
        });
        quote!({
            // Make the selected development game dirty when an editor
            // copies new source over a file with its old modification time.
            const _: ::core::option::Option<&str> = ::core::option_env!("THRUM_DEV_GAME_CODE");
            #start
            ::core::option::Option::Some(crate::game as fn() -> _)
        })
    } else {
        quote!(::core::option::Option::None)
    };
    quote!({
        const _: ::core::option::Option<&str> = ::core::option_env!("THRUM_DEV_GAME_ENTRY");
        const _: ::core::option::Option<&str> = ::core::option_env!("THRUM_DEV_WEB_LIBRARY");
        #(const _: &[u8] = ::core::include_bytes!(#tracked);)*
        (::core::option::Option::Some(#source),::core::option::Option::Some(#tokens),#entry,::core::option::Option::Some(#water))
    })
}

#[cfg(test)]
mod tests {
    use super::declares_water;

    #[test]
    fn declarations_include_nested_rules_and_aliases_without_treating_comments_as_code() {
        for code in [
            "mod side { fn later() { level.pour(lake) } }",
            "use thrum::Water as W;",
            "let write = LevelMut3d::r#pour;",
            "map!(|ground| ground.pour(content.lake))",
            "include!(\"rules.rs\");",
        ] {
            assert!(declares_water(code.parse().expect("Rust tokens")), "{code}");
        }
        let dry = r#"fn walls(level: LevelMut3d) { level.plant(oak); say("Water"); } // .pour(...)
        "#;
        assert!(!declares_water(dry.parse().expect("Rust tokens")));
    }
}
