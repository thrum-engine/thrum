use super::*;
use crate::selection::graph::Package;

impl Selection {
    pub(crate) fn includes(&self, name: &str) -> bool {
        match self {
            Self::All(_) => true,
            Self::Suites(names) => names.contains(name),
        }
    }
}

#[test]
fn suite_inputs_follow_imports_and_spelled_filenames_transitively() {
    let dir = std::env::temp_dir().join(format!("xtask-script-inputs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let result = script_input_fixture(&dir, false);
    let fallback = script_input_fixture(&dir, true);
    std::fs::remove_dir_all(&dir).unwrap();
    let dependencies = result.unwrap();
    assert_eq!(dependencies, fallback.unwrap());
    let root = "scripts/test_suite.py";
    let paths = dependencies[root].as_ref().unwrap();
    assert_eq!(
        paths.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "scripts/arm.py",
            "scripts/deleted.py",
            "scripts/dotted/__init__.py",
            "scripts/dotted/reader.py",
            "scripts/dotted/retry.py",
            "scripts/dotted/sibling.py",
            "scripts/dotted/spelled.sh",
            "scripts/from_import.py",
            "scripts/licences",
            "scripts/mentioned.py",
            "scripts/plain.py",
            root,
        ]
    );
    assert_eq!(dependencies["scripts/broken.py"], None);
}

fn script_input_fixture(dir: &Path, punctuation: bool) -> Result<Dependencies, Box<dyn Error>> {
    let source = [
        (
            "scripts/test_suite.py",
            r#"import plain
import dotted.reader as entry
from scripts import from_import
async def nested(value):
    try:
        match value:
            case None:
                import arm
    except ImportError:
        from dotted import retry
# The scratch fixture writes mentioned.py and opens licences.
Path("scratch").joinpath("deleted.py")
Path("scripts") / ("assembled" + ".py")
importlib.import_module("loaded")
assert "not_more.py and more.py.bak and .more.py and more.py..bak" in message
"#,
        ),
        ("scripts/plain.py", "import test_suite"),
        ("scripts/dotted/__init__.py", ""),
        ("scripts/arm.py", ""),
        ("scripts/dotted/reader.py", "from . import sibling"),
        ("scripts/dotted/retry.py", ""),
        ("scripts/dotted/sibling.py", "# spelled.sh"),
        ("scripts/dotted/spelled.sh", ""),
        ("scripts/from_import.py", ""),
        ("scripts/mentioned.py", ""),
        ("scripts/deleted.py", ""),
        ("scripts/assembled.py", ""),
        ("scripts/loaded.py", ""),
        ("scripts/more.py", ""),
        ("scripts/broken.py", "import ("),
    ];
    let mut candidates = BTreeSet::new();
    for (path, contents) in source {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, contents)?;
        candidates.insert(path.to_owned());
    }
    std::fs::create_dir_all(dir.join("scripts/licences"))?;
    candidates.insert("scripts/licences".to_owned());
    if punctuation {
        candidates.insert("scripts/name with spaces.py".to_owned());
    }
    std::fs::remove_file(dir.join("scripts/deleted.py"))?;
    read_dependencies(
        dir,
        &candidates,
        &["scripts/test_suite.py".into(), "scripts/broken.py".into()],
    )
}

#[test]
fn a_rust_parser_edit_selects_each_suite_that_reads_its_facts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let graph = Graph { packages: vec![] };
    for (path, expected) in [
        ("tools/xtask/src/shape_syntax.rs", true),
        ("scripts/guard_suites.py", true),
        ("tools/xtask/src/script_suites.rs", true),
        ("tools/xtask/src/shape_syntax/declarations.rs", true),
        ("tools/xtask/src/help.rs", false),
    ] {
        let paths = [path.to_owned()];
        let closures = script_closures(&dir, &paths, &roots()).map_err(|why| why.to_string());
        for selection in [
            select_read(&dir, &graph, &paths),
            select(&dir, &graph, &paths, &closures),
        ] {
            for suite in [
                "test_repo_check.py",
                "test_shape_rules.py",
                "test_shape_ratchet.py",
            ] {
                assert_eq!(selection.includes(suite), expected, "{suite} for {path}");
            }
        }
    }
}

