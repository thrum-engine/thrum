//! What `./dev check` and `./dev quick` run for a change.

use std::{collections::BTreeSet, path::Path};

pub(crate) mod graph;
pub(crate) mod reads;
pub(crate) mod steps;
pub(crate) mod suites;

pub(crate) use graph::{
    Change, DECLARED_EDGES, Graph, MAIN_BRANCH, Rule, SHARED_INPUTS, change, git, matches, rule,
};

pub(crate) fn packages(graph: &Graph, paths: &[String]) -> Option<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for path in paths {
        match rule(graph, path) {
            Rule::Package(name) => {
                // Both the scene and water layouts compose providers from other crates.
                // A provider can exceed a limit even if its own layout still fits.
                if matches!(
                    name.as_str(),
                    "thrum-render"
                        | "thrum-water"
                        | "thrum-clouds"
                        | "thrum-asset-gpu"
                        | "thrum-land-gpu"
                        | "thrum-nav-overlay"
                        | "thrum-sea"
                        | "thrum-ui"
                        | "thrum-app"
                        | "thrum-shader-check"
                ) || path.starts_with("crates/thrum-game/src/game/play/hosted")
                    || Path::new(path).extension().is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("wgsl") || ext.eq_ignore_ascii_case("metal")
                    })
                {
                    names.extend(["thrum-render".to_owned(), "thrum-water".to_owned()]);
                }
                names.insert(name);
            }
            Rule::NoTest(_) => {}
            Rule::Whole(_) if SHARED_INPUTS.iter().any(|(input, _)| matches(path, input)) => {
                // A shared input is linted and compiled everywhere; its tests are the runner's own.
                names.insert("xtask".to_owned());
            }
            Rule::Whole(_) => return None,
        }
        for edge in DECLARED_EDGES {
            if matches(path, edge.path) {
                names.insert(edge.package.to_owned());
            }
        }
    }
    Some(names)
}

/// What `./dev check` runs for a change, with the lines that say so.
pub(crate) struct CheckSelection {
    /// The packages whose tests run, or `None` for the whole workspace's.
    pub(crate) packages: Option<BTreeSet<String>>,
    pub(crate) suites: suites::Selection,
    pub(crate) steps: steps::Selection,
    pub(crate) lines: Vec<String>,
}

const LATER: &str = "left for ./dev check-all: the tests of other packages that depend on these, SDK \
     fixture cases, guard controls and the display-host drills";

impl CheckSelection {
    /// The selection for this checkout's change against `main`. A checkout with no change, or
    /// whose change cannot be read, runs everything.
    pub(crate) fn for_checkout(dir: &Path) -> Self {
        match change(dir, MAIN_BRANCH) {
            Ok(Change::Differs { base, paths }) => {
                let whence = format!(
                    "differ from {}, the merge base with {MAIN_BRANCH}",
                    base.get(..12).unwrap_or(&base)
                );
                Self::for_change(dir, &paths, &whence, crate::inventory::unlisted(dir, &base))
            }
            Ok(Change::Equal { .. }) => Self::whole(format!("nothing differs from {MAIN_BRANCH}")),
            Err(why) => Self::whole(why),
        }
    }

    pub(crate) fn for_paths(dir: &Path, paths: &[String], whence: &str) -> Self {
        Self::for_change(dir, paths, whence, BTreeSet::new())
    }

    /// `unlisted` holds the packages whose tests left the list of those that need a GPU.
    fn for_change(dir: &Path, paths: &[String], whence: &str, unlisted: BTreeSet<String>) -> Self {
        let graph = match Graph::read() {
            Ok(graph) => graph,
            Err(error) => {
                return Self::whole(format!("the dependency graph cannot be read: {error}"));
            }
        };
        Self::with_graph(dir, &graph, paths, whence, unlisted)
    }

    /// The scripts whose reach by name the selection reads: the declared suites and the guards.
    fn script_roots() -> Vec<String> {
        let mut roots = suites::roots();
        roots.extend(steps::GUARDS.iter().map(|guard| guard.script.to_owned()));
        roots
    }

