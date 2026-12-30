//! Syntax facts for the repository guard. Parse source before any feature selection. Only a
//! positive test requirement can keep a dependency out of a production build on every target.
//! Policy and cross-file name resolution live in scripts/rust_imports.py.

mod declarations;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, Write},
};

use proc_macro2::{Ident, TokenStream, TokenTree};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use syn::{
    Attribute, Expr, ImplItem, Item, Meta, Token, TraitItem, UseTree, Visibility,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{self, Visit},
};

/// Read one JSON source string per line. The caller checks the parser identity before using
/// any results. This also covers a direct Python invocation with a stale xtask binary.
pub(super) fn run() -> crate::TaskResult {
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "{:x}",
        Sha256::new()
            .chain_update(include_bytes!("shape_syntax.rs"))
            .chain_update(include_bytes!("shape_syntax/declarations.rs"))
            .finalize()
    )?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        // A caller running many small checks can request the complete replies so far.
        if line.is_empty() {
            out.flush()?;
            continue;
        }
        let source: String = serde_json::from_str(&line)?;
        let facts = parse(&source)
            .unwrap_or_else(|e| json!({"error": e.to_string(), "line":e.span().start().line}));
        serde_json::to_writer(&mut out, &facts)?;
        writeln!(out)?;
    }
    Ok(())
}

fn parse(source: &str) -> syn::Result<Value> {
    let mut files = SourceFiles::default();
    let mut declarations = Value::Null;
    let scopes = match syn::parse_file(source) {
        Ok(file) => {
            let mut scanner = Scanner::default();
            // Cargo source reachability includes test configurations. Production
            // dependencies below have their own positive test predicate.
            files.visit_file(&file);
            if production(&file.attrs) {
                declarations = declarations::in_file(&file);
                scanner.visit_file(&file);
                scanner.finish();
            }
            scanner.finished
        }
        // Some shape controls consist of just a statement or an expression.
        Err(err) => {
            let block =
                syn::parse_str::<syn::Block>(&format!("{{{source}\n}}")).map_err(|_| err)?;
            let mut scanner = Scanner::default();
            scanner.visit_block(&block);
            scanner.finish();
            scanner.finished
        }
    };
    Ok(json!({"scopes":scopes, "files":files.links, "declarations":declarations}))
}

/// Each declaration gives the top-level module selected by a long-test filter,
/// the directory relative to which Rust resolves it, and its literal path.
/// Keep every platform's cfg_attr paths as well as a possible default.
#[derive(Default)]
struct SourceFiles {
    outer: Option<String>,
    directory: String,
    links: Vec<Value>,
}

