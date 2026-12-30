//! Follow Rust module and include edges from resolved library targets. No directory
//! traversal. An include we cannot resolve gives the decision back to Cargo.

use super::resolution;
use crate::{Result, engine::Cargo, fs, metadata::has_kind};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use syn::{Expr, Meta, Token, punctuated::Punctuated, visit::Visit};
mod names;
use names::{Include, Names, literal};

#[derive(PartialEq, Eq)]
pub(crate) struct Sources(Vec<Root>);

#[derive(PartialEq, Eq)]
struct Root {
    manifest: PathBuf,
    libraries: Vec<(PathBuf, bool)>,
    direct: bool,
    build: bool,
}

impl Sources {
    pub(crate) fn new(cargo: &Cargo<'_>, precompiled: bool) -> Result<Self> {
        let rules = cargo.rules_package()?.map(|(_, package)| &package["id"]);
        let mut roots = Vec::new();
        for (package, web) in resolution::packages(cargo, precompiled)? {
            let Some(name) = package["manifest_path"].as_str() else {
                continue;
            };
            let manifest = PathBuf::from(name);
            let mut libraries = Vec::new();
            let mut build = false;
            for target in package["targets"].as_array().into_iter().flatten() {
                let script = has_kind(target, "custom-build");
                build |= script;
                if (script
                    || ["lib", "rlib", "proc-macro", "cdylib", "dylib", "staticlib"]
                        .into_iter()
                        .any(|kind| has_kind(target, kind)))
                    && let Some(file) = target["src_path"].as_str()
                {
                    libraries.push((file.into(), web && !script));
                }
            }
            if libraries.is_empty()
                && let Some(root) = manifest.parent()
            {
                libraries.push((root.join("src/lib.rs"), web));
            }
            let direct = package["id"] == cargo.game["id"] || Some(&package["id"]) == rules;
            roots.push(Root {
                manifest,
                libraries,
                direct,
                build,
            });
        }
        Ok(Self(roots))
    }

    pub(crate) fn files(&self) -> BTreeSet<PathBuf> {
        self.walk(None).paths
    }

    pub(super) fn fingerprint(&self, hash: &mut Sha256) -> bool {
        self.walk(Some(hash)).complete
    }

    fn walk<'h>(&self, hash: Option<&'h mut Sha256>) -> Scan<'h> {
        let mut scan = Scan {
            hash,
            paths: BTreeSet::new(),
            complete: true,
            active: BTreeSet::new(),
        };
        for root in &self.0 {
            let Some(folder) = root.manifest.parent() else {
                continue;
            };
            // A build script can read arbitrary files or emit rerun-if-changed.
            if root.build || folder.join("build.rs").is_file() {
                scan.complete = false;
            }
            if !root.direct {
                scan.read(&root.manifest, true);
            }
            for (path, web) in &root.libraries {
                let Some(modules) = path.parent() else {
                    continue;
                };
                scan.module(root, path, modules, *web);
            }
        }
        scan
    }
}

struct Scan<'a> {
    hash: Option<&'a mut Sha256>,
    paths: BTreeSet<PathBuf>,
    active: BTreeSet<PathBuf>,
    complete: bool,
}

impl Scan<'_> {
    fn read(&mut self, path: &Path, fixed: bool) -> Option<Vec<u8>> {
        self.paths.insert(path.to_owned());
        let hash = self.hash.as_deref_mut().filter(|_| fixed);
        let bytes = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    self.complete = false;
                }
                None
            }
        };
        if let Some(hash) = hash {
            hash.update(path.as_os_str().as_encoded_bytes());
            hash.update([0]);
            hash.update(
                bytes
                    .as_ref()
                    .map_or(u64::MAX, |data| data.len() as u64)
                    .to_le_bytes(),
            );
            if let Some(data) = &bytes {
                hash.update(data);
            }
        }
        bytes
    }

    fn module(&mut self, root: &Root, path: &Path, modules: &Path, web: bool) {
        let Some(folder) = root.manifest.parent() else {
            return;
        };
        let fixed = !root.direct
            || !path.starts_with(folder.join("src"))
            || path
                .components()
                .any(|c| c == std::path::Component::ParentDir);
        let Some(bytes) = self.read(path, fixed) else {
            return;
        };
        let Ok(body) = std::str::from_utf8(&bytes) else {
            self.complete = false;
            return;
        };
        if !body.contains("include") && !body.contains("mod") {
            return;
        }
        let Ok(identity) = fs::canonicalize(path) else {
            self.complete = false;
            return;
        };
        if !self.active.insert(identity.clone()) {
            self.complete = false;
            return;
        }
        let parsed = syn::parse_file(body);
        let mut names = Names::default();
        if body.contains("use")
            && body.contains("include")
            && let Ok(file) = &parsed
        {
            names.visit_file(file);
        }
        let mut visitor = Edges {
            scan: self,
            root,
            names: &names,
            file: path,
            modules,
            beside: path.parent().unwrap_or(modules),
            web,
        };
        if let Ok(file) = parsed {
            visitor.visit_file(&file);
        } else if let Ok(expr) = syn::parse_str::<Expr>(body) {
            visitor.visit_expr(&expr);
        } else {
            visitor.scan.complete = false;
        }
        self.active.remove(&identity);
    }
}

struct Edges<'a, 'h> {
    scan: &'a mut Scan<'h>,
    root: &'a Root,
    file: &'a Path,
    names: &'a Names,
    modules: &'a Path,
    // At file scope #[path] is relative to the file. Inside an inline
    // module it is relative to that module's directory. Includes always
    // start from the physical source file.
    beside: &'a Path,
    web: bool,
}

