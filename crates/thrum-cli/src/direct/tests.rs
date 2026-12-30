use crate::fs::{self, Run as _};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use serde_json::json;

use super::{
    Cargo, Inputs, Kept, Memory, Set, WRAPPER, engine, needs_cargo, recall, remember, run,
};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("thrum-direct-{name}-{}", std::process::id()));
        let _old = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("compiler-commands")).unwrap();
        Self(fs::canonicalize(&folder).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

/// Run the wrapper as Cargo does, with `echo` for a compiler, and return what the compiler got.
fn wrap(folder: &Path, variables: &[(&str, &str)], arguments: &[&str]) -> String {
    let output = Command::new("/bin/sh")
        .args(["-c", WRAPPER, "wrapper", "/bin/echo"])
        .args(arguments)
        .current_dir(folder)
        .env("THRUM_KEEP_COMMANDS", folder.join("compiler-commands"))
        .envs(variables.iter().copied())
        .run_and_read()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
#[cfg(unix)]
fn the_wrapper_keeps_the_games_own_command_and_no_secrets() {
    let root = Folder::new("kept");
    let out = root.0.join("out");
    let out = out.to_str().unwrap();
    let about = "Two lines\nand a \"quote\"";
    let own = [
        ("CARGO_PRIMARY_PACKAGE", "1"),
        ("CARGO_PKG_DESCRIPTION", about),
        ("CARGO_REGISTRY_TOKEN", "secret"),
    ];
    let arguments = [
        "--crate-name",
        "berth",
        "src/lib.rs",
        "--json=diagnostic-rendered-ansi,artifacts",
        "--emit=dep-info,metadata,link",
        "--cfg",
        "feature=\"a b\"",
        "-C",
        "debuginfo=2",
        "-C",
        "incremental=/cargo/state",
        "-C",
        "extra-filename=-00aa",
        "--out-dir",
        out,
        "--extern",
        "thrum=/engine/libthrum.rmeta",
    ];
    assert_eq!(wrap(&root.0, &own, &arguments), arguments.join(" "));
    // Another crate's command is passed on and not kept.
    wrap(
        &root.0,
        &[],
        &["--crate-name", "png", "-C", "extra-filename=-00bb"],
    );
    let names: Vec<_> = fs::read_dir(root.0.join("compiler-commands"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["berth-00aa"]);

    let file = format!("{out}/libberth-00aa.rmeta");
    let artifact = json!({"filenames": ["/target/debug/libberth.rlib", file]});
    let kept = Kept::read(&root.0, &artifact).unwrap();
    assert_eq!(kept.folder, root.0);
    assert!(
        kept.environment
            .contains(&("CARGO_PKG_DESCRIPTION".into(), about.into()))
    );
    assert!(!format!("{kept:?}").contains("secret"));

    let again = kept.command(Path::new("/new"), &["-Cdebuginfo=0".as_ref()]);
    assert_eq!(again.get_program(), "/bin/echo");
    let given: Vec<_> = again
        .get_args()
        .map(|value| value.to_str().unwrap())
        .collect();
    assert_eq!(
        given,
        [
            "--crate-name",
            "berth",
            "src/lib.rs",
            "--json=artifacts,future-incompat,unused-externs-silent",
            "--emit=metadata,link",
            "--cfg",
            "feature=\"a b\"",
            "-C",
            "incremental=/cargo/state-direct",
            "-C",
            "extra-filename=-00aa",
            "--out-dir",
            "/new",
            "--extern",
            "thrum=/engine/libthrum.rmeta",
            "-Cdebuginfo=0",
        ]
    );
    // A game folder that moved has another output folder than the command says.
    let moved = json!({"filenames": ["/moved/libberth-00aa.rmeta"]});
    assert_eq!(Kept::read(&root.0, &moved), None);
}

#[test]
#[cfg(unix)]
fn the_wrapper_calls_the_persons_own_wrapper_first() {
    let root = Folder::new("chained");
    let chained = [("THRUM_NEXT_WRAPPER", "/bin/echo")];
    let arguments = ["--crate-name", "png"];
    assert_eq!(
        wrap(&root.0, &chained, &arguments),
        "/bin/echo --crate-name png"
    );
    // A cache cannot know source that has just changed.
    let own = [chained[0], ("CARGO_PRIMARY_PACKAGE", "1")];
    assert_eq!(wrap(&root.0, &own, &arguments), "--crate-name png");
}

#[test]
#[cfg(unix)]
fn a_compilers_messages_are_told_apart_from_its_failures() {
    let mut written = Vec::new();
    let mut answer = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        run(&mut command, |file| {
            written.push(file.to_owned());
            Ok(())
        })
        .unwrap()
    };
    let refused = answer(
        r#"printf '%s\n' '{"artifact":"/out/libberth.rmeta","emit":"metadata"}' >&2
        printf '%s\n' '{"level":"error","message":"no","rendered":"error: no\n","spans":[{}]}' >&2; exit 1"#,
    );
    assert!(refused.refused());
    assert_eq!(refused.rendered(), "error: no\n");
    assert_eq!(refused.messages[0]["reason"], "compiler-message");
    // Cargo may still build a game whose direct compilation crashed.
    let crashed = answer("echo 'internal error' >&2; exit 101");
    assert!(!crashed.success && !crashed.refused());
    assert_eq!(crashed.rendered(), "internal error\n");
    // An engine built by another compiler is Cargo's to rebuild, not the source's fault.
    let unreadable = answer(
        r#"printf '%s\n' '{"level":"error","message":"no","code":{"code":"E0514"},"spans":[{}]}' >&2; exit 1"#,
    );
    assert!(!unreadable.success && !unreadable.refused());
    assert_eq!(written, [Path::new("/out/libberth.rmeta")]);
}

/// Run `check` for a game in `root/game` that uses another package in `root/tides`, compiled by
/// `compiler` as `path` finds it.
pub(crate) fn with_game(root: &Path, compiler: &Path, path: &Path, check: impl FnOnce(&Cargo<'_>)) {
    let (game, tides) = (root.join("game"), root.join("tides"));
    fs::create_dir_all(game.join("src")).unwrap();
    fs::create_dir_all(tides.join("src")).unwrap();
    fs::write(tides.join("src/lib.rs"), "").unwrap();
    for folder in ["unused", "tools", "extra", "platform"] {
        let path = root.join(folder).join("src");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("lib.rs"), "").unwrap();
    }
    let package = |id: &str, folder: &Path| {
        json!({"id": id, "source": null, "manifest_path": folder.join("Cargo.toml"),
            "targets": [{"kind": ["lib"]}]})
    };
    let metadata = json!({
        "packages": [package("game", &game), package("tides", &tides),package("unused",&root.join("unused")),
        package("tools",&root.join("tools")),package("extra",&root.join("extra")),
        package("platform",&root.join("platform")),package("root",root)],
        "resolve": {"nodes": [{"id": "game", "deps": [
            {"pkg":"tides"},{"pkg":"tools","dep_kinds":[{"kind":"dev"}]},
            {"pkg":"platform","dep_kinds":[{"kind":null,"target":"cfg(target_arch = \"wasm32\")"}]},
            {"pkg":"root"}
        ]},{"id":"tides","deps":[{"pkg":"extra","dep_kinds":[{"kind":"build"}]}]}]},
    });
    let assets =
        crate::catalog::Assets::prepare(&game, game.join("target"), false, true, None).unwrap();
    let vars = [("PATH".into(), path.as_os_str().to_owned())];
    check(&Cargo {
        directory: &game,
        game: &metadata["packages"][0],
        metadata: &metadata,
        assets: &assets,
        legacy: None,
        structured_findings: false,
        agent: false,
        launch_jobs: None,
        web: false,
        compiler: compiler.into(),
        path: None,
        engine: engine::Settings::from_vars(&vars, None),
    });
}

#[test]
fn a_kept_command_is_for_the_same_compiler_engine_and_other_packages() {
    let root = Folder::new("inputs");
    let (game, tides) = (root.0.join("game"), root.0.join("tides"));
    let rustc = root.0.join("rustc");
    fs::write(&rustc, "").unwrap();
    with_game(&root.0, &rustc, &root.0, |cargo| {
        let engine = |mark: &str| Set {
            folder: PathBuf::from("/engine").join(mark),
            mark: mark.to_owned(),
        };
        let one = engine("1");
        let inputs = || Inputs::read(cargo, &game, Some(&one), &[b"manifest"]).unwrap();
        let kept = Memory::new();
        kept.keep(&game, inputs(), Some(7));
        let recall = |inputs: &Inputs| kept.recall(&game, inputs);

        // The game's own source is what a save changes.
        fs::write(game.join("src/lib.rs"), "pub fn game() {}").unwrap();
        assert_eq!(recall(&inputs()), Some(7));
        assert_eq!(kept.recall(&tides, &inputs()), None);
        let changed = Inputs::read(cargo, &game, Some(&one), &[b"changed"]).unwrap();
        assert_eq!(recall(&changed), None);
        let other = Inputs::read(cargo, &game, Some(&engine("2")), &[b"manifest"]).unwrap();
        assert_eq!(recall(&other), None);
        fs::write(&rustc, "another").unwrap();
        assert_eq!(recall(&inputs()), None);
        kept.keep(&game, inputs(), Some(8));
        fs::write(tides.join("src/lib.rs"), "pub fn ebb() {}").unwrap();
        assert_eq!(recall(&inputs()), None);
        kept.keep(&game, inputs(), Some(9));
        fs::create_dir_all(game.join(".cargo")).unwrap();
        fs::write(game.join(".cargo/config.toml"), "[build]\n").unwrap();
        assert_eq!(recall(&inputs()), None);

        assert!(!needs_cargo(cargo));
        fs::write(game.join("build.rs"), "fn main() {}").unwrap();
        assert!(needs_cargo(cargo));
    });
}

/// Without rustup the compiler is only the name `rustc`.
#[test]
#[cfg(unix)]
fn a_new_toolchain_behind_the_same_name_is_noticed() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let root = Folder::new("toolchain");
    for version in ["1", "2"] {
        let bin = root.0.join(version);
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("rustc"), "").unwrap();
    }
    let bin = root.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let rustc = bin.join("rustc");
    symlink(root.0.join("1/rustc"), &rustc).unwrap();
    let path = std::env::join_paths([&root.0.join("empty"), &bin]).unwrap();
    with_game(&root.0, Path::new("rustc"), Path::new(&path), |cargo| {
        let inputs = || Inputs::read(cargo, &root.0, None, &[]).unwrap();
        let first = inputs();
        assert!(first == inputs());
        // As `brew upgrade rust` does.
        fs::remove_file(&rustc).unwrap();
        symlink(root.0.join("2/rustc"), &rustc).unwrap();
        assert!(first != inputs());
    });

    // A version manager's own program answers for whichever compiler it now starts.
    let manager = root.0.join("manager");
    let answers = |version: &str| {
        fs::write(&manager, format!("#!/bin/sh\necho {version}\n")).unwrap();
        let data = fs::open_as(&manager, fs::File::options().write(true)).unwrap();
        data.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        fs::set_permissions(&manager, fs::Permissions::from_mode(0o755)).unwrap();
    };
    answers("1.99.1");
    with_game(&root.0, &manager, &bin, |cargo| {
        let first = Inputs::read(cargo, &root.0, None, &[]).unwrap();
        answers("1.99.2");
        assert!(first != Inputs::read(cargo, &root.0, None, &[]).unwrap());
    });
}

