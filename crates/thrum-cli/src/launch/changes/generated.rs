//! A path dependency can choose its own modules and includes at expansion.

use super::{Changes, Check, QUIET, fs};
use crate::{direct::reported::Reported, fs::Run as _, rules::Cargo};
use serde_json::json;
use std::{path::Path, process::Command, time::Instant};

fn saved(watch: &mut Changes) -> bool {
    assert!(!watch.ready().unwrap());
    if let Some((_, since)) = &mut watch.pending {
        *since = Instant::now().checked_sub(QUIET).unwrap();
    }
    watch.ready().unwrap()
}

fn game(label: &str, check: impl FnOnce(&Cargo<'_>, &Path)) {
    let home = thrum_test_support::Scratch::new(label);
    let compiler = home.join("rustc");
    fs::write(&compiler, "").unwrap();
    crate::direct::tests::with_game(home.path(), &compiler, home.path(), |cargo| {
        check(cargo, &home.join("tides/src"));
    });
}

fn compiled(cargo: &Cargo<'_>) -> Reported {
    let root = cargo.directory.parent().unwrap();
    let report = Reported::start();
    let output = Command::new("rustc")
        .current_dir(root.join("game"))
        .arg("--out-dir")
        .arg(root)
        .args([
            "--edition=2024",
            "--crate-type=lib",
            "--crate-name=tides",
            "--emit=dep-info,metadata",
            "-Cextra-filename=-01",
        ])
        .arg(root.join("tides/src/lib.rs"))
        .run_and_read()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let artifact = json!({
        "reason":"compiler-artifact","package_id":"tides",
        "target":{"name":"tides","kind":["lib"]},
        "filenames":[root.join("libtides-01.rmeta")]
    });
    report.cargo(cargo, &[artifact]).unwrap()
}

#[test]
fn the_compilers_generated_inputs_wake_both_restart_and_promotion() {
    game("expanded-paths", |cargo, path| {
        fs::write(
            path.join("lib.rs"),
            r#"
            macro_rules! ports { ($($p:ident),*)=> {$(pub mod $p;)*} }
            ports!(bank,reef);
            macro_rules! layer { ($file:literal) => { #[path=$file]mod slot; }}
            layer!("shore.rs");
            macro_rules! plot { ($file:literal) => {include_str!($file)} }
            pub const A:&str=plot!("atlas chart");
        "#,
        )
        .unwrap();
        let used = ["bank.rs", "reef.rs", "shore.rs", "atlas chart"];
        for file in used.into_iter().chain(["unused.rs", "unused chart"]) {
            fs::write(path.join(file), "// A").unwrap();
        }
        let mut restart = Changes::new(cargo).unwrap();
        let mut watch = Changes::new(cargo).unwrap();
        let mut accepted = watch.read(false).unwrap();
        let report = compiled(cargo);
        restart.restarted(&report).unwrap();
        let added = watch.built(&accepted, Check::Startup, &report).unwrap();
        watch.installed(&mut accepted, added);
        assert!(!saved(&mut restart));
        assert!(!saved(&mut watch));
        watch.verify(&accepted, Check::Published).unwrap();
        let mut misses = Vec::new();
        for file in used.into_iter().chain(["unused.rs", "unused chart"]) {
            fs::write(path.join(file), "// B").unwrap();
            let triggered = saved(&mut restart);
            watch.retarget(cargo).unwrap();
            let next = watch.read(false).unwrap();
            let code = next.since(&accepted).code;
            if [triggered, code] != [used.contains(&file); 2] {
                misses.push((file, triggered, code));
            }
            accepted = next;
        }
        assert!(misses.is_empty(), "file, restart, promotion: {misses:?}");
    });
}

#[test]
fn only_an_installed_build_can_retire_an_expansion() {
    game("changed-expansion", |cargo, path| {
        let select = |name| {
            let rule = "macro_rules! port { ($port:ident) => {pub mod $port;} }";
            fs::write(path.join("lib.rs"), format!("{rule} port!({name});")).unwrap();
        };
        let old = path.join("bank.rs");
        let new = path.join("reef.rs");
        fs::write(&old, "// old").unwrap();
        fs::write(&new, "// new").unwrap();
        select("bank");
        let mut restart = Changes::new(cargo).unwrap();
        let mut watch = Changes::new(cargo).unwrap();
        let mut edition = watch.read(false).unwrap();
        let report = compiled(cargo);
        restart.restarted(&report).unwrap();
        let found = watch.built(&edition, Check::Startup, &report).unwrap();
        watch.installed(&mut edition, found);

        select("reef");
        for reader in [&mut restart, &mut watch] {
            assert!(saved(reader));
            reader.retarget(cargo).unwrap();
        }
        let mut edition = watch.read(false).unwrap();
        let report = compiled(cargo);
        // A refused handoff still has the installed bank.
        drop(watch.built(&edition, Check::Candidate, &report).unwrap());
        assert!(watch.expanded.contains_key(&old));
        assert!(!watch.expanded.contains_key(&new));
        let found = watch.built(&edition, Check::Candidate, &report).unwrap();
        watch.installed(&mut edition, found);
        restart.restarted(&report).unwrap();
        watch.verify(&edition, Check::Published).unwrap();
        fs::write(&old, "// retired").unwrap();
        assert!(!saved(&mut restart));
        assert!(!saved(&mut watch));
        fs::remove_file(&new).unwrap();
        assert!(saved(&mut restart));
        assert!(saved(&mut watch));
        fs::write(&new, "// returned").unwrap();
        assert!(saved(&mut restart));
        assert!(saved(&mut watch));
        assert!(watch.read(false).unwrap().since(&edition).code);
    });
}

#[test]
fn the_first_observation_never_hides_a_save_during_compilation() {
    game("raced-expansion", |cargo, path| {
        fs::write(
            path.join("lib.rs"),
            r#"
            macro_rules! chart { ($name:literal) => {include_str!($name)} }
            pub const DATA:&str = chart!("atlas");
        "#,
        )
        .unwrap();
        let hidden = path.join("atlas");
        fs::write(&hidden, "old").unwrap();
        let mut restart = Changes::new(cargo).unwrap();
        let mut watch = Changes::new(cargo).unwrap();
        let edition = watch.read(false).unwrap();
        let report = compiled(cargo);
        fs::write(&hidden, "new").unwrap();
        assert!(restart.restarted(&report).is_err());
        assert!(watch.built(&edition, Check::Candidate, &report).is_err());
        assert!(saved(&mut restart));
        assert!(saved(&mut watch));
        assert!(!saved(&mut restart));
        assert!(!saved(&mut watch));
        let report = compiled(cargo);
        restart.restarted(&report).unwrap();
        let mut next = watch.read(false).unwrap();
        let pending = watch.built(&next, Check::Candidate, &report).unwrap();
        watch.installed(&mut next, pending);
        watch.verify(&next, Check::Published).unwrap();
        fs::write(&hidden, "updated").unwrap();
        assert!(saved(&mut restart));
        assert!(saved(&mut watch));
    });
}

#[test]
fn retiring_a_compiler_input_keeps_the_same_assets_live_reader() {
    game("dual-use", |cargo, path| {
        let root = cargo.directory.join("assets/content");
        fs::create_dir_all(&root).unwrap();
        let data = root.join("tide.ron");
        fs::write(&data, "(height:1)").unwrap();
        let rule = "macro_rules! table { ($file:literal) => {include_str!($file)} }";
        let source = path.join("lib.rs");
        fs::write(
            &source,
            format!("{rule} pub const TABLE:&str=table!({data:?});"),
        )
        .unwrap();
        let mut watch = Changes::new(cargo).unwrap();
        let mut edition = watch.read(true).unwrap();
        let found = watch
            .built(&edition, Check::Startup, &compiled(cargo))
            .unwrap();
        watch.installed(&mut edition, found);
        fs::write(&data, "(height:2)").unwrap();
        let changed = watch.read(true).unwrap().since(&edition);
        assert!(changed.code && changed.content);

        fs::write(source, "").unwrap();
        watch.retarget(cargo).unwrap();
        let mut edition = watch.read(true).unwrap();
        let found = watch
            .built(&edition, Check::Candidate, &compiled(cargo))
            .unwrap();
        watch.installed(&mut edition, found);
        watch.verify(&edition, Check::Published).unwrap();
        assert_eq!(
            edition.records.as_ref().unwrap().values().next().unwrap(),
            "(height:2)"
        );
        fs::write(&data, "(height:3)").unwrap();
        assert!(saved(&mut watch));
        let changed = watch.read(true).unwrap().since(&edition);
        assert!(!changed.code && changed.content);
    });
}

#[test]
fn a_browser_workspace_inside_the_target_folder_still_names_the_original_sources() {
    game("web-copy", |cargo, path| {
        let root = cargo.directory.parent().unwrap();
        let target = root.join("target");
        let copy = target.join("sdk/game/one-graph");
        let input = path.join("bank.rs");
        fs::write(&input, "// bank").unwrap();
        fs::create_dir_all(&target).unwrap();
        let mut metadata = cargo.metadata.clone();
        metadata["workspace_root"] = json!(copy);
        metadata["target_directory"] = json!(target);
        let mirror = Cargo {
            metadata: &metadata,
            ..cargo.clone()
        };
        fs::write(target.join("tides-01.d"), "library: tides/src/bank.rs\n").unwrap();
        let row = json!({"reason":"compiler-artifact","package_id":"tides",
            "target":{"name":"tides","kind":["lib"]},"filenames":[target.join("libtides-01.rmeta")]});
        let report = Reported::start().cargo(&mirror, &[row]).unwrap();
        assert_eq!(report.paths(root).collect::<Vec<_>>(), [input]);
    });
}

#[test]
fn a_fresh_library_without_intermediate_dep_info_uses_the_cargo_summary() {
    game("fresh-library", |cargo, path| {
        let root = cargo.directory.parent().unwrap();
        fs::write(path.join("bank.rs"), "").unwrap();
        let rows = [
            json!({"reason":"compiler-artifact","package_id":"tides","fresh":true,
                "target":{"kind":["lib"]},"filenames":[root.join("libtides-01.rmeta")]}),
            json!({"reason":"compiler-artifact","package_id":"game","fresh":true,
                "target":{"kind":["lib"]},"filenames":[root.join("libgame.rlib"),root.join("libgame-02.rmeta")]}),
        ];
        let mut metadata = cargo.metadata.clone();
        metadata["workspace_root"] = json!(root);
        let host = Cargo {
            metadata: &metadata,
            ..cargo.clone()
        };
        fs::write(
            root.join("libgame.d"),
            "libgame.rlib: tides/src/bank.rs tides/src unused/src/lib.rs\n",
        )
        .unwrap();
        let report = Reported::start().cargo(&host, &rows).unwrap();
        assert!(report.complete());
        assert_eq!(
            report.paths(root).collect::<Vec<_>>(),
            [path.join("bank.rs")]
        );
        let mut watch = Changes::new(&host).unwrap();
        watch.restarted(&report).unwrap();
        fs::remove_file(root.join("libgame.d")).unwrap();
        let incomplete = Reported::start().cargo(&host, &rows).unwrap();
        assert!(!incomplete.complete());
        watch.restarted(&incomplete).unwrap();
        fs::write(path.join("bank.rs"), "// after").unwrap();
        assert!(saved(&mut watch));
    });
}

#[cfg(unix)]
#[test]
fn a_fresh_dependency_cannot_attest_to_different_bytes_under_its_old_time() {
    game("copied-include", |cargo, path| {
        let root = cargo.directory.parent().unwrap();
        let hidden = path.join("atlas");
        fs::write(&hidden, "old").unwrap();
        let modified = fs::metadata(&hidden).unwrap().modified().unwrap();
        let copy = |bytes| {
            fs::write(&hidden, bytes).unwrap();
            fs::open_as(&hidden, fs::File::options().write(true))
                .unwrap()
                .set_modified(modified)
                .unwrap();
        };
        fs::write(
            path.join("lib.rs"),
            r#"
           macro_rules! chart { ($name:literal) => {include_str!($name)} }
           pub const DATA:&str = chart!("atlas");
        "#,
        )
        .unwrap();
        let mut restart = Changes::new(cargo).unwrap();
        let mut live = Changes::new(cargo).unwrap();
        let mut accepted = live.read(false).unwrap();
        let first = compiled(cargo);
        restart.restarted(&first).unwrap();
        let found = live.built(&accepted, Check::Startup, &first).unwrap();
        live.installed(&mut accepted, found);
        let fresh = || {
            let row = json!({"reason":"compiler-artifact","package_id":"tides","fresh":true,
                "target":{"kind":["lib"]},"filenames":[root.join("libtides-01.rmeta")]});
            Reported::start().cargo(cargo, &[row]).unwrap()
        };
        copy("new");
        assert!(saved(&mut restart));
        assert!(saved(&mut live));
        let next = live.read(false).unwrap();
        assert!(next.since(&accepted).code);
        let why = restart.restarted(&fresh()).unwrap_err().to_string();
        assert!(
            why.contains("Cargo reused a dependency") && why.contains("atlas"),
            "{why}"
        );
        assert!(live.built(&next, Check::Candidate, &fresh()).is_err());
        // A retry with that same stale artifact must still fail.
        assert!(live.built(&next, Check::Candidate, &fresh()).is_err());
        copy("old");
        let restored = live.read(false).unwrap();
        assert!(!restored.since(&accepted).code);
        live.built(&restored, Check::Candidate, &fresh()).unwrap();
        copy("new");
        let mut next = live.read(false).unwrap();
        let rebuilt = compiled(cargo);
        let found = live.built(&next, Check::Candidate, &rebuilt).unwrap();
        live.installed(&mut next, found);
        live.verify(&next, Check::Published).unwrap();
        // A real later save can be fresh because another attempt built it
        // before the host declined the candidate.
        fs::write(&hidden, "later").unwrap();
        fs::open_as(&hidden, fs::File::options().write(true))
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(2))
            .unwrap();
        let later = live.read(false).unwrap();
        live.built(&later, Check::Candidate, &fresh()).unwrap();
    });
}