#[test]
fn the_site_weight_reader_runs_the_first_picture_cutoff_without_a_browser() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let graph = Graph { packages: vec![] };
    for (path, expected) in [
        ("scripts/shader_weights.mjs", true),
        ("site/first_visit.mjs", true),
        ("site/about.mjs", false),
    ] {
        let suites = select_read(&dir, &graph, &[path.to_owned()]);
        assert_eq!(
            suites.includes("test_shader_weights.mjs"),
            expected,
            "{path}"
        );
    }
}

#[test]
fn declared_suite_package_input_uses_forward_dependencies_not_dependants() {
    let package = |name: &str, dependencies: &[&str]| {
        Package::simple(name, format!("crates/{name}"), dependencies)
    };
    let graph = Graph {
        packages: vec![
            package("game", &["kit"]),
            package("kit", &["core"]),
            package("core", &[]),
            package("other", &["game"]),
        ],
    };
    let inputs = Inputs {
        paths: &["tests/fixtures/input/"],
        packages: &[PackageSpec {
            package: "game",
            default_features: true,
            features: &[],
        }],
    };
    for (path, expected) in [
        ("tests/fixtures/input/test.bin", true),
        ("tests/fixtures/input-peer/test.bin", false),
        ("crates/game/tests/it.rs", true),
        ("crates/core/src/lib.rs", true),
        ("crates/other/src/lib.rs", false),
    ] {
        assert_eq!(
            inputs.touched(&graph, &[path.to_owned()]),
            expected,
            "{path}"
        );
    }
}

#[test]
fn cached_script_inputs_follow_edits_names_and_recovery() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("xtask-script-links-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scripts"))?;
    std::fs::create_dir_all(dir.join("target"))?;
    let result = script_edits(&dir);
    std::fs::remove_dir_all(&dir)?;
    result
}

fn script_edits(dir: &Path) -> Result<(), Box<dyn Error>> {
    let root = "scripts/test_team.py";
    let helper = "scripts/helper.py";
    let cache = dir.join("target/script-inputs.json");
    std::fs::write(dir.join(root), "import helper\nimport added\n")?;
    let file = dir.join(helper);
    std::fs::write(&file, "import first\n")?;
    let mut names: BTreeSet<_> = [root, helper, "scripts/first.py", "scripts/other.py"]
        .map(str::to_owned)
        .into();
    let read = |names: &BTreeSet<String>| {
        read_dependencies(dir, names, &[root.to_owned()])
            .map(|mut reached| reached.remove(root).unwrap())
    };
    let original = read(&names)?;
    assert!(cache.is_file());
    assert_eq!(original, read(&names)?);
    let modified = file.metadata()?.modified()?;
    std::fs::write(&file, "import other\n")?;
    std::fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(modified)?;
    let changed = read(&names)?;
    assert_ne!(original, changed);
    assert_eq!(
        changed.as_ref().unwrap(),
        &[helper, "scripts/other.py", root]
    );

    // The caller already names the new file. No caller bytes change in either direction.
    names.insert("scripts/added.py".to_owned());
    assert_eq!(
        read(&names)?.unwrap(),
        ["scripts/added.py", helper, "scripts/other.py", root]
    );
    names.remove("scripts/added.py");
    assert_eq!(read(&names)?, changed);
    std::fs::write(&cache, b"partial")?;
    assert_eq!(read(&names)?, changed);
    std::fs::write(&file, "def broken(")?;
    assert_eq!(read(&names)?, None);
    std::fs::write(&file, b"# coding: latin-1\n# \xe9\nimport first\n")?;
    assert_eq!(read(&names)?, original);
    std::fs::remove_file(file)?;
    assert_eq!(read(&names)?.unwrap(), [helper, root]);
    Ok(())
}
