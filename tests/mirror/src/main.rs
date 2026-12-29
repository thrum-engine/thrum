//! Run the mirror pool with `./dev scene tests/mirror`.

#[cfg(target_os = "macos")]
mod cost;

fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var_os("THRUM_MIRROR_COST").is_some() {
        if let Err(error) = cost::run() {
            eprintln!("mirror cost: {error}");
            std::process::exit(1);
        }
        return;
    }
    thrum_scene_kit::sky::run(
        thrum_app::Config::new("mirror-scene", "Mirror pool"),
        || mirror_scene::build().map_err(thrum_scene_kit::sky::SkyBuildError::Scene),
    );
}
