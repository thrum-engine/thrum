//! Check the lifted rules alone. Attribute diagnostics to the game files that supplied them.

use super::{
    files::{PROFILE, parsed, source_path},
    literals,
};
use crate::{
    Result, catalog, direct,
    engine::{Cargo, Stage, without_network},
    fs,
    metadata::text,
    source,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::SystemTime,
};
use syn::{Attribute, Macro, spanned::Spanned as _, visit::Visit};
use thrum_build_id::rules::LINTS;

const STATE: &str =
    "Keep changing state in game components or pass precomputed data into the rule.";
const SAFE: &str = "Use safe Rust and pass state into the rule.";
const FLOAT: &str =
    "a rule keeps a Num; call .f32() only in a frame function. Use thrum::Num for portable maths.";
const BRINGS: &str = "Take that trait out of the derive. Component, Resource, Event, Scene, Phase, Command, Save and Data each bring Clone, PartialEq and Debug, and Component brings Copy.";
const ATTR: &str = "build choices and lint suppressions do not belong in rules. Use the same rule source on every target.";

pub(super) fn check_syntax(path: &Path, source: &str) -> Result<()> {
    let mut syntax = RuleSyntax {
        path,
        failures: Vec::new(),
    };
    syntax.visit_file(&parsed(path, source)?);
    if syntax.failures.is_empty() {
        Ok(())
    } else {
        Err(syntax.failures.join("\n").into())
    }
}

struct RuleSyntax<'a> {
    path: &'a Path,
    failures: Vec<String>,
}

impl RuleSyntax<'_> {
    fn deny(&mut self, location: proc_macro2::Span, name: &str, detail: &str) {
        self.failures.push(format!(
            "{}:{}: {}: {detail}",
            self.path.display(),
            location.start().line,
            name
        ));
    }

    // Syn deliberately treats macro bodies and arguments as opaque tokens.
    // Inspect nested token groups before expansion can erase a build choice.
    fn macro_tokens(&mut self, stream: proc_macro2::TokenStream) {
        use proc_macro2::{Delimiter, TokenTree};
        let mut tokens = stream.into_iter().peekable();
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Ident(name)
                    if matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                        && forbidden_macro(&name.to_string()) =>
                {
                    self.deny(
                        name.span(),
                        &format!("{name}!"),
                        macro_advice(&name.to_string()),
                    );
                }
                TokenTree::Punct(hash) if hash.as_char() == '#' => {
                    if matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
                        tokens.next();
                    }
                    if let Some(TokenTree::Group(group)) = tokens.peek()
                        && group.delimiter() == Delimiter::Bracket
                        && let Some(TokenTree::Ident(name)) = group.stream().into_iter().next()
                        && forbidden_attribute(&name.to_string())
                    {
                        self.deny(name.span(), &name.to_string(), ATTR);
                    }
                }
                TokenTree::Group(group) => self.macro_tokens(group.stream()),
                _ => {}
            }
        }
    }
}

fn macro_advice(name: &str) -> &'static str {
    if name == "thread_local" {
        "Thread-local storage keeps state between calls. Keep changing state in game components."
    } else {
        "outside source or environment access in rules. Pass the value as rule input."
    }
}

fn forbidden_macro(name: &str) -> bool {
    matches!(
        name,
        "thread_local" | "cfg" | "include" | "include_str" | "include_bytes" | "env" | "option_env"
    )
}

fn forbidden_attribute(name: &str) -> bool {
    matches!(name, "cfg" | "cfg_attr" | "path" | "allow" | "expect")
}