    pub(crate) fn with_graph(
        dir: &Path,
        graph: &Graph,
        paths: &[String],
        whence: &str,
        unlisted: BTreeSet<String>,
    ) -> Self {
        let packages = packages(graph, paths).map(|mut packages| {
            packages.extend(unlisted);
            packages.extend(steps::rules_reached(dir, graph, paths));
            packages
        });
        let whole = paths.iter().find_map(|path| match rule(graph, path) {
            Rule::Whole(why) => Some(why),
            _ => None,
        });
        let (suites, steps) = if let Some(why) = whole {
            (
                suites::Selection::All(why.clone()),
                steps::Selection::All(why),
            )
        } else {
            // One reading of `scripts/` serves the suites and the guards.
            let closures = suites::script_closures(dir, paths, &Self::script_roots())
                .map_err(|error| error.to_string());
            (
                suites::select(dir, graph, paths, &closures),
                steps::select(
                    graph,
                    paths,
                    packages.as_ref(),
                    &steps::GuardReads::read(dir, &closures),
                ),
            )
        };
        let mut lines = change_lines(graph, whence, paths);
        lines.push(match &packages {
            None => "tests: the whole workspace's CPU tests".to_owned(),
            Some(names) if names.is_empty() => {
                "tests: none; the change reaches no package".to_owned()
            }
            Some(names) => format!(
                "tests: the CPU tests, doc tests and feature lines of [{}]",
                names.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
        });
        lines.push(suites.report());
        lines.extend(steps.report());
        lines.push(LATER.to_owned());
        Self {
            packages,
            suites,
            steps,
            lines,
        }
    }

    pub(crate) fn whole(why: String) -> Self {
        let lines = vec![format!("everything, because {why}")];
        Self {
            packages: None,
            suites: suites::Selection::All(why.clone()),
            steps: steps::Selection::All(why),
            lines,
        }
    }
}

/// How many changed paths the report lists by name.
const LISTED_PATHS: usize = 12;

/// The changed paths and what each selects.
fn change_lines(graph: &Graph, whence: &str, paths: &[String]) -> Vec<String> {
    let mut lines = vec![format!("the change: {} paths {whence}", paths.len())];
    for path in paths.iter().take(LISTED_PATHS) {
        let what = match rule(graph, path) {
            Rule::Whole(_) => "the whole workspace".to_owned(),
            Rule::NoTest(why) => format!("no Rust test ({why})"),
            Rule::Package(name) => format!("package {name}"),
        };
        lines.push(format!("  {path}: {what}"));
    }
    if paths.len() > LISTED_PATHS {
        lines.push(format!("  and {} more", paths.len() - LISTED_PATHS));
    }
    lines
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{
        graph::{Package, declared_edges, package_inputs},
        *,
    };

    fn graph() -> Graph {
        Graph {
            packages: vec![
                Package::simple("thrum-core", "crates/thrum-core", &[]),
                Package::simple("thrum-render", "crates/thrum-render", &["thrum-core"]),
                Package::simple("v1-game", "tests/v1-game", &["thrum-render"]),
                Package::simple("v1-game-ios", "tests/v1-game-ios", &["v1-game"]),
            ],
        }
    }

    #[test]
    fn a_path_selects_by_its_rule() {
        let graph = graph();
        for shared in [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "dev",
            "tools/xtask/src/main.rs",
            ".config/nextest.toml",
        ] {
            let Rule::Whole(why) = rule(&graph, shared) else {
                panic!("{shared} is shared");
            };
            assert!(why.contains("a shared input"), "{why}");
        }
        for unknown in ["newfolder/thing.rs", ".gitignore", "examples/v1-gamex/a.rs"] {
            let Rule::Whole(why) = rule(&graph, unknown) else {
                panic!("{unknown} has no rule");
            };
            assert!(why.contains("no path rule"), "{why}");
        }
        for none in [
            "README.md",
            "docs/design/maturity.json",
            "scripts/repo_check.py",
            ".config/architecture.toml",
            "tests/fixtures/new-folder/data",
            "crates/thrum-engine/Cargo.toml",
        ] {
            assert!(matches!(rule(&graph, none), Rule::NoTest(_)), "{none}");
        }
        // tests/v1-game is a prefix of tests/v1-game-ios's folder text, not its folder.
        for (path, package) in [
            ("tests/v1-game-ios/src/lib.rs", "v1-game-ios"),
            ("tests/v1-game/README.md", "v1-game"),
            ("crates/thrum-core/Cargo.toml", "thrum-core"),
        ] {
            assert_eq!(rule(&graph, path), Rule::Package(package.into()));
        }
        // Each edge names a path outside the package it selects.
        for edge in declared_edges() {
            let owner = rule(&graph, edge.path.trim_end_matches('/'));
            assert_ne!(owner, Rule::Package(edge.package.into()), "{}", edge.path);
        }
    }

    #[test]
    fn selection_follows_a_dev_and_a_build_dependency_from_cargo_metadata() {
        let metadata = r#"{"workspace_root": "/w", "packages": [
            {"name": "support", "manifest_path": "/w/crates/support/Cargo.toml", "dependencies": []},
            {"name": "gen", "manifest_path": "/w/crates/gen/Cargo.toml", "dependencies": []},
            {"name": "sea", "manifest_path": "/w/crates/sea/Cargo.toml", "dependencies": [
                {"name": "support", "kind": "dev", "path": "/w/crates/support"},
                {"name": "generator", "rename": "gen", "kind": "build", "path": "/w/crates/sea/../gen"},
                {"name": "serde", "kind": null}
            ]},
            {"name": "game", "manifest_path": "/w/examples/game/Cargo.toml", "dependencies": [
                {"name": "sea", "kind": null, "target": "cfg(target_os = \"macos\")", "path": "/w/crates/sea"}
            ]}
        ]}"#;
        let graph = Graph::from_metadata(metadata).unwrap();
        let sea = &graph.packages[2];
        assert_eq!(sea.folder, "crates/sea");
        assert_eq!(sea.dependencies, ["gen"]);
        assert_eq!(sea.dev_dependencies, ["support"]);
        // A dev dependency is a test's input, and never its dependants'.
        assert!(package_inputs(&graph, "sea").packages.contains("support"));
        assert!(!package_inputs(&graph, "game").packages.contains("support"));
        assert!(package_inputs(&graph, "game").packages.contains("gen"));
    }

    #[test]
    fn selection_of_a_change_holds_uncommitted_and_untracked_paths() {
        let dir = std::env::temp_dir().join(format!("xtask-selection-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(dir.join("crates/a/src")).unwrap();
        let git = |args: &[&str]| {
            let status = Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args([
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(status.status.success(), "git {args:?}: {status:?}");
        };
        git(&["init", "--quiet", "--initial-branch=work"]);
        // No main branch yet: no merge base.
        std::fs::write(dir.join("crates/a/src/lib.rs"), "a").unwrap();
        std::fs::write(dir.join("crates/a/src/old.rs"), "old").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "start"]);
        let no_base = change(&dir, MAIN_BRANCH).unwrap_err();
        assert!(no_base.contains("no merge base"), "{no_base}");
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert!(matches!(
            change(&dir, MAIN_BRANCH).unwrap(),
            Change::Equal { .. }
        ));
        // A commit, a rename, an uncommitted edit, a staged file and an untracked one all count.
        std::fs::write(dir.join("committed.rs"), "c").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "c"]);
        git(&["mv", "crates/a/src/old.rs", "crates/a/src/new.rs"]);
        std::fs::write(dir.join("staged.rs"), "s").unwrap();
        git(&["add", "staged.rs"]);
        std::fs::write(dir.join("crates/a/src/lib.rs"), "changed").unwrap();
        std::fs::write(dir.join("untracked.rs"), "u").unwrap();
        let Change::Differs { base, paths } = change(&dir, MAIN_BRANCH).unwrap() else {
            panic!("the checkout differs from main");
        };
        assert_eq!(base.len(), 40);
        assert_eq!(
            paths,
            [
                "committed.rs",
                "crates/a/src/lib.rs",
                "crates/a/src/new.rs",
                "crates/a/src/old.rs",
                "staged.rs",
                "untracked.rs"
            ]
        );
        // The workflow checks out the new tip. The old tip still covers
        // earlier commits in the same push, even if its last edit was prose.
        std::fs::create_dir(dir.join("book")).unwrap();
        std::fs::write(dir.join("book/camera.md"), "camera").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "change the examples"]);
        std::fs::write(dir.join("README.md"), "read").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "--quiet", "-m", "change the readme"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert_eq!(steps::book_changed(&change(&dir, MAIN_BRANCH)), None);
        let why = steps::book_changed(&change(&dir, &base)).expect("earlier push input");
        assert!(why.starts_with("book/camera.md"), "{why}");
        assert_eq!(steps::book_changed(&change(&dir, "HEAD^")), None);
        let first_push = "0".repeat(40);
        assert!(steps::book_changed(&change(&dir, &first_push)).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!Path::new(&dir).exists());
    }
}
