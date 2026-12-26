//! Exercise the real Web launch through the Cargo fixture. It stops at binding, before browser
//! startup, because the fixture's page is no program.
#[cfg(unix)]
#[test]
fn web_development_builds_the_game_once() {
    use super::{Scratch, use_test_host};
    use std::{fs, path::Path, process::Command};

    let game = Scratch::new(env!("CARGO_PKG_VERSION"), env!("THRUM_TOOL_REVISION"));
    let root = &game.0;
    use_test_host(root);
    fs::write(
        root.join("src/main.rs"),
        "fn main() -> thrum::Result { game::game().run() }",
    )
    .unwrap();
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin");
    let launch = |debug_names: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_thrum"));
        command
            .env_remove("CARGO_MAKEFLAGS")
            .env_remove("THRUM_LEASE_BUILD_MODE");
        if debug_names {
            command.env("CARGO_BUILD_JOBS", "1");
        } else {
            command.env_remove("CARGO_BUILD_JOBS");
        }
        let reply = command
            .args(["run", "--web"])
            .current_dir(root)
            .env("THRUM_FIXTURE", root)
            .env("THRUM_COUNT_CARGO", "1")
            .env("THRUM_BACKGROUND", "1")
            .env("THRUM_WEB_DEBUG_NAMES", if debug_names { "1" } else { "0" })
            .env("THRUM_HOME", root.join("thrum-home"))
            .env("PATH", &bin)
            .env("CARGO_HOME", root.join("cargo home"))
            .env("RUSTC", bin.join("rustc"))
            .env("THRUM_CHECKED_RULES_DIGEST", "must not reach the web build")
            .env("THRUM_SDK_CONTENT_JSON", "must not reach the web build")
            .output()
            .unwrap();
        assert!(!reply.status.success());
        String::from_utf8(reply.stderr).unwrap()
    };

    let last = launch(false);
    assert!(last.contains("could not bind the game"), "{last}");
    let commands = fs::read_to_string(root.join("commands")).unwrap();
    let jobs = std::thread::available_parallelism().unwrap().get() / 3;
    if jobs >= 2 {
        let expected = format!("--jobs={jobs}");
        for build in ["clippy", "--crate-type rlib", "--crate-type=cdylib"] {
            assert!(
                commands
                    .lines()
                    .any(|line| line.contains(build) && line.contains(&expected)),
                "{build} did not share the launch budget: {commands}"
            );
        }
    }
    assert_eq!(
        commands
            .lines()
            .filter(|s| s.contains("--crate-type=cdylib"))
            .count(),
        1
    );
    // Both halves of a fresh launch must see the same saved revision.
    // A copy can change the accepted rules and preserve the original date.
    let revision = || fs::read_to_string(root.join("compiled-web")).unwrap();
    let initial = revision();
    assert_ne!(initial.trim(), "");
    assert_eq!(
        fs::read_to_string(root.join("compiled-probe")).unwrap(),
        initial
    );
    assert_eq!(
        fs::read_to_string(root.join("probe-entry")).unwrap().trim(),
        root.to_str().unwrap()
    );
    let compile = commands
        .lines()
        .find(|cmd| cmd.contains("--crate-type=cdylib"))
        .unwrap();
    assert!(
        compile.contains(" -C debuginfo=none -C strip=debuginfo "),
        "skip DWARF without stripping WebAssembly target features: {compile}"
    );
    // The page's engine is not compiled with the game: Cargo is told where it is.
    assert!(compile.contains("target.wasm32-unknown-unknown.thrum.rustc-link-search="));
    fs::write(root.join("commands"), "").unwrap();
    let source = root.join("src/lib.rs");
    let time = fs::metadata(&source).unwrap().modified().unwrap();
    fs::write(&source, "mod rules {}\nfn paint() {}").unwrap();
    fs::File::options()
        .write(true)
        .open(source)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let debug = launch(true);
    assert!(debug.contains("could not bind the game"), "{debug}");
    assert_ne!(revision(), initial);
    assert_eq!(
        fs::read_to_string(root.join("compiled-probe")).unwrap(),
        revision()
    );
    let commands = fs::read_to_string(root.join("commands")).unwrap();
    let compile = commands
        .lines()
        .find(|cmd| cmd.contains("--crate-type=cdylib"))
        .unwrap();
    assert!(!commands.contains("--jobs"), "{commands}");
    assert!(!compile.contains("debuginfo") && !compile.contains("strip="));
    assert_eq!(
        fs::read(root.join("Cargo.lock")).unwrap(),
        b"original lock contents"
    );
}