impl<'a> Visit<'a> for SourceFiles {
    fn visit_attribute(&mut self, _: &'a Attribute) {}

    fn visit_macro(&mut self, call: &'a syn::Macro) {
        if call.path.is_ident("include")
            && let Ok(path) = call.parse_body::<syn::LitStr>()
        {
            self.links
                .push(json!([self.outer, "include", path.value()]));
        }
    }

    fn visit_item_mod(&mut self, child: &'a syn::ItemMod) {
        let ident = name(&child.ident);
        let outer = self.outer.clone();
        let directory = self.directory.clone();
        let relative = if outer.is_some() { "inline" } else { "path" };
        self.outer.get_or_insert_with(|| ident.clone());
        let mut paths = Vec::new();
        for attr in &child.attrs {
            literal_paths(&attr.meta, true, &mut |path, _| paths.push(path));
        }
        let default = !child.attrs.iter().any(|a| a.path().is_ident("path"));
        if let Some((_, body)) = &child.content {
            if default {
                paths.push(ident);
            }
            for path in paths {
                self.directory = format!("{directory}{path}/");
                for item in body {
                    self.visit_item(item);
                }
            }
        } else {
            for path in paths {
                self.links
                    .push(json!([self.outer, relative, format!("{directory}{path}")]));
            }
            if default {
                self.links
                    .push(json!([self.outer, "module", format!("{directory}{ident}")]));
            }
        }
        self.directory = directory;
        self.outer = outer;
    }
}

/// Cargo needs every choice. Runtime checks also need to know whether a
/// choice can be active when cfg(test) is false.
fn literal_paths(meta: &Meta, live: bool, emit: &mut impl FnMut(String, bool)) {
    if let Meta::NameValue(pair) = meta
        && pair.path.is_ident("path")
        && let Expr::Lit(value) = &pair.value
        && let syn::Lit::Str(path) = &value.lit
    {
        emit(path.value(), live);
    } else if let Meta::List(list) = meta
        && list.path.is_ident("cfg_attr")
        && let Ok(args) = list.parse_args_with(Arguments::parse_terminated)
    {
        let live = live && args.first().and_then(condition) != Some(false);
        for arg in args.iter().skip(1) {
            literal_paths(arg, live, emit);
        }
    }
}

type Arguments = Punctuated<Meta, Token![,]>;

/// True/false when forced by test=false, unknown for everything platform or feature specific.
fn condition(meta: &Meta) -> Option<bool> {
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

fn absent(attr: &Meta) -> bool {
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

fn production(attrs: &[Attribute]) -> bool {
    !attrs.iter().any(|a| absent(&a.meta))
}

// syn deliberately exposes attributes on each syntax variant separately.
macro_rules! attrs {
    ($node:ident, $kind:ident, $($variant:ident),+) => {
        match $node {
            $($kind::$variant(item) => &item.attrs[..],)+
            _ => &[],
        }
    };
}

fn name(id: &Ident) -> String {
    id.to_string().trim_start_matches("r#").to_owned()
}

fn path(p: &syn::Path) -> String {
    p.segments
        .iter()
        .map(|s| name(&s.ident))
        .collect::<Vec<_>>()
        .join("::")
}

/// Rust block imports and item definitions shadow module names and end at
/// their closing brace. Keep a tree only where a block declares an item.
#[derive(Default)]
struct Bindings {
    definitions: BTreeSet<String>,
    imports: Vec<(usize, String, String, bool)>,
    paths: BTreeMap<String, usize>,
    nested: Vec<Self>,
}

impl Bindings {
    fn lexical(&self) -> Value {
        let nested = self.nested.iter().map(Self::lexical).collect::<Vec<_>>();
        json!({"definitions":self.definitions, "imports":self.imports,
               "paths":self.paths, "nested":nested})
    }

    /// The dependency graph still consumes every edge in the module.
    fn collect(&mut self, inner: Self) {
        self.imports.extend(inner.imports);
        for (text, line) in inner.paths {
            self.paths
                .entry(text)
                .and_modify(|l| *l = (*l).min(line))
                .or_insert(line);
        }
        for child in inner.nested {
            self.collect(child);
        }
    }
}

#[derive(Default)]
struct Module {
    scope: Vec<String>,
    line: usize,
    children: BTreeMap<String, bool>,
    external: BTreeMap<String, bool>,
    crate_names: Vec<String>,
    path_modules: Vec<(String, String, bool)>,
    redirected: Vec<usize>,
    bindings: Bindings,
    types: BTreeMap<String, usize>,
    readers: BTreeMap<String, BTreeMap<String, usize>>,
    aliases: Vec<(String, Vec<String>, Vec<String>)>,
    choices: Vec<(String, bool)>,
    statics: Vec<(usize, String, bool, Vec<String>)>,
    fields: Vec<(String, Vec<String>)>,
    stores: BTreeSet<String>,
    macros: Vec<(String, usize)>,
    updates: Vec<(usize, String)>,
    codecs: Vec<(usize, String, String, Vec<String>)>,
    schemas: Vec<(usize, String)>,
    schema_sources: Vec<(usize, String)>,
    layers: Vec<(usize, String)>,
}

impl Module {
    fn stored<'a>(&mut self, id: &Ident, fields: impl Iterator<Item = &'a syn::Field>) {
        let types: Vec<_> = fields
            .filter(|f| production(&f.attrs))
            .flat_map(|f| stored_names(&f.ty))
            .collect();
        if !types.is_empty() {
            self.fields.push((name(id), types));
        }
    }

    fn layer(&mut self, id: &Ident) {
        if id == "synthetic" || id == "atmosphere" {
            self.layers.push((id.span().start().line, name(id)));
        }
    }

    fn import(&mut self, tree: &UseTree, prefix: &str, public: bool) {
        let (id, local) = match tree {
            UseTree::Group(g) => {
                for entry in &g.items {
                    self.import(entry, prefix, public);
                }
                return;
            }
            UseTree::Path(p) => {
                self.layer(&p.ident);
                self.import(&p.tree, &format!("{prefix}{}::", name(&p.ident)), public);
                return;
            }
            UseTree::Glob(g) => {
                self.bindings.imports.push((
                    g.star_token.span.start().line,
                    prefix.trim_end_matches("::").into(),
                    "*".into(),
                    public,
                ));
                return;
            }
            UseTree::Name(n) => (&n.ident, None),
            UseTree::Rename(r) => (&r.ident, Some(name(&r.rename))),
        };
        self.layer(id);
        let full = if id == "self" && !prefix.is_empty() {
            prefix.trim_end_matches("::").to_owned()
        } else {
            format!("{prefix}{}", name(id))
        };
        let local = local.unwrap_or_else(|| full.rsplit("::").next().unwrap_or("").into());
        self.bindings
            .imports
            .push((id.span().start().line, full, local, public));
    }

    // Keep std paths. A fully qualified clock can be the only reference
    // inside a module selected by a parent on another target.
    fn reference(&mut self, mut text: String, line: usize, absolute: bool) {
        if text.ends_with("::type_name")
            || text.ends_with("::module_path")
            || !(text.starts_with("core::") || text.starts_with("alloc::"))
        {
            if absolute {
                text.insert_str(0, "::");
            }
            self.bindings.paths.entry(text).or_insert(line);
        }
    }

    /// The arguments and bodies of a macro are tokens. Follow written paths there, including
    /// $crate, without pretending to know what a procedural macro might generate.
    fn tokens(&mut self, stream: TokenStream) -> bool {
        let mut initializes_cell = false;
        let tokens: Vec<_> = stream.into_iter().collect();
        let mut i = 0;
        while let Some(t) = tokens.get(i) {
            // As in visit_visibility, a restriction grants access without
            // reading an item. Only skip the two tokens syn recognizes.
            if let [TokenTree::Ident(word), TokenTree::Group(_), ..] = &tokens[i..]
                && word == "pub"
                && matches!(
                    syn::parse2(tokens[i..i + 2].iter().cloned().collect()),
                    Ok(Visibility::Restricted(_))
                )
            {
                i += 2;
                continue;
            }
            if let TokenTree::Group(group) = t {
                initializes_cell |= self.tokens(group.stream());
            }
            if let TokenTree::Ident(id) = t {
                let absolute = matches!(&tokens[..i],
                    [.., TokenTree::Punct(a), TokenTree::Punct(b)]
                        if a.as_char() == ':' && b.as_char() == ':');
                let mut text = name(id);
                let line = id.span().start().line;
                while let [
                    TokenTree::Punct(a),
                    TokenTree::Punct(b),
                    TokenTree::Ident(segment),
                    ..,
                ] = &tokens[i + 1..]
                    && a.as_char() == ':'
                    && b.as_char() == ':'
                {
                    text.push_str("::");
                    text.push_str(&name(segment));
                    i += 3;
                }
                if matches!(tokens.get(i+1), Some(TokenTree::Punct(mark)) if mark.as_char() == '!')
                {
                    self.macros.push((text.clone(), line));
                }
                initializes_cell |=
                    matches!(tokens.get(i), Some(TokenTree::Ident(last)) if initializes(last));
                self.reference(text, line, absolute);
            }
            i += 1;
        }
        initializes_cell
    }
}

/// A process cell may cache an immutable calculation. The first caller's folder, match
/// or service belongs to that caller. Follow inputs through local bindings on the way
/// to an initializer, leaving the resolution of the destination to the crate scan.
#[derive(Clone, Default)]
struct Inputs<'a> {
    arguments: Vec<&'a syn::Pat>,
    receiver: bool,
    locals: Vec<(&'a syn::Pat, &'a Expr)>,
}

#[derive(Default)]
struct Reads(BTreeSet<String>);

impl<'a> Visit<'a> for Reads {
    fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
        if let Some(id) = p.path.get_ident() {
            self.0.insert(name(id));
        }
    }

