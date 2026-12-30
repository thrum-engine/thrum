use std::process::Command;

fn closure(features: &[&str]) -> String {
    // Nextest resolves shared queries before starting any case. Match
    // every flag, including the target, projection and feature set. Plain
    // cargo test and new queries still use Cargo directly.
    if let Some(path) = std::env::var_os("THRUM_SDK_FEATURE_TREES") {
        let data = std::fs::read(path).expect("read SDK dependency queries");
        let queries: Vec<(Vec<String>, String)> =
            serde_json::from_slice(&data).expect("parse SDK dependency queries");
        if let Some((_, tree)) = queries
            .into_iter()
            .find(|(args, _)| args.as_slice() == features)
        {
            return tree;
        }
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let resolved = Command::new(cargo)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            env!("CARGO_PKG_NAME"),
            "--edges",
            "normal",
            "--prefix",
            "none",
        ])
        .args(features)
        .output()
        .expect("resolve the SDK feature closure");
    assert!(
        resolved.status.success(),
        "{}",
        String::from_utf8_lossy(&resolved.stderr)
    );
    String::from_utf8(resolved.stdout).expect("Cargo tree is UTF-8")
}

#[test]
fn the_three_feature_sets_admit_only_their_own_runtime_dependencies() {
    for (flags, renderer, interface) in [
        (&["--no-default-features"][..], false, false),
        (
            &["--no-default-features", "--features", "play"][..],
            cfg!(target_os = "macos"),
            false,
        ),
        (
            &[][..],
            cfg!(target_os = "macos"),
            cfg!(target_os = "macos"),
        ),
    ] {
        let tree = closure(flags);
        println!("{flags:?}\n{tree}");
        assert_eq!(
            tree.lines().any(|entry| entry.starts_with("thrum-render ")),
            renderer,
            "{tree}"
        );
        assert_eq!(
            tree.lines().any(|entry| entry.starts_with("thrum-ui ")),
            interface,
            "{tree}"
        );
    }
}

