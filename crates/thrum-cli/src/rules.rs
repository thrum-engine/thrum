//! Check the selected rules in isolation, then verify the built game against them.

mod check;
mod files;
mod isolation;
pub(crate) mod layers;
mod literals;
pub(crate) mod package;
pub(crate) mod prints;
pub(crate) mod probe;
pub(crate) mod warm;

use serde_json::Value;
use std::{io::Write, path::Path};

use crate::{Result, own};
pub(crate) use crate::{
    engine::{Cargo, compiler},
    metadata::{has_kind, target, text},
};
pub(crate) use files::saved_identity;
pub(crate) use isolation::{CheckedBy, compiler_findings};

/// What a passing check says of the rules it read.
pub(crate) struct Checked {
    pub(crate) digest: String,
    /// The source identity that a game compiled from these rules records in its runs.
    pub(crate) source: String,
    /// What the game describes that nothing in it uses, a sentence each.
    pub(crate) notes: Vec<String>,
    /// Effective slot order from this candidate, including conditional permissions.
    pub(crate) rules: Value,
}

/// Write a check's notes where the maker reads them.
pub(crate) fn tell(notes: &[String]) {
    let mut stderr = std::io::stderr().lock();
    for note in notes {
        // A closed terminal has nobody to tell.
        drop(writeln!(stderr, "note: {note}"));
    }
}

pub(crate) fn check(cargo: &Cargo<'_>, output: &Path) -> Result<String> {
    check_saved(cargo, output, None)
}

pub(crate) fn check_saved(
    cargo: &Cargo<'_>,
    output: &Path,
    inputs: Option<&package::Inputs>,
) -> Result<String> {
    let checked = check_saved_identities(cargo, output, inputs)?;
    tell(&checked.notes);
    Ok(checked.digest)
}

/// Check the saved rules, and leave it to the caller to tell the notes.
pub(crate) fn check_saved_identities(
    cargo: &Cargo<'_>,
    output: &Path,
    inputs: Option<&package::Inputs>,
) -> Result<Checked> {
    let selection = check::Selection::read(cargo, output)?;
    let digest = selection.digest.clone();
    let source = selection.source.clone();
    let expected = selection.expected.clone();
    selection.isolate(cargo, output)?;
    let probe = build_probe(cargo, output, inputs)?;
    let (notes, rules) = validate_probe(cargo, &probe, &expected, &digest)?;
    check::publish(cargo, &digest)?;
    Ok(Checked {
        digest,
        source,
        notes,
        rules,
    })
}

fn build_probe(
    cargo: &Cargo<'_>,
    output: &Path,
    inputs: Option<&package::Inputs>,
) -> Result<own::Program> {
    let target = target(cargo.game)?;
    probe::build(cargo, target, output, inputs, &probe::Program::rules())
}

/// The name a checked game gives itself and its interface's colours, for a page that shows them
/// before the game runs.
pub(crate) fn face(cargo: &Cargo<'_>, output: &Path) -> Result<Value> {
    let probe = build_probe(cargo, output, None)?;
    let (face, _) = probe::run(cargo, &probe, Some("face"))?;
    Ok(serde_json::from_str(&face)?)
}

fn validate_probe(
    cargo: &Cargo<'_>,
    probe: &Path,
    expected: &str,
    digest: &str,
) -> Result<(Vec<String>, Value)> {
    let root = Path::new(text(target(cargo.game)?, "src_path")?);
    let (result, _) = probe::run(cargo, probe, None)?;
    let (declared, compiled) = result.trim_end().split_once('\n').unwrap_or((&result, ""));
    if declared != expected {
        return Err(format!("{}: checked rules need a matching rules module declaration. Add .add(rules_module!({expected})).", root.display()).into());
    }
    if digest != compiled {
        return Err(
            "checked rules do not match the compiled digest. Run thrum check again.".into(),
        );
    }
    let (report, mut notes) = probe::run(cargo, probe, Some("validate"))?;
    let rows: Vec<Value> = serde_json::from_str(&report)?;
    notes.extend(layers::notes(cargo)?);
    Ok((notes, Value::Array(rows)))
}

#[cfg(test)]
mod tests {
    use super::{
        files::read_local,
        isolation::{ATOMIC_TYPES, SYNC_TYPES, check_syntax, compiler_findings, rules_file},
    };
    use serde_json::json;
    use std::{collections::BTreeMap, path::Path};