#[test]
#[cfg(unix)]
fn a_game_opened_again_finds_the_commands_kept_for_the_same_inputs() {
    let root = Folder::new("again");
    let project = root.0.join("rules");
    fs::create_dir_all(&project).unwrap();
    let own = [("CARGO_PRIMARY_PACKAGE", "1")];
    let keep = |suffix: &str, tests: &str| {
        let kept = root.0.join("compiler-commands");
        let mut variables = own.to_vec();
        variables.push(("THRUM_KEEP_COMMANDS", kept.to_str().unwrap()));
        let suffix = format!("extra-filename=-{suffix}");
        wrap(
            &project,
            &variables,
            &["--crate-name", "rules", tests, "-C", &suffix],
        );
    };
    keep("old", "--test");
    let started = SystemTime::now();
    keep("aa", "--test");
    keep("bb", "--crate-type=lib");
    // A refused build names no artifacts, so its commands are found by when Cargo gave them.
    let mut commands = Kept::since(&root.0, &project, started);
    commands.sort_by_key(Kept::tests);
    let names: Vec<_> = commands.iter().map(|kept| kept.name.as_str()).collect();
    assert_eq!(names, ["rules-bb", "rules-aa"]);

    let (inputs, others) = (Inputs("1".into(), true), Inputs("2".into(), true));
    remember(&project, &inputs, &commands).unwrap();
    assert_eq!(recall(&project, &root.0, &inputs), Some(commands));
    assert_eq!(recall(&project, &root.0, &others), None);
    // A copy of the folder still names the first one's files.
    let copy = root.0.join("copy");
    fs::create_dir_all(&copy).unwrap();
    fs::copy(project.join("kept-commands"), copy.join("kept-commands")).unwrap();
    assert_eq!(recall(&copy, &root.0, &inputs), None);
    fs::remove_file(root.0.join("compiler-commands/rules-aa")).unwrap();
    assert_eq!(recall(&project, &root.0, &inputs), None);
}