    fn visit_pat_ident(&mut self, pat: &'a syn::PatIdent) {
        self.0.insert(name(&pat.ident));
        visit::visit_pat_ident(self, pat);
    }

    fn visit_block(&mut self, block: &'a syn::Block) {
        // Read backwards so a local shadows the argument only after its initializer.
        let mut inner = Reads::default();
        for stmt in block.stmts.iter().rev() {
            if let syn::Stmt::Local(local) = stmt {
                inner.unbind(&local.pat);
                if let Some(init) = &local.init {
                    inner.visit_expr(&init.expr);
                    if let Some((_, otherwise)) = &init.diverge {
                        inner.visit_expr(otherwise);
                    }
                }
            } else {
                inner.visit_stmt(stmt);
            }
        }
        self.0.extend(inner.0);
    }

    fn visit_expr_closure(&mut self, callback: &'a syn::ExprClosure) {
        let mut inner = Reads::default();
        inner.visit_expr(&callback.body);
        for pat in &callback.inputs {
            inner.unbind(pat);
        }
        self.0.extend(inner.0);
    }

    fn visit_expr_for_loop(&mut self, item: &'a syn::ExprForLoop) {
        self.visit_expr(&item.expr);
        let mut inner = Reads::default();
        inner.visit_block(&item.body);
        inner.unbind(&item.pat);
        self.0.extend(inner.0);
    }