impl<'ast> Visit<'ast> for RuleSyntax<'_> {
    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        if matches!(item.mutability, syn::StaticMutability::Mut(_)) {
            self.deny(item.span(), "static mut", STATE);
        }
        StaticType(self).visit_type(&item.ty);
        syn::visit::visit_item_static(self, item);
    }

    fn visit_expr_unsafe(&mut self, block: &'ast syn::ExprUnsafe) {
        self.deny(block.span(), "unsafe block", SAFE);
        syn::visit::visit_expr_unsafe(self, block);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "f32" && call.args.is_empty() {
            self.deny(call.method.span(), ".f32()", FLOAT);
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        let mut names = path.path.segments.iter().rev().map(|part| &part.ident);
        if let (Some(method), Some(kind)) = (names.next(), names.next())
            && method == "f32"
            && ["Num", "Vec2", "Vec3"].iter().any(|number| kind == number)
        {
            self.deny(method.span(), &format!("{kind}::f32"), FLOAT);
        }
        syn::visit::visit_expr_path(self, path);
    }

    fn visit_signature(&mut self, sig: &'ast syn::Signature) {
        if let Some(token) = sig.unsafety {
            self.deny(token.span(), "unsafe fn", SAFE);
        }
        syn::visit::visit_signature(self, sig);
    }

    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        let path = attribute.path();
        if path.is_ident("expect")
            && matches!(&attribute.meta, syn::Meta::List(list) if list.tokens.to_string().starts_with("clippy :: needless_pass_by_value , reason = "))
        {
            return;
        }
        if let Some(name) = path.get_ident()
            && forbidden_attribute(&name.to_string())
        {
            self.deny(attribute.span(), &name.to_string(), ATTR);
        }
        syn::visit::visit_attribute(self, attribute);
    }

    fn visit_macro(&mut self, invocation: &'ast Macro) {
        if let Some(part) = invocation.path.segments.last()
            && forbidden_macro(&part.ident.to_string())
        {
            self.deny(
                invocation.span(),
                &format!("{}!", part.ident),
                macro_advice(&part.ident.to_string()),
            );
        }
        self.macro_tokens(invocation.tokens.clone());
        syn::visit::visit_macro(self, invocation);
    }
}

pub(super) const SYNC_TYPES: &[&str] =
    &["Mutex", "RwLock", "OnceLock", "LazyLock", "Once", "Condvar"];
pub(super) const ATOMIC_TYPES: &[&str] = &[
    "AtomicBool",
    "AtomicPtr",
    "AtomicU8",
    "AtomicU16",
    "AtomicU32",
    "AtomicU64",
    "AtomicUsize",
    "AtomicI8",
    "AtomicI16",
    "AtomicI32",
    "AtomicI64",
    "AtomicIsize",
];

// In the isolated 2024 crate, even `std` can name a game module. Only
// absolute external paths are unambiguous. Clippy resolves the rest.
struct StaticType<'a, 'b>(&'a mut RuleSyntax<'b>);

impl<'ast> Visit<'ast> for StaticType<'_, '_> {
    fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
        if ty.qself.is_none() && ty.path.leading_colon.is_some() {
            let mut path = ty.path.segments.iter().map(|part| &part.ident);
            if let Some(name) = path.next_back() {
                let sync =
                    path.clone().eq(["std", "sync"]) && SYNC_TYPES.iter().any(|ty| name == ty);
                let atomic = (path.clone().eq(["std", "sync", "atomic"])
                    || path.eq(["core", "sync", "atomic"]))
                    && ATOMIC_TYPES.iter().any(|ty| name == ty);
                if sync || atomic {
                    self.0.deny(name.span(), &name.to_string(), STATE);
                }
            }
        }
        syn::visit::visit_type_path(self, ty);
    }
}

