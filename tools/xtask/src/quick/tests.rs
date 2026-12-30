use super::{Graph, Path, Scope, suites};

#[test]
fn quick_selects_guard_suites_for_launcher_and_parser_inputs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let graph = Graph::read().expect("workspace packages");
    let launcher = "test_dev_launcher.py";
    let poll = "test_tools_poll.mjs";
    let interface = "test_interface_input.mjs";
    let pipelines = "test_page_pipelines.mjs";
    let release = "test_release_page.mjs";
    let review = "test_review_capture.mjs";
    let closure = "test_web_closure.py";
    let guards = [
        "test_repo_check.py",
        "test_shape_rules.py",
        "test_shape_ratchet.py",
    ];
    for (path, expected) in [
        ("tools/xtask/src/shape_syntax.rs", &guards[..]),
        ("scripts/guard_suites.py", &guards),
        ("tools/xtask/src/script_suites.rs", &guards),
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
        (
            "crates/thrum-cli/tests/fixtures/page-features.tsv",
            &["test_repo_check.py"],
        ),
        ("crates/thrum-cli/tests/fixtures/other.tsv", &[]),
        ("crates/thrum-cli/support/tools_poll.mjs", &[poll]),
        ("crates/thrum-cli/support/tools.js", &[poll]),
        ("crates/thrum-cli/src/tools_page.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/broker.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/bridge.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/http.rs", &[poll]),
        ("crates/thrum-cli/src/tools_page/polls.rs", &[poll]),
        ("crates/thrum-cli/support/tools.css", &[]),
        ("crates/thrum-app/web/interface-input.js", &[interface]),
        ("crates/thrum-app/web/host-page.js", &[interface]),
        ("crates/thrum-controls/web/thrum-controls.js", &[interface]),
        ("crates/thrum-app/src/web/pipelines.js", &[pipelines]),
        ("crates/thrum-app/web/release/release.js", &[release]),
        ("crates/thrum-cli/support/review_capture.js", &[review]),
        ("crates/thrum-cli/src/review/capture.rs", &[review]),
        ("crates/thrum-game/Cargo.toml", &[closure]),
        ("crates/thrum-app/src/lib.rs", &[]),
    ] {
        let scope = Scope::new(&root, &graph, &[path.to_owned()]);
        let suites::Selection::Suites(names) = scope.suites else {
            panic!("script selection failed for {path}");
        };
        for suite in guards.into_iter().chain([
            launcher, poll, interface, pipelines, release, review, closure,
        ]) {
            assert_eq!(
                names.contains(suite),
                expected.contains(&suite),
                "{path} -> {suite}"
            );
        }
    }
}