    fn visit_arm(&mut self, arm: &'a syn::Arm) {
        let mut inner = Reads::default();
        if let Some((_, guard)) = &arm.guard {
            inner.visit_expr(guard);
        }
        inner.visit_expr(&arm.body);
        inner.unbind(&arm.pat);
        self.0.extend(inner.0);
    }

    fn visit_macro(&mut self, call: &'a syn::Macro) {
        self.tokens(call.tokens.clone());
    }
}

impl Reads {
    fn unbind(&mut self, pat: &syn::Pat) {
        for id in binding(pat) {
            self.0.remove(&id);
        }
    }

    fn tokens(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Group(g) => self.tokens(g.stream()),
                TokenTree::Ident(id) => {
                    self.0.insert(name(&id));
                }
                TokenTree::Literal(lit) => {
                    // Captured format arguments can occur without a separate identifier.
                    let text = lit.to_string().replace("{{", "");
                    for part in text.split('{').skip(1) {
                        if let Some((id, _)) = part.split_once(['}', ':']) {
                            self.0.insert(id.to_owned());
                        }
                    }
                }
                TokenTree::Punct(_) => {}
            }
        }
    }
}

fn binding(pat: &syn::Pat) -> BTreeSet<String> {
    let mut names = Reads::default();
    names.visit_pat(pat);
    names.0
}

fn destination(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(p) => Some(path(&p.path)),
        Expr::Reference(r) => destination(&r.expr),
        Expr::Unary(u) => destination(&u.expr),
        Expr::Paren(p) => destination(&p.expr),
        Expr::Group(g) => destination(&g.expr),
        Expr::Field(f) => destination(&f.base),
        _ => None,
    }
}

impl Inputs<'_> {
    fn store(&self, receiver: &Expr, value: &Expr) -> Option<String> {
        if !self.receiver && self.arguments.is_empty() {
            return None;
        }
        let mut target = destination(receiver)?;
        let mut reads = Reads::default();
        reads.visit_expr(value);
        for (pat, expr) in self.locals.iter().rev() {
            let names = binding(pat);
            if names.contains(&target) {
                target = destination(expr)?;
            }
            if !reads.0.is_disjoint(&names) {
                reads.0.retain(|name| !names.contains(name));
                reads.visit_expr(expr);
            }
        }
        let captures = self.receiver && reads.0.contains("self")
            || self
                .arguments
                .iter()
                .any(|pat| !reads.0.is_disjoint(&binding(pat)));
        captures.then_some(target)
    }
}

fn initializes(id: &Ident) -> bool {
    id == "set" || id == "try_insert" || id == "get_or_init" || id == "get_or_try_init"
}

#[derive(Default)]
struct Scanner<'a> {
    inputs: Inputs<'a>,
    current: Module,
    finished: Vec<Value>,
    implementation: Option<String>,
    codec: Option<Codec>,
    turn: bool,
}

// Even without a rest pattern, dropping the entire binding would let a
// new field bypass a hand-written codec. Keep the receiver separate from
// the records it consumes. The repository guard resolves aliases and owners.
struct Codec {
    read: bool,
    records: Vec<String>,
}

impl Scanner<'_> {
    fn finish(&mut self) {
        let mut m = std::mem::take(&mut self.current);
        let mut lexical = None;
        if !m.bindings.nested.is_empty() {
            lexical = Some(m.bindings.lexical());
            for group in std::mem::take(&mut m.bindings.nested) {
                m.bindings.collect(group);
            }
            m.bindings.imports.sort_by_key(|row| row.0);
        }
        // A bare identifier can only add to an explicit import edge when it came through a
        // glob. Qualified paths such as child::code() always survive.
        let glob = m
            .bindings
            .imports
            .iter()
            .any(|(_, _, local, _)| local == "*");
        let paths: Vec<_> = m
            .bindings
            .paths
            .into_iter()
            .filter(|(p, _)| glob || p.contains("::"))
            .collect();
        self.finished.push(json!({
            "scope":m.scope, "line": m.line.max(1), "children":m.children, "definitions":m.bindings.definitions,
            "path_modules":m.path_modules,
            "external":m.external, "crate_names":m.crate_names, "redirected":m.redirected,
            "imports":m.bindings.imports, "paths":paths, "lexical":lexical, "types":m.types, "aliases":m.aliases,
            "choices":m.choices,
            "readers":m.readers, "schema_sources":m.schema_sources,
            "fields":m.fields, "stores":m.stores,
            "statics":m.statics, "macros":m.macros, "updates":m.updates,
            "schemas":m.schemas, "layers":m.layers, "codecs":m.codecs,
        }));
    }

    fn update(&mut self, record: &syn::Path, line: usize) {
        let mut target = path(record);
        if target == "Self"
            && let Some(owner) = &self.implementation
        {
            target.clone_from(owner);
        }
        self.current.updates.push((line, target));
    }
}