fn packages(tree: &str) -> std::collections::BTreeSet<&str> {
    tree.lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

#[test]
fn the_dev_feature_adds_only_tool_protocols_scoped_diagnostics_and_a_browser_clock() {
    // A page that draws sends its pictures to the tools as PNG. A Mac's game films itself, so it holds
    // these without the tools. Development can inspect 3D assets, so compare
    // headless pages with and without tools at the same spatial capability.
    let drawing_page = [
        "byteorder-lite",
        "image",
        "moxcms",
        "num-traits",
        "pxfm",
        "thrum-link",
        "tracing-core",
    ];
    // The link is shared with engine scenes. A page plays no trials, so only a native build talks
    // to `thrum playtest`. The link maps the file that says what a native program was at when it died,
    // as a game that draws maps its assets.
    // Scoped diagnostics use tracing-core only in developer builds. Native
    // drawing already includes it through its windowing dependencies.
    let native = &["thrum-link", "thrum-playtest"][..];
    for (mode, native, page) in [
        (&[][..], native, &drawing_page[..]),
        (
            &["--no-default-features"][..],
            &["thrum-link", "thrum-playtest", "tracing-core"][..],
            &["thrum-link", "tracing-core", "web-time"][..],
        ),
    ] {
        for (target, added) in [
            ("aarch64-apple-darwin", native),
            ("wasm32-unknown-unknown", page),
        ] {
            let mut args = vec!["--target", target];
            args.extend_from_slice(mode);
            let plain = if target == "wasm32-unknown-unknown" && !mode.is_empty() {
                let mut spatial = args.clone();
                spatial.extend(["--features", "spatial"]);
                closure(&spatial)
            } else {
                closure(&args)
            };
            args.extend(["--features", "dev"]);
            let dev = closure(&args);
            println!("{args:?}\nwithout dev:\n{plain}\nwith dev:\n{dev}");
            let (plain, dev) = (packages(&plain), packages(&dev));
            let more: Vec<_> = dev.symmetric_difference(&plain).copied().collect();
            assert_eq!(more, added, "what dev adds on {target}");
        }
    }

    // The headless SDK names a browser clock only for profiling. The
    // simulation itself never opens a platform clock.
    let mut args = vec![
        "--target",
        "wasm32-unknown-unknown",
        "--no-default-features",
        "--depth",
        "1",
    ];
    let without = closure(&args);
    let plain = packages(&without);
    assert!(!plain.contains("web-time"));
    assert!(!plain.contains("tracing-core"));
    args.extend(["--features", "dev"]);
    let with = closure(&args);
    let dev = packages(&with);
    assert!(dev.contains("web-time"));
    assert!(dev.contains("tracing-core"));
}

#[test]
fn multiplayer_is_opt_in_and_does_not_require_a_renderer() {
    for target in ["aarch64-apple-darwin", "wasm32-unknown-unknown"] {
        let default = closure(&["--target", target]);
        for absent in ["thrum-network", "thrum-transport"] {
            assert!(!packages(&default).contains(absent), "{default}");
        }

        let host = closure(&[
            "--target",
            target,
            "--no-default-features",
            "--features",
            "multiplayer",
        ]);
        let packages = packages(&host);
        for present in ["thrum-network", "thrum-transport"] {
            assert!(packages.contains(present), "{host}");
        }
        for absent in ["thrum-app", "thrum-render", "wgpu", "winit"] {
            assert!(!packages.contains(absent), "{host}");
        }
    }
}

#[test]
fn a_game_without_default_features_has_no_pad_dependency() {
    for target in ["aarch64-apple-darwin", "wasm32-unknown-unknown"] {
        // Each line names a package and the features it is built with.
        let features = |mode: &[&str]| {
            let mut args = vec!["--target", target, "--format", "{p} features={f}"];
            args.extend_from_slice(mode);
            closure(&args)
        };
        let headless = features(&["--no-default-features"]);
        let packages = packages(&headless);
        // Every first picture, including an offscreen trial, can read cooked products.
        for reader in [
            "thrum-asset",
            "thrum-audio-format",
            "thrum-schema",
            "thrum-shader-check",
        ] {
            assert!(packages.contains(reader), "{target}: {headless}");
        }
        // The shipping 2D browser package can only open sprite products.
        // Native tools and headless match hosts must also open cooked rigs.
        for spatial in [
            "thrum-animation",
            "thrum-deformables",
            "thrum-sim3d",
            "thrum-land",
        ] {
            assert_eq!(
                packages.contains(spatial),
                target != "wasm32-unknown-unknown",
                "{target} {spatial}: {headless}"
            );
        }
        assert_eq!(
            packages.contains("memmap2"),
            target != "wasm32-unknown-unknown"
        );
        for absent in [
            "thrum-app",
            "objc2",
            "gilrs",
            "thrum-asset-gpu",
            "thrum-render",
            "wgpu",
            "winit",
        ] {
            assert!(!packages.contains(absent), "{target}: {headless}");
        }
        assert!(!headless.contains("gamepad"), "{target}: {headless}");
        let played = features(&["--no-default-features", "--features", "play"]);
        let shell = played
            .lines()
            .find(|line| line.starts_with("thrum-app "))
            .unwrap_or_default();
        assert!(shell.contains("gamepad"), "{target}: {played}");
    }
}

#[test]
fn sound_is_on_by_default_and_a_silent_game_keeps_only_the_format() {
    for target in [
        "aarch64-apple-darwin",
        "aarch64-apple-ios",
        "wasm32-unknown-unknown",
    ] {
        let default = closure(&["--target", target]);
        println!("{target} default:\n{default}");
        assert!(
            packages(&default).contains("thrum-audio"),
            "the default sound feature links AUDIO on {target}"
        );
        // Every other feature on, sound off: any smaller set without sound links no more.
        let args = [
            "--target",
            target,
            "--no-default-features",
            "--features",
            "play,ui,multiplayer,dev",
        ];
        let silent = closure(&args);
        let audio: Vec<&str> = packages(&silent)
            .into_iter()
            .filter(|name| name.contains("audio"))
            .collect();
        assert_eq!(audio, ["thrum-audio-format"], "{args:?}\n{silent}");
        for mixer in ["thrum-hearing", "cpal"] {
            assert!(!packages(&silent).contains(mixer), "{args:?}\n{silent}");
        }
    }
}