fn advice(code: &str, message: &str) -> Option<&'static str> {
    match code {
        "unsafe_code" => Some(SAFE),
        "clippy::float_arithmetic" => {
            Some("Use thrum::Num for arithmetic in rules: num(speed) * 0.5, not speed * 0.5.")
        }
        "E0119"
            // The trait's path is `std::cmp::PartialEq`, or its name alone.
            if ["Clone`", "Copy`", "PartialEq`", "Debug`"]
                .iter()
                .any(|own| message.contains(own)) =>
        {
            Some(BRINGS)
        }
        "clippy::disallowed_methods" | "clippy::disallowed_types" | "clippy::disallowed_macros" => {
            Some(
                if message.contains("RandomState") || message.contains("hash_one") {
                    "Use a deterministic hash with a fixed seed."
                } else if message.contains("HashMap")
                    || message.contains("HashSet")
                    || message.contains("BinaryHeap")
                {
                    "Use BTreeMap, BTreeSet or a sorted list."
                } else if message.contains("Instant") || message.contains("SystemTime") {
                    "Use the simulation tick for time."
                } else if message.contains("f32") || message.contains("f64") {
                    "Use thrum::Num for portable maths."
                } else if message.contains("sync::")
                    || message.contains("atomic::")
                    || message.contains("thread_local")
                {
                    STATE
                } else {
                    "Read external data outside the rule and pass it as rule input."
                },
            )
        }
        _ => None,
    }
}

fn compiler_errors(messages: &[Value]) -> impl Iterator<Item = &Value> {
    messages.iter().filter_map(|line| {
        (line["reason"] == "compiler-message" && line["message"]["level"] == "error")
            .then_some(&line["message"])
    })
}

fn compiler_report(messages: &[Value], root: &Path) -> String {
    // Preserve rustc's excerpts, labels and notes in the default terminal view.
    let mut report = String::new();
    for message in compiler_errors(messages) {
        let rendered = message["rendered"].as_str().unwrap_or_default();
        let quoted = literals::quoted(rendered, |name| {
            fs::read_to_string(rules_file(root, name)?).ok()
        });
        if report.contains(&quoted) {
            continue;
        }
        report.push_str(&quoted);
        if let Some(help) = advice(
            message["code"]["code"].as_str().unwrap_or_default(),
            message["message"].as_str().unwrap_or_default(),
        ) {
            report.push_str("  help: ");
            report.push_str(help);
            report.push('\n');
        }
    }
    let mut report = report.replace("src/lib.rs", &root.display().to_string());
    if let Some(parent) = root.parent() {
        report = report.replace("--> src/", &format!("--> {}/", parent.display()));
    }
    report
}

/// The span in the game's own source that an error belongs to, and its file. An error inside a macro
/// from another crate points at that crate, and each expansion leads one step back to the call.
/// `own` gives the game's file for a name the compiler uses, or none for anyone else's.
fn own_span<'a>(
    span: &'a Value,
    own: &impl Fn(&str) -> Option<PathBuf>,
) -> Option<(&'a Value, PathBuf)> {
    let mut at = span;
    while let Some(name) = at["file_name"].as_str() {
        if let Some(file) = own(name) {
            return Some((at, file));
        }
        at = &at["expansion"]["span"];
    }
    Some((span, span["file_name"].as_str()?.into()))
}

/// The game's file for a name in the isolated rules crate, whose own files are all in `src`.
pub(super) fn rules_file(root: &Path, name: &str) -> Option<PathBuf> {
    name.strip_prefix("src/")
        .map(|relative| source_path(root, relative))
}