#[derive(Default)]
struct TypeNames {
    names: Vec<String>,
    stored: bool,
}

impl<'a> Visit<'a> for TypeNames {
    // A callback requires the caller to supply its arguments. It can only hand
    // the reader what it returns. Keep all input types for direct signature checks.
    fn visit_parenthesized_generic_arguments(
        &mut self,
        args: &'a syn::ParenthesizedGenericArguments,
    ) {
        if self.stored {
            self.visit_return_type(&args.output);
        } else {
            visit::visit_parenthesized_generic_arguments(self, args);
        }
    }

    fn visit_type_bare_fn(&mut self, ty: &'a syn::TypeBareFn) {
        if self.stored {
            self.visit_return_type(&ty.output);
        } else {
            visit::visit_type_bare_fn(self, ty);
        }
    }

    fn visit_type_path(&mut self, ty: &'a syn::TypePath) {
        // A unit lock serializes access without holding registry data. Preserve this
        // distinction through a rename of the lock itself.
        let mut text = path(&ty.path);
        if let Some(last) = ty.path.segments.last()
            && let syn::PathArguments::AngleBracketed(args) = &last.arguments
            && let Some(syn::GenericArgument::Type(syn::Type::Tuple(unit))) = args.args.first()
            && unit.elems.is_empty()
        {
            text.push_str("<()>");
        }
        self.names.push(text);
        visit::visit_type_path(self, ty);
    }
}

fn type_names(ty: &syn::Type) -> Vec<String> {
    let mut names = TypeNames::default();
    names.visit_type(ty);
    names.names
}

fn stored_names(ty: &syn::Type) -> Vec<String> {
    let mut names = TypeNames {
        stored: true,
        ..Default::default()
    };
    names.visit_type(ty);
    names.names
}

fn schema(attrs: &[Attribute], vis: &Visibility) -> Option<String> {
    let derived = attrs.iter().any(|a| {
        a.path().is_ident("derive")
            && a.parse_args_with(Arguments::parse_terminated)
                .is_ok_and(|items| {
                    items.iter().any(|m| {
                        m.path().segments.last().is_some_and(|s| {
                            matches!(
                                name(&s.ident).as_str(),
                                "Data"
                                    | "Component"
                                    | "Event"
                                    | "Resource"
                                    | "Phase"
                                    | "Scene"
                                    | "Command"
                                    | "Actions"
                            )
                        })
                    })
                })
    });
    if !derived {
        return None;
    }
    let mut tags = attrs.iter().filter(|a| a.path().is_ident("thrum_schema"));
    if let Some(tag) = tags.next()
        && tags.next().is_none()
        && let Ok(args) =
            tag.parse_args_with(Punctuated::<syn::LitStr, Token![,]>::parse_terminated)
        && args.len() == 2
        && let Some(first) = args.first()
    {
        let value = first.value();
        let parts: Vec<_> = value.split("::").collect();
        if matches!(
            (&parts[..], vis),
            (["thrum", _], Visibility::Public(_))
                | (
                    ["thrum", "__internal", _, _],
                    Visibility::Restricted(_) | Visibility::Inherited
                )
        ) && parts
            .iter()
            .all(|word| !word.is_empty() && word.chars().all(|c| c == '_' || c.is_alphanumeric()))
        {
            return Some(value);
        }
    }
    Some(String::new())
}

fn turn(id: &Ident) -> bool {
    id == "turn" || id == "bot_turn"
}

