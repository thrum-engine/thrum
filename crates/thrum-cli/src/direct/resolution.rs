//! Cargo reports every workspace member. A command only belongs to the graph below this game.
//! Reaching a path dependency never grants a reason to walk the directory containing it.

use crate::{Result, engine::Cargo, source};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Missing or unfamiliar cfg keys are conservative. In particular a dependency on a
/// proc macro's build host must not disappear just because the game is for the web.
pub(super) fn enabled(test: &syn::Meta, web: bool) -> Option<bool> {
    use syn::{Expr, Lit, Meta, Token, punctuated::Punctuated};
    let name = test.path().get_ident()?.to_string();
    let arch = if web {
        "wasm32"
    } else {
        std::env::consts::ARCH
    };
    let os = if web { "unknown" } else { std::env::consts::OS };
    let family = if web {
        "wasm"
    } else {
        std::env::consts::FAMILY
    };
    match test {
        Meta::Path(_) => match name.as_str() {
            "unix" | "windows" => Some(name == family),
            _ => None,
        },
        Meta::NameValue(pair) => {
            let Expr::Lit(literal) = &pair.value else {
                return None;
            };
            let Lit::Str(value) = &literal.lit else {
                return None;
            };
            Some(
                value.value()
                    == match name.as_str() {
                        "target_arch" => arch,
                        "target_os" => os,
                        "target_family" => family,
                        "target_vendor" if matches!(os, "macos" | "ios") => "apple",
                        _ => return None,
                    },
            )
        }
        Meta::List(list) => {
            let terms = list
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .ok()?;
            let mut tests = terms.iter().map(|term| enabled(term, web));
            match name.as_str() {
                "not" => Some(!tests.next()??),
                "cfg" => tests.next()?,
                "any" | "all" => {
                    let any = name == "any";
                    let mut answer = Some(!any);
                    for value in tests {
                        if value == Some(any) {
                            return Some(any);
                        }
                        if value.is_none() {
                            answer = None;
                        }
                    }
                    answer
                }
                _ => None,
            }
        }
    }
}

fn applies(kind: &Value, web: bool) -> bool {
    if kind["kind"] == "dev" {
        return false;
    }
    let Some(target) = kind["target"].as_str() else {
        return true;
    };
    if target.starts_with("cfg(") {
        return syn::parse_str(target)
            .ok()
            .and_then(|test| enabled(&test, web))
            != Some(false);
    }
    if web {
        target == "wasm32-unknown-unknown"
    } else {
        target.starts_with(std::env::consts::ARCH)
            && (target.contains(std::env::consts::OS)
                || (cfg!(target_os = "macos") && target.ends_with("-apple-darwin")))
    }
}

/// Keep host and target visits separate. A crate can be used in both roles.
pub(super) fn packages<'a>(
    cargo: &'a Cargo<'_>,
    precompiled: bool,
) -> Result<Vec<(&'a Value, bool)>> {
    let index = |list: &'a Value| {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["id"].as_str()?, row)))
            .collect::<BTreeMap<_, _>>()
    };
    let packages = index(&cargo.metadata["packages"]);
    let graph = index(&cargo.metadata["resolve"]["nodes"]);
    let mut visit = vec![(
        cargo.game["id"].as_str().ok_or("missing game id")?,
        cargo.web,
    )];
    let mut done = BTreeSet::new();
    let mut local = BTreeMap::new();
    while let Some((id, web)) = visit.pop() {
        if !done.insert((id, web)) {
            continue;
        }
        let Some(&package) = packages.get(id) else {
            continue;
        };
        if precompiled && package["name"] == source::GAME_CRATE {
            continue;
        }
        let web = web
            && !package["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|target| crate::metadata::has_kind(target, "proc-macro"));
        if package["source"].is_null() {
            local.insert((id, web), (package, web));
        }
        let Some(node) = graph.get(id) else { continue };
        if let Some(deps) = node["deps"].as_array() {
            for edge in deps {
                let Some(next) = edge["pkg"].as_str() else {
                    continue;
                };
                let kinds = edge["dep_kinds"].as_array().map_or(&[][..], Vec::as_slice);
                if kinds.is_empty() {
                    visit.push((next, web));
                }
                for kind in kinds.iter().filter(|kind| applies(kind, web)) {
                    visit.push((next, web && kind["kind"] != "build"));
                }
            }
        } else {
            visit.extend(
                node["dependencies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|dep| Some((dep.as_str()?, web))),
            );
        }
    }
    Ok(local.into_values().collect())
}