    #[test]
    fn an_error_inside_anothers_macro_names_the_games_own_line() {
        // As rustc describes `assert_eq!(1, "x")` on line 18.
        let span = |file: &str, line: u32, expansion: &serde_json::Value| {
            json!({"file_name": file, "line_start": line, "line_end": line, "column_start": 5,
                "column_end": 9, "is_primary": true, "expansion": expansion})
        };
        let call = span("src/rules.rs", 18, &serde_json::Value::Null);
        let library = "/rustc/0ef1bc/library/core/src/macros/mod.rs";
        let step = span(library, 40, &json!({"span": call}));
        let inside = span(library, 47, &json!({"span": step}));
        let nowhere = span(library, 47, &serde_json::Value::Null);
        let error = |span| {
            json!({"reason": "compiler-message", "message":
                {"level": "error", "message": "can't compare", "code": null, "spans": [span]}})
        };
        let found = compiler_findings(&[error(inside), error(nowhere)], |name| {
            rules_file(Path::new("/game/src/lib.rs"), name)
        });
        assert_eq!(found[0]["span"]["file"], "/game/src/rules.rs");
        assert_eq!(found[0]["span"]["line"], 18);
        // With no call in the game, the compiler's own answer is all there is.
        assert_eq!(found[1]["span"]["file"], library);
    }

    #[test]
    fn a_game_has_one_rules_module_and_nothing_else_of_that_name() {
        let root = Path::new("/game/src/lib.rs");
        let read = |source: &str| {
            let (mut files, mut digest) = (BTreeMap::new(), BTreeMap::new());
            read_local(root, source, &mut files, &mut digest).map(|expands| (expands, files))
        };
        let (expands, files) = read("mod rules { pub fn score() {} }\nfn draw() {}").unwrap();
        assert!(!expands);
        assert!(files["lib.rs"].contains("pub fn score() {}"));
        // Only the compiler knows what this makes, so the check asks it.
        assert!(read("mod rules {}\nmake_more!();").unwrap().0);
        for (source, said) in [
            ("fn score() {}", "lib.rs: define mod rules in the game"),
            (
                "mod rules {}\nmod rules {}",
                "lib.rs: declare one rules module",
            ),
            (
                "#[cfg(unix)]\nmod rules {}",
                "attributes cannot change the rules declaration",
            ),
            (
                "mod rules {}\nfn rules() {}",
                "lib.rs:2: root item rules conflicts with the rules module",
            ),
            (
                "mod rules {}\nfn draw() { (1 }",
                "lib.rs:2:16: a bracket or a quote here has no partner",
            ),
            ("mod rules {}\nfn draw( {}", "lib.rs:2:"),
            ("mod rules {}\nfn 3() {}", "lib.rs:2:4: expected identifier"),
        ] {
            let error = read(source).unwrap_err().to_string();
            assert!(error.contains(said), "{source}: {error}");
        }
    }

    #[test]
    fn rules_refusal_syntax_before_expansion() {
        let path = Path::new("rules.rs");
        let check =
            |addition: &str| check_syntax(path, &format!("pub fn score() {{}}\n{addition}"));
        check("static DATA: [u8; 2] = [1,2];").unwrap();
        for name in SYNC_TYPES.iter().chain(ATOMIC_TYPES) {
            check(&format!("struct {name}; static X: {name} = {name};")).unwrap();
        }
        for (source, name, help) in [
            (
                "static X: ::core::sync::atomic::AtomicU32 = ::core::sync::atomic::AtomicU32::new(0);",
                "AtomicU32",
                "Keep changing state",
            ),
            (
                "static X: Option<::std::sync::Mutex<u8>> = None;",
                "Mutex",
                "Keep changing state",
            ),
            (
                "fn f(x: Num) -> f32 { x.f32() }",
                ".f32()",
                "a rule keeps a Num",
            ),
            (
                "fn f(at: &[Vec2]) { at.iter().copied().map(thrum::Vec2::f32); }",
                "Vec2::f32",
                "a rule keeps a Num",
            ),
            ("static mut X: u8 = 0;", "static mut", "Keep changing state"),
            ("pub unsafe fn f() {}", "unsafe fn", "Use safe Rust"),
            ("fn f() { unsafe {} }", "unsafe block", "Use safe Rust"),
            (
                "macro_rules! m { () => { std::thread_local! { static T: u8 = 1; } } }",
                "thread_local!",
                "Keep changing state",
            ),
            (
                r#"fn f() { println!("{}", env!("HOME")); }"#,
                "env!",
                "Pass the value",
            ),
        ] {
            let error = check(source).unwrap_err().to_string();
            assert!(error.contains(name) && error.contains(help), "{error}");
        }
        for attr in [
            "cfg(unix)",
            "cfg_attr(unix, inline)",
            "allow(dead_code)",
            "expect(dead_code)",
            r#"path = "alt.rs""#,
        ] {
            let error = check(&format!(
                "macro_rules! m {{ () => {{ #[{attr}] mod m; }} }}"
            ))
            .unwrap_err()
            .to_string();
            let name = attr.split(['(', ' ']).next().unwrap();
            assert!(
                error.contains(&format!("rules.rs:2: {name}:"))
                    && error.contains("Use the same rule source"),
                "{error}"
            );
        }
        for name in [
            "cfg",
            "include",
            "include_str",
            "include_bytes",
            "env",
            "option_env",
        ] {
            let error = check(&format!("fn f() {{ {name}!(x); }}"))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!("{name}!")) && error.contains("Pass the value"),
                "{error}"
            );
        }
    }
}
