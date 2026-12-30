use super::{Graph, Path, Scope, suites};

#[test]
fn quick_selects_guard_suites_for_launcher_and_parser_inputs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let graph = Graph::read().expect("workspace packages");
    let launcher = "test_dev_launcher.py";
    let poll = "test_tools_poll.mjs";
    let guards = [
        "test_repo_check.py",
        "test_shape_rules.py",
        "test_shape_ratchet.py",
    ];
    for (path, expected) in [
        ("tools/xtask/src/shape_syntax.rs", &guards[..]),
        ("tools/xtask/src/shape_syntax/declarations.rs", &guards),
        ("tools/xtask/src/main.rs", &guards),
        ("tools/xtask/Cargo.toml", &guards),
        ("dev", &["test_repo_check.py", launcher]),
        ("rust-toolchain.toml", &["test_repo_check.py", launcher]),
        (".config/architecture.toml", &guards[..2]),
        (".config/sim2d-profile/clippy.toml", &["test_repo_check.py"]),
        (".config/sim2d-profile/kernel/clippy.toml", &[]),
        (".config/shape-baseline.json", &["test_shape_ratchet.py"]),
        ("tools/xtask/src/quick.rs", &[]),
        ("crates/thrum-game/src/runtime.rs", &[]),
        ("crates/thrum-cli/support/tools_poll.mjs", &[poll]),
        ("crates/thrum-cli/support/tools.js", &[poll]),
        ("crates/thrum-cli/src/tools_page.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/broker.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/polls.rs", &[poll]),
        ("crates/thrum-cli/support/tools.css", &[]),
    ] {
        let scope = Scope::new(&root, &graph, &[path.to_owned()]);
        let suites::Selection::Suites(names) = scope.suites else {
            panic!("script selection failed for {path}");
        };
        for suite in guards.into_iter().chain([launcher, poll]) {
            assert_eq!(
                names.contains(suite),
                expected.contains(&suite),
                "{path} -> {suite}"
            );
        }
    }
}