#[derive(Default)]
struct ModulePaths {
    paths: BTreeSet<String>,
    selected: bool,
}

impl Edges<'_, '_> {
    // When a feature or a custom cfg is unknown, visit both alternatives.
    // A definite #[path] rules out the implicit mod.rs and name.rs.
    fn attribute(&mut self, attr: &Meta, paths: &mut ModulePaths, certain: bool) -> Option<()> {
        if attr.path().is_ident("path") {
            let Meta::NameValue(pair) = attr else {
                return None;
            };
            paths
                .paths
                .insert(literal(&pair.value, &self.root.manifest)?);
            paths.selected |= certain;
        } else if attr.path().is_ident("cfg_attr") {
            let Meta::List(args) = attr else {
                return None;
            };
            let mut args = args
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .ok()?
                .into_iter();
            let enabled = resolution::enabled(&args.next()?, self.web);
            if enabled != Some(false) {
                for arg in args {
                    self.attribute(&arg, paths, certain && enabled == Some(true))?;
                }
            }
        } else {
            // A doc on a module can itself read a file.
            self.visit_meta(attr);
        }
        Some(())
    }

    fn child(&mut self, item: &syn::ItemMod, explicit: Option<&str>) {
        let name = item.ident.to_string();
        let name = name.trim_start_matches("r#");
        if let Some((_, items)) = &item.content {
            let modules =
                explicit.map_or_else(|| self.modules.join(name), |path| self.beside.join(path));
            let mut nested = Edges {
                modules: &modules,
                beside: &modules,
                web: self.web,
                scan: &mut *self.scan,
                root: self.root,
                file: self.file,
                names: self.names,
            };
            for inner in items {
                nested.visit_item(inner);
            }
        } else if let Some(path) = explicit {
            let path = self.beside.join(path);
            self.scan.module(
                self.root,
                &path,
                path.parent().unwrap_or(self.beside),
                self.web,
            );
        } else {
            let folder = self.modules.join(name);
            let file = self.modules.join(format!("{name}.rs"));
            let inner = folder.join("mod.rs");
            self.scan.paths.insert(file.clone());
            self.scan.paths.insert(inner.clone());
            self.scan.module(
                self.root,
                if file.is_file() { &file } else { &inner },
                &folder,
                self.web,
            );
        }
    }

    fn nested(&mut self, stream: proc_macro2::TokenStream) {
        use proc_macro2::{TokenStream, TokenTree};
        let tokens: Vec<_> = stream.clone().into_iter().collect();
        if tokens
            .iter()
            .any(|token| matches!(token, TokenTree::Ident(name) if name=="mod"))
        {
            // A macro can choose a different name or directory at expansion.
            // Keep watching any literal children, but leave reuse to Cargo.
            self.scan.complete = false;
            if let Ok(file) = syn::parse2::<syn::File>(stream) {
                self.visit_file(&file);
                return;
            }
        }
        for (i, token) in tokens.iter().enumerate() {
            let TokenTree::Group(group) = token else {
                continue;
            };
            if i >= 2
                && let TokenTree::Ident(name) = &tokens[i - 2]
                && self.names.lookup(name).is_some()
                && let TokenTree::Punct(bang) = &tokens[i - 1]
                && bang.as_char() == '!'
            {
                let call: TokenStream = tokens[i - 2..=i].iter().cloned().collect();
                match syn::parse2::<syn::Macro>(call) {
                    Ok(mac) => self.visit_macro(&mac),
                    Err(_) => self.scan.complete = false,
                }
            } else {
                self.nested(group.stream());
            }
        }
    }
}

impl<'s> Visit<'s> for Edges<'_, '_> {
    fn visit_attribute(&mut self, attr: &'s syn::Attribute) {
        if self
            .attribute(&attr.meta, &mut ModulePaths::default(), true)
            .is_none()
        {
            self.scan.complete = false;
        }
    }

    fn visit_item_mod(&mut self, item: &'s syn::ItemMod) {
        if !self.root.direct
            && item.attrs.iter().any(|attr| {
                attr.path().is_ident("cfg")
                    && attr
                        .parse_args::<syn::Ident>()
                        .is_ok_and(|name| name == "test")
            })
        {
            return;
        }
        let mut paths = ModulePaths::default();
        for attr in &item.attrs {
            if self.attribute(&attr.meta, &mut paths, true).is_none() {
                self.scan.complete = false;
            }
        }
        if !paths.selected {
            self.child(item, None);
        }
        for path in &paths.paths {
            self.child(item, Some(path));
        }
    }

    fn visit_macro(&mut self, mac: &'s syn::Macro) {
        let Some(name) = mac.path.segments.last() else {
            return;
        };
        let Some(include) = self.names.lookup(&name.ident) else {
            // A game often embeds art via another macro, e.g. scenery!(include_bytes!(...)).
            self.nested(mac.tokens.clone());
            return;
        };
        let args = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated);
        let Some(name) = args
            .ok()
            .and_then(|terms| literal(terms.first()?, &self.root.manifest))
        else {
            self.scan.complete = false;
            return;
        };
        let path = self.file.parent().unwrap_or(self.modules).join(name);
        if include == Include::Source {
            self.scan.module(
                self.root,
                &path,
                path.parent().unwrap_or(self.modules),
                self.web,
            );
        } else {
            self.scan.read(&path, true);
        }
    }
}