/// Each compiler error with its code, file and line in the game. See [`own_span`] for `own`.
pub(crate) fn compiler_findings(
    messages: &[Value],
    own: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<Value> {
    let mut findings = Vec::new();
    for message in compiler_errors(messages) {
        let Some((span, file)) = message["spans"]
            .as_array()
            .and_then(|spans| spans.iter().find(|span| span["is_primary"] == true))
            .and_then(|span| own_span(span, &own))
        else {
            continue;
        };
        let code = message["code"]["code"].as_str().unwrap_or("rule-compile");
        let suggestion =
            if let Some(help) = advice(code, message["message"].as_str().unwrap_or_default()) {
                Value::from(help)
            } else {
                message["children"]
                    .as_array()
                    .and_then(|children| children.iter().find(|child| child["level"] == "help"))
                    .map_or(
                        Value::from("Fix the compiler error at the indicated span."),
                        |child| child["message"].clone(),
                    )
            };
        let finding = serde_json::json!({
            "code": code, "message": message["message"], "suggestion": suggestion,
            "span": {"file": file, "line": span["line_start"], "column": span["column_start"],
                     "line_end": span["line_end"], "column_end": span["column_end"]}
        });
        if !findings.contains(&finding) {
            findings.push(finding);
        }
    }
    findings
}

pub(super) fn check_isolated(
    cargo: &Cargo<'_>,
    output: &Path,
    root: &Path,
    files: BTreeMap<String, String>,
) -> Result<CheckedBy> {
    let project = output.join("rules");
    let source_dir = project.join("src");
    fs::create_dir_all(&source_dir)?;
    let tests = files.values().any(|source| source.contains("test"));
    // Rewrite only what changed, so Cargo finds an unchanged rules crate fresh.
    for stale in catalog::files(&source_dir)? {
        let relative = stale
            .strip_prefix(&source_dir)?
            .to_str()
            .ok_or("non-UTF-8 rules file")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if !files.contains_key(&relative) {
            fs::remove_file(stale)?;
        }
    }
    for (name, source) in files {
        let path = source_dir.join(name);
        fs::create_dir_all(path.parent().ok_or("no directory for rules source")?)?;
        write_changed(&path, literals::worked_out(&source).as_bytes())?;
    }
    write_changed(
        &project.join("Cargo.toml"),
        rules_manifest(cargo)?.as_bytes(),
    )?;
    write_changed(&project.join("clippy.toml"), PROFILE)?;
    let target = Path::new(text(cargo.metadata, "target_directory")?).join("rules-check");
    let mut command = cargo.command("clippy");
    let set = cargo.use_engine(&mut command, None, Stage::Making)?;
    let inputs = direct::Inputs::read(
        cargo,
        &project,
        set.as_ref(),
        &[rules_manifest(cargo)?.as_bytes(), PROFILE],
    )?;
    if let Some(commands) = direct::recall(&project, &target, &inputs)
        && let Some(answers) = clippy_directly(&project, &commands, tests)?
    {
        let messages: Vec<_> = answers.into_iter().flat_map(|it| it.messages).collect();
        return if compiler_errors(&messages).next().is_none() {
            Ok(CheckedBy::Clippy)
        } else {
            Err(clippy_refusal(cargo, root, &messages, b""))
        };
    }
    command
        .current_dir(&project)
        .env("CLIPPY_CONF_DIR", &project)
        .env("CARGO_TARGET_DIR", &target)
        .args(["--target", "host-tuple", "--all-targets", "--no-deps"])
        // Both of its commands run, and are kept, even when the first refuses the rules.
        .arg("--keep-going");
    command.args(["--message-format=json", "--", "-F", "unsafe_code"]);
    for lint in LINTS {
        command.arg("-F").arg(format!("clippy::{lint}"));
    }
    direct::capture(cargo, &mut command, &target)?;
    let started = SystemTime::now();
    let clippy = without_network(&mut command)?;
    let messages: Vec<Value> = clippy
        .stdout
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    let checked = if clippy.status.success() {
        Ok(messages)
    } else {
        Err(clippy_refusal(cargo, root, &messages, &clippy.stderr))
    };
    // Cargo builds the rules as a library and again with their tests. Its commands are as good for
    // the next save when it refused this one.
    let mut commands: Vec<_> = match &checked {
        Ok(artifacts) => artifacts
            .iter()
            .filter(|message| message["reason"] == "compiler-artifact")
            .filter(|artifact| artifact["target"]["name"] == "checked_game_rules")
            .filter_map(|artifact| direct::Kept::read(&target, artifact))
            .collect(),
        Err(_) => direct::Kept::since(&target, &project, started),
    };
    commands.sort_by_key(direct::Kept::tests);
    if let [library, tests] = &commands[..]
        && !library.tests()
        && tests.tests()
    {
        let _kept = direct::remember(&project, &inputs, &commands);
    }
    checked.map(|_| CheckedBy::Cargo)
}

/// What ran Clippy on the rules.
#[derive(Clone, Copy)]
pub(crate) enum CheckedBy {
    /// The tool itself, with the commands Cargo last gave it.
    Clippy,
    Cargo,
}

impl CheckedBy {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Clippy => "clippy",
            Self::Cargo => "cargo",
        }
    }
}