impl<'a> Visit<'a> for Scanner<'a> {
    fn visit_visibility(&mut self, _: &'a Visibility) {}

    fn visit_attribute(&mut self, _: &'a Attribute) {}

    fn visit_item(&mut self, node: &'a Item) {
        let attrs = attrs!(
            node,
            Item,
            Const,
            Enum,
            ExternCrate,
            Fn,
            ForeignMod,
            Impl,
            Macro,
            Mod,
            Static,
            Struct,
            Trait,
            TraitAlias,
            Type,
            Union,
            Use
        );
        let enabled = production(attrs);
        if let Item::Mod(m) = node {
            let child = name(&m.ident);
            *self.current.children.entry(child.clone()).or_default() |= enabled;
            if m.content.is_none() {
                *self.current.external.entry(child.clone()).or_default() |= enabled;
            }
            for attr in &m.attrs {
                let mut redirected = false;
                literal_paths(&attr.meta, enabled, &mut |path, live| {
                    redirected = true;
                    if m.content.is_none() {
                        self.current.path_modules.push((child.clone(), path, live));
                    }
                });
                if redirected && enabled && attr.path().is_ident("cfg_attr") {
                    self.current.redirected.push(attr.span().start().line);
                }
            }
            if enabled && let Some((_, body)) = &m.content {
                let mut scope = self.current.scope.clone();
                scope.push(child);
                let parent = std::mem::replace(
                    &mut self.current,
                    Module {
                        scope,
                        line: m.ident.span().start().line,
                        ..Module::default()
                    },
                );
                for item in body {
                    self.visit_item(item);
                }
                self.finish();
                self.current = parent;
            }
            return;
        }
        if !enabled {
            return;
        }
        match node {
            Item::Struct(s) => self.current.stored(&s.ident, s.fields.iter()),
            Item::Enum(e) => self.current.stored(
                &e.ident,
                e.variants
                    .iter()
                    .filter(|v| production(&v.attrs))
                    .flat_map(|v| v.fields.iter()),
            ),
            Item::Union(u) => self.current.stored(&u.ident, u.fields.named.iter()),
            _ => {}
        }
        {
            let ident = match node {
                // An anonymous const contributes references, but it never binds a name.
                Item::Const(i) if i.ident != "_" => Some(&i.ident),
                Item::Enum(i) => Some(&i.ident),
                Item::Fn(i) => Some(&i.sig.ident),
                Item::Macro(i) => i.ident.as_ref(),
                Item::Static(i) => Some(&i.ident),
                Item::Struct(i) => Some(&i.ident),
                Item::Trait(i) => Some(&i.ident),
                Item::TraitAlias(i) => Some(&i.ident),
                Item::Type(i) => Some(&i.ident),
                Item::Union(i) => Some(&i.ident),
                _ => None,
            };
            if let Some(id) = ident {
                self.current.bindings.definitions.insert(name(id));
            }
        }
        if let Item::Enum(e) = node {
            let finite = e
                .variants
                .iter()
                .all(|v| matches!(v.fields, syn::Fields::Unit));
            self.current.choices.push((name(&e.ident), finite));
        }
        let vis = match node {
            Item::Struct(s) => Some(&s.vis),
            Item::Enum(e) => Some(&e.vis),
            _ => None,
        };
        if let Some(vis) = vis
            && let Some(tag) = schema(attrs, vis)
        {
            self.current.schemas.push((node.span().start().line, tag));
        }
        let was_turn = self.turn;
        self.turn |= matches!(node, Item::Fn(f) if turn(&f.sig.ident));
        let bot = matches!(node, Item::Struct(s) if s.ident == "BotTurn")
            || matches!(node, Item::Enum(e) if e.ident == "BotTurn")
            || matches!(node, Item::Type(t) if t.ident == "BotTurn");
        let previous = bot.then(|| self.implementation.replace("BotTurn".to_owned()));
        let frame = matches!(node, Item::Fn(_)).then(|| std::mem::take(&mut self.inputs));
        visit::visit_item(self, node);
        if let Some(inputs) = frame {
            self.inputs = inputs;
        }
        if let Some(previous) = previous {
            self.implementation = previous;
        }
        self.turn = was_turn;
    }

    fn visit_item_extern_crate(&mut self, item: &'a syn::ItemExternCrate) {
        let local = item.rename.as_ref().map_or(&item.ident, |(_, id)| id);
        if item.ident == "self" {
            self.current.crate_names.push(name(local));
        } else {
            // An extern declaration binds an absolute crate even inside a block.
            self.current.bindings.imports.push((
                item.ident.span().start().line,
                format!("::{}", name(&item.ident)),
                name(local),
                !matches!(item.vis, Visibility::Inherited),
            ));
        }
    }

    fn visit_block(&mut self, block: &'a syn::Block) {
        let parent = block
            .stmts
            .iter()
            .any(|s| matches!(s, syn::Stmt::Item(_)))
            .then(|| std::mem::take(&mut self.current.bindings));
        let start = self.inputs.locals.len();
        visit::visit_block(self, block);
        self.inputs.locals.truncate(start);
        if let Some(outer) = parent {
            let local = std::mem::replace(&mut self.current.bindings, outer);
            self.current.bindings.nested.push(local);
        }
    }

    fn visit_item_use(&mut self, item: &'a syn::ItemUse) {
        let prefix = if item.leading_colon.is_some() {
            "::"
        } else {
            ""
        };
        self.current.import(
            &item.tree,
            prefix,
            !matches!(item.vis, Visibility::Inherited),
        );
    }

    fn visit_item_type(&mut self, item: &'a syn::ItemType) {
        self.current.aliases.push((
            name(&item.ident),
            type_names(&item.ty),
            stored_names(&item.ty),
        ));
        visit::visit_item_type(self, item);
    }

    fn visit_item_static(&mut self, item: &'a syn::ItemStatic) {
        self.current.statics.push((
            item.static_token.span.start().line,
            name(&item.ident),
            matches!(item.mutability, syn::StaticMutability::Mut(_)),
            type_names(&item.ty),
        ));
        visit::visit_item_static(self, item);
    }

    fn visit_item_impl(&mut self, item: &'a syn::ItemImpl) {
        let prev = std::mem::replace(
            &mut self.implementation,
            type_names(&item.self_ty).into_iter().next(),
        );
        visit::visit_item_impl(self, item);
        self.implementation = prev;
    }

    fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
        let job = name(&item.sig.ident);
        let previous = self.codec.take();
        if matches!(
            job.as_str(),
            "clone_from"
                | "encode_digest"
                | "encode_with_resources"
                | "write_image"
                | "read_image"
                | "encode_entries"
                | "read"
                | "write"
                | "restore"
                | "compare"
                | "capture"
                | "discard_staged"
        ) {
            self.codec = Some(Codec {
                read: matches!(job.as_str(), "read_image" | "read"),
                records: Vec::new(),
            });
        }
        visit::visit_impl_item_fn(self, item);
        if let Some(codec) = self.codec.take()
            && let Some(target) = &self.implementation
        {
            self.current.codecs.push((
                item.sig.ident.span().start().line,
                target.clone(),
                job,
                codec.records,
            ));
        }
        self.codec = previous;
    }

    fn visit_impl_item(&mut self, item: &'a ImplItem) {
        if production(attrs!(item, ImplItem, Const, Fn, Macro, Type)) {
            let previous = self.turn;
            self.turn |= matches!(item, ImplItem::Fn(f) if turn(&f.sig.ident));
            let frame = matches!(item, ImplItem::Fn(_)).then(|| std::mem::take(&mut self.inputs));
            visit::visit_impl_item(self, item);
            if let Some(inputs) = frame {
                self.inputs = inputs;
            }
            self.turn = previous;
        }
    }

    fn visit_trait_item(&mut self, item: &'a TraitItem) {
        if production(attrs!(item, TraitItem, Const, Fn, Macro, Type)) {
            let previous = self.turn;
            self.turn |= matches!(item, TraitItem::Fn(f) if turn(&f.sig.ident));
            let frame = matches!(item, TraitItem::Fn(_)).then(|| std::mem::take(&mut self.inputs));
            visit::visit_trait_item(self, item);
            if let Some(inputs) = frame {
                self.inputs = inputs;
            }
            self.turn = previous;
        }
    }

    fn visit_impl_item_const(&mut self, item: &'a syn::ImplItemConst) {
        if item.ident == "SCHEMA" {
            // The name can be hidden under concat!, qualified or imported with a rename.
            let mut reads = Scanner::default();
            reads.visit_expr(&item.expr);
            self.current.schema_sources.extend(
                reads
                    .current
                    .bindings
                    .paths
                    .into_keys()
                    .map(|text| (item.ident.span().start().line, text)),
            );
        }
        visit::visit_impl_item_const(self, item);
    }

    fn visit_variant(&mut self, item: &'a syn::Variant) {
        if production(&item.attrs) {
            let previous = self.turn;
            self.turn |= item.ident == "Turn";
            visit::visit_variant(self, item);
            self.turn = previous;
        }
    }

    fn visit_arm(&mut self, item: &'a syn::Arm) {
        if production(&item.attrs) {
            visit::visit_arm(self, item);
        }
    }

    fn visit_field_value(&mut self, item: &'a syn::FieldValue) {
        if production(&item.attrs) {
            visit::visit_field_value(self, item);
        }
    }

    fn visit_fn_arg(&mut self, item: &'a syn::FnArg) {
        let attrs = match item {
            syn::FnArg::Receiver(r) => &r.attrs,
            syn::FnArg::Typed(p) => &p.attrs,
        };
        if production(attrs) {
            match item {
                syn::FnArg::Receiver(_) => self.inputs.receiver = true,
                // A function pointer installs code with no captured caller state.
                syn::FnArg::Typed(p) if !matches!(&*p.ty, syn::Type::BareFn(_)) => {
                    self.inputs.arguments.push(&p.pat);
                }
                syn::FnArg::Typed(_) => {}
            }
            visit::visit_fn_arg(self, item);
        }
    }

    fn visit_local(&mut self, item: &'a syn::Local) {
        if production(&item.attrs) {
            visit::visit_local(self, item);
            if let Some(init) = &item.init {
                self.inputs.locals.push((&item.pat, &init.expr));
            }
        }
    }

    fn visit_stmt_macro(&mut self, item: &'a syn::StmtMacro) {
        if production(&item.attrs) {
            visit::visit_stmt_macro(self, item);
        }
    }

    fn visit_field(&mut self, item: &'a syn::Field) {
        if production(&item.attrs) {
            visit::visit_field(self, item);
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if production(attrs!(
            expr, Expr, Array, Assign, Async, Await, Binary, Block, Break, Call, Cast, Closure,
            Const, Continue, Field, ForLoop, Group, If, Index, Infer, Let, Lit, Loop, Macro, Match,
            MethodCall, Paren, Path, Range, RawAddr, Reference, Repeat, Return, Struct, Try,
            TryBlock, Tuple, Unary, Unsafe, While, Yield
        )) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        if initializes(&call.method)
            && let Some(value) = call.args.first()
            && let Some(target) = self.inputs.store(&call.receiver, value)
        {
            self.current.stores.insert(target);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if let Expr::Path(p) = &*call.func
            && let Some(last) = p.path.segments.last()
            && initializes(&last.ident)
            && call.args.len() == 2
            && let Some(target) = self.inputs.store(&call.args[0], &call.args[1])
        {
            self.current.stores.insert(target);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_closure(&mut self, item: &'a syn::ExprClosure) {
        let start = self.inputs.arguments.len();
        self.inputs.arguments.extend(item.inputs.iter());
        visit::visit_expr_closure(self, item);
        self.inputs.arguments.truncate(start);
    }

    fn visit_expr_struct(&mut self, item: &'a syn::ExprStruct) {
        if let Some(codec) = &mut self.codec
            && codec.read
        {
            codec.records.push(path(&item.path));
        }
        if let Some(dots) = item.dot2_token {
            self.update(&item.path, dots.span().start().line);
        }
        visit::visit_expr_struct(self, item);
    }

    fn visit_pat_struct(&mut self, item: &'a syn::PatStruct) {
        if let Some(codec) = &mut self.codec
            && !codec.read
        {
            codec.records.push(path(&item.path));
        }
        if let Some(dots) = &item.rest {
            self.update(&item.path, dots.span().start().line);
        }
        visit::visit_pat_struct(self, item);
    }

    fn visit_type_path(&mut self, item: &'a syn::TypePath) {
        let text = path(&item.path);
        let line = item.path.span().start().line;
        let reader = if self.turn {
            Some("@turn")
        } else {
            self.implementation.as_deref()
        };
        if let Some(reader) = reader {
            self.current
                .readers
                .entry(reader.to_owned())
                .or_default()
                .entry(text.clone())
                .or_insert(line);
        }
        self.current.types.entry(text).or_insert(line);
        visit::visit_type_path(self, item);
    }

    fn visit_path(&mut self, p: &'a syn::Path) {
        for segment in p.segments.iter().take(p.segments.len().saturating_sub(1)) {
            self.current.layer(&segment.ident);
        }
        self.current
            .reference(path(p), p.span().start().line, p.leading_colon.is_some());
        visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'a syn::Macro) {
        self.current
            .macros
            .push((path(&m.path), m.path.span().start().line));
        // An assertion can be the only place a startup cell is assigned. Keep normal macro
        // paths token-based and parse expression arguments only for possible cell writes.
        if self.current.tokens(m.tokens.clone())
            && let Ok(args) = m.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)
        {
            let mut probe = Scanner {
                inputs: self.inputs.clone(),
                ..Scanner::default()
            };
            for arg in &args {
                probe.visit_expr(arg);
            }
            self.current.stores.extend(probe.current.stores);
        }
        visit::visit_macro(self, m);
    }
}
