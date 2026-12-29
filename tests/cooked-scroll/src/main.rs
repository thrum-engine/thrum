//! A band scrolls down a cooked card with world time, beside a stationary control card, above
//! a mirror pool. Run with `./dev scene tests/cooked-scroll`; README.md describes the proof.

#[cfg(all(target_os = "macos", feature = "probe"))]
mod proof;
#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
mod scene;

#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
fn main() {
    #[cfg(all(target_os = "macos", feature = "probe"))]
    if let Some(output) = std::env::var_os("THRUM_SCROLL_PROOF") {
        if let Err(error) = proof::run(std::path::Path::new(&output)) {
            eprintln!("cooked scroll proof: {error}");
            std::process::exit(1);
        }
        return;
    }
    let mut config = thrum_app::Config::new("cooked-scroll", "Cooked scroll");
    config.window_size = scene::EXTENT;
    thrum_scene_kit::sky::run(config, || scene::build().map(|(game, _)| game));
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn main() {}
