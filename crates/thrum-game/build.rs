//! Select the SDK drawing and interface backends for one Cargo set.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(thrum_flat)");
    println!("cargo:rustc-check-cfg=cfg(thrum_play)");
    println!("cargo:rustc-check-cfg=cfg(thrum_ui)");
    // The thin WebAssembly set shares the ordinary screen and UI without a 3D host.
    // The native `play` and `ui` features still include the complete indoor engine.
    let flat = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && !cfg!(feature = "spatial");
    if flat {
        println!("cargo:rustc-cfg=thrum_flat");
    }
    if cfg!(feature = "play") || flat && cfg!(feature = "canvas") {
        println!("cargo:rustc-cfg=thrum_play");
    }
    if cfg!(feature = "ui") || flat && cfg!(feature = "interface") {
        println!("cargo:rustc-cfg=thrum_ui");
    }
    if std::env::var_os("CARGO_FEATURE_MULTIPLAYER").is_some() {
        thrum_build_id::emit(
            &["src", "build.rs"],
            &["src/bin", "src/game/play", "src/game/play.rs"],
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
