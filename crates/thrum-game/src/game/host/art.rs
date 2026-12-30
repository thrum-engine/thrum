//! The generated catalog selects the optional art adapters once per loaded library.
//! Content decoding and the compiled tables know nothing of the drawing or animation code.

mod catalog;

/// Keep the drawing of cooked models in this program. `__models!` calls it at startup.
///
/// ```
/// thrum::__derive::link_models();
/// ```
pub fn link_models() {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&crate::game::adapters::MODELS);
}

/// Keep the walking of figures in this program. `__figures!` calls it at startup.
///
/// ```
/// thrum::__derive::link_figures();
/// ```
pub fn link_figures() {
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&crate::game::figures::host::LINK);
}

/// Keep the swinging of cloths in this program. `__cloths!` calls it at startup.
///
/// ```
/// thrum::__derive::link_cloths();
/// ```
pub fn link_cloths() {
    #[cfg(not(thrum_flat))]
    crate::library::register_art(&crate::game::figures::cloths::LINK);
}