#[test]
fn only_resolved_sources_and_their_includes_retire_a_command() {
    let root = Folder::new("resolved");
    let rustc = root.0.join("rustc");
    fs::write(&rustc, "").unwrap();
    with_game(&root.0, &rustc, &root.0, |cargo| {
        let first = || Inputs::read(cargo, cargo.directory, None, &[]).unwrap();
        let previous = first();
        for other in [
            "unused/src/lib.rs",
            "platform/src/lib.rs",
            "tools/src/lib.rs",
            "tides/src/unrelated.rs",
            "sibling.png",
            "game/src/lib.rs",
        ] {
            fs::write(root.0.join(other), "pub fn sun() {}").unwrap();
            assert!(
                previous == first(),
                "changing {other} cannot change this game command"
            );
        }
        fs::write(root.0.join("extra/src/lib.rs"), "pub fn moon() {}").unwrap();
        assert!(previous != first(), "transitive build dependency");
        fs::write(
            root.0.join("tides/src/lib.rs"),
            "#[path=\"clock/mod.rs\"] mod clock;",
        )
        .unwrap();
        fs::create_dir_all(root.0.join("tides/src/clock")).unwrap();
        fs::write(
            root.0.join("tides/src/clock/mod.rs"),
            "include!(\"phase.rs\");",
        )
        .unwrap();
        fs::write(root.0.join("tides/src/clock/phase.rs"),
            r#"const PHASE:&str=include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../phase.txt"));"#).unwrap();
        let phase = root.0.join("phase.txt");
        fs::write(&phase, "fall").unwrap();
        let stamp = fs::metadata(&phase).unwrap().modified().unwrap();
        let before = first();
        assert!(before.1);
        fs::write(&phase, "rise").unwrap();
        fs::open(&phase).unwrap().set_modified(stamp).unwrap();
        assert!(
            before != first(),
            "input bytes even when time and size match"
        );
        fs::write(
            cargo.directory.join("src/lib.rs"),
            r#"scenery!(include_bytes!("../../bytes"));"#,
        )
        .unwrap();
        let absent = first();
        assert!(
            super::Sources::new(cargo, true)
                .unwrap()
                .files()
                .iter()
                .any(|p| p.ends_with("bytes"))
        );
        fs::write(root.0.join("bytes"), [0, 1]).unwrap();
        assert!(absent != first());
        let present = first();
        assert!(present.1);
        fs::write(root.0.join("bytes"), [1, 0]).unwrap();
        assert!(present != first());
    });
}

#[test]
fn the_watcher_and_compiler_follow_conditional_paths_and_inline_directories() {
    let root = Folder::new("conditional");
    let rustc = root.0.join("rustc");
    fs::write(&rustc, "").unwrap();
    with_game(&root.0, &rustc, &root.0, |cargo| {
        let path = root.0.join("tides/src");
        fs::create_dir_all(path.join("bank/weather")).unwrap();
        fs::write(
            path.join("lib.rs"),
            r#"
                #[cfg_attr(any(), path = "cold.rs")]
                #[cfg_attr(all(), cfg_attr(all(), path = "chosen.rs"))]
                mod clock;
                mod bank;
                #[cfg_attr(target_arch = "wasm32", path = "web.rs")]
                mod platform;
            "#,
        )
        .unwrap();
        fs::write(
            path.join("chosen.rs"),
            r#"const PHASE: &str = include_str!("phase.txt");"#,
        )
        .unwrap();
        fs::write(
            path.join("bank.rs"),
            r#"mod weather { #[path = "station.rs"] mod station; }"#,
        )
        .unwrap();
        fs::write(
            path.join("bank/weather/station.rs"),
            r#"const MAP: &[u8] = include_bytes!("map.bin");"#,
        )
        .unwrap();
        let used = ["phase.txt", "bank/weather/map.bin", "platform.rs"];
        let unused = ["cold.rs", "clock.rs", "station.rs", "web.rs"];
        for file in used.into_iter().chain(unused) {
            fs::write(path.join(file), "// A").unwrap();
        }
        let watched = super::Sources::new(cargo, true).unwrap().files();
        let inputs = || Inputs::read(cargo, cargo.directory, None, &[]).unwrap();
        for file in used.into_iter().chain(unused) {
            let before = inputs();
            assert!(before.1);
            let name = path.join(file);
            fs::write(&name, "// B").unwrap();
            assert_eq!(
                watched.contains(&name),
                used.contains(&file),
                "watching {file}"
            );
            assert_eq!(before != inputs(), used.contains(&file), "hashing {file}");
        }

        let mut page = cargo.clone();
        page.web = true;
        let watched = super::Sources::new(&page, true).unwrap().files();
        assert!(watched.contains(&path.join("web.rs")));
        assert!(!watched.contains(&path.join("platform.rs")));
    });
}

#[test]
fn the_watcher_and_compiler_follow_named_includes_and_docs_together() {
    let root = Folder::new("include-names");
    let rustc = root.0.join("rustc");
    fs::write(&rustc, "").unwrap();
    with_game(&root.0, &rustc, &root.0, |cargo| {
        let path = root.0.join("tides/src");
        fs::write(
            path.join("lib.rs"),
            r#"
           use std::{include_str as note, include_bytes as map};
           use std::include as pages;
           #[doc=note!("port")]
           pub mod harbour {}
           #[cfg_attr(any(),doc=include_str!("other"))]
           #[cfg_attr(all(),cfg_attr(all(),doc=include_str!("wind")))]
           pub mod surface;
           const DRAW: &[u8]=map!("atlas");
           const RAW:&str=r#include_str!("raw");
           const MARK:&str=include_str!(stringify!(anchor));
           const ZONE:&str=concat!(note!("zone"),"!");
           pages!("bank.rs");
        "#,
        )
        .unwrap();
        fs::write(path.join("surface.rs"), "").unwrap();
        fs::write(
            path.join("bank.rs"),
            r#"const C:&str=include_str!("bank");"#,
        )
        .unwrap();
        let used = ["port", "wind", "atlas", "raw", "anchor", "zone", "bank"];
        for file in used.into_iter().chain(["other"]) {
            fs::write(path.join(file), "A").unwrap();
        }
        let watched = super::Sources::new(cargo, true).unwrap().files();
        let inputs = || Inputs::read(cargo, cargo.directory, None, &[]).unwrap();
        for file in used.into_iter().chain(["other"]) {
            let name = path.join(file);
            let before = inputs();
            fs::write(&name, "B").unwrap();
            assert_eq!(
                watched.contains(&name),
                used.contains(&file),
                "watching {file}"
            );
            assert!(before.1, "an understood expression can reuse a command");
            assert_eq!(before != inputs(), used.contains(&file), "hashing {file}");
        }
    });
}

#[test]
fn a_generated_path_dependency_returns_command_selection_to_cargo() {
    let root = Folder::new("generated-modules");
    let rustc = root.0.join("rustc");
    fs::write(&rustc, "").unwrap();
    with_game(&root.0, &rustc, &root.0, |cargo| {
        let path = root.0.join("tides/src");
        fs::write(
            path.join("lib.rs"),
            r"
            macro_rules! ports { ($($p:ident),*)=> {$(pub mod $p;)*} }
            ports!(bank,reef);
        ",
        )
        .unwrap();
        for file in ["bank.rs", "reef.rs"] {
            fs::write(path.join(file), "pub fn chart(){}").unwrap();
        }
        let inputs = Inputs::read(cargo, cargo.directory, None, &[]).unwrap();
        assert!(!inputs.1, "the expander decides which modules to read");
    });
}