/// Check changed rules with the commands of the last Cargo run. None means Cargo should try
/// instead: Clippy failed at something other than the rules.
fn clippy_directly(
    project: &Path,
    commands: &[direct::Kept],
    tests: bool,
) -> Result<Option<Vec<direct::Answer>>> {
    // Rules cannot select code by build, so only a test function makes the second command differ.
    let commands = if tests { commands } else { &commands[..1] };
    let answers = std::thread::scope(|scope| {
        let runs: Vec<_> = commands
            .iter()
            .enumerate()
            .map(|(index, command)| {
                let output = project.join(format!("direct-{index}"));
                scope.spawn(move || {
                    fs::create_dir_all(&output)?;
                    direct::run(&mut command.command(&output, &[]), |_| Ok(()))
                })
            })
            .collect();
        runs.into_iter()
            .map(|run| {
                run.join()
                    .unwrap_or_else(|_| Err(std::io::Error::other("the rules check stopped")))
            })
            .collect::<std::io::Result<Vec<_>>>()
    })?;
    let answered = answers
        .iter()
        .all(|answer| answer.success || answer.refused());
    Ok(answered.then_some(answers))
}

fn clippy_refusal(
    cargo: &Cargo<'_>,
    root: &Path,
    messages: &[Value],
    stderr: &[u8],
) -> Box<dyn std::error::Error> {
    if cargo.structured_findings {
        let findings = compiler_findings(messages, |name| rules_file(root, name));
        if !findings.is_empty() {
            let rendered = compiler_report(messages, root);
            return serde_json::json!({"success": false, "findings": findings, "rendered": rendered})
                .to_string()
                .into();
        }
    }
    let mut report = compiler_report(messages, root);
    if report.is_empty() {
        report = String::from_utf8_lossy(stderr).into_owned();
    }
    report.trim_end().to_owned().into()
}

pub(super) fn write_changed(path: &Path, contents: &[u8]) -> Result<()> {
    if fs::read(path).ok().as_deref() != Some(contents) {
        fs::write(path, contents)?;
    }
    Ok(())
}

/// The manifest of the rules on their own, with the engine the game names.
pub(super) fn rules_manifest(cargo: &Cargo<'_>) -> Result<String> {
    let engine = source::resolved_thrum(cargo.metadata, cargo.game)?;
    let (alias, name) = ("thrum", text(engine, "name")?);
    let place = if let Some(git) = engine["source"]
        .as_str()
        .and_then(|source| source.strip_prefix("git+"))
    {
        let (git, revision) = git.rsplit_once('#').ok_or("unsupported thrum source")?;
        let url = git.split_once('?').map_or(git, |(url, _)| url);
        format!("git = {url:?}, rev = {revision:?}")
    } else {
        let manifest = Path::new(text(engine, "manifest_path")?);
        let folder = manifest.parent().ok_or("thrum has no package folder")?;
        format!("path = {:?}", folder.to_string_lossy())
    };
    // The engine's own crate, in this repository's examples, brings a renderer the rules never see.
    let own = if name == source::GAME_CRATE {
        ""
    } else {
        ", default-features = false"
    };
    Ok(format!(
        "[workspace]\n[package]\nname = \"checked-game-rules\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[dependencies]\n{alias} = {{ package = {name:?}, {place}{own} }}\n"
    ))
}
