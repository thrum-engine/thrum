//! Select the SDK drawing and interface backends for one Cargo set.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(thrum_flat)");
    println!("cargo:rustc-check-cfg=cfg(thrum_play)");
    println!("cargo:rustc-check-cfg=cfg(thrum_display)");
    println!("cargo:rustc-check-cfg=cfg(thrum_ui)");
    // The thin WebAssembly set shares the ordinary screen and UI without a 3D host.
    // The native `play` and `ui` features still include the complete indoor engine.
    let web = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    let flat = web && !cfg!(feature = "spatial");
    if flat {
        println!("cargo:rustc-cfg=thrum_flat");
    }
    if cfg!(feature = "play") || flat && cfg!(feature = "canvas") {
        println!("cargo:rustc-cfg=thrum_play");
        // Rules and screen controls work on headless targets too. Only the
        // platforms with a presentation backend can consume a submitted frame.
        let os = std::env::var("CARGO_CFG_TARGET_OS");
        if web || matches!(os.as_deref(), Ok("macos" | "ios")) {
            println!("cargo:rustc-cfg=thrum_display");
        }
    }
    if cfg!(feature = "ui") || flat && cfg!(feature = "interface") {
        println!("cargo:rustc-cfg=thrum_ui");
    }
    if std::env::var_os("CARGO_FEATURE_MULTIPLAYER").is_some() {
        thrum_build_id::emit(
            &["src", "build.rs"],
            // These drawing and layout files moved out of the platform host.
            // Keep routing, focus choices and any new files in the fingerprint.
            &[
                "src/bin",
                "src/game/play",
                "src/game/play.rs",
                "src/game/adapters.rs",
                "src/game/screen/ribbon.rs",
                "src/game/host/screen/trace.rs",
                "src/game/host/screen/interface/art.rs",
                "src/game/host/screen/interface/ink.rs",
                "src/game/host/screen/interface/labels.rs",
                "src/game/host/screen/interface/layout.rs",
                "src/game/host/screen/interface/layout/boxes.rs",
                "src/game/host/screen/interface/layout/cells.rs",
                "src/game/host/screen/interface/layout/chart.rs",
                "src/game/host/screen/interface/layout/lanes.rs",
                "src/game/host/screen/interface/layout/nest.rs",
                "src/game/host/screen/interface/layout/page.rs",
                "src/game/host/screen/interface/layout/scroll.rs",
                "src/game/host/screen/interface/layout/values.rs",
                "src/game/host/screen/interface/paint.rs",
                "src/game/host/screen/interface/pick.rs",
                "src/game/host/screen/interface/reader.rs",
            ],
        );
    }
    println!("cargo:rustc-check-cfg=cfg(native_pinned_metal)");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var_os("CARGO_FEATURE_PINNED_METAL").is_some()
    {
        println!("cargo:rustc-cfg=native_pinned_metal");
    }
}
