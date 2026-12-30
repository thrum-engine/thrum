//! The generated catalog selects the optional art adapters once per loaded library.
//! Content decoding and the compiled tables know nothing of the drawing or animation code.

/// Run `$link` before `main`, for a catalog that says this and only constants besides. A linker for
/// the web takes no more of a library than something names, so there the function is exported.
///
/// ```standalone_crate
/// thrum::__catalog_links!("nothing", early);
/// fn early() {}
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __catalog_links {
    ($what:literal, $link:path) => {
        const _: () = {
            #[cfg_attr(
                        target_family = "wasm",
                        unsafe(export_name = concat!("thrum links ", $what, " of ", module_path!()))
                    )]
            extern "C" fn register() {
                $link();
            }
            $crate::__at_startup!(register);
        };
    };
}

/// Link the drawing of cooked models. The generated asset catalog says this when it has one, so
/// a game without models carries none of that code.
///
/// ```standalone_crate
/// thrum::__models!();
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __models {
    () => {
        $crate::__catalog_links!("models", $crate::__derive::link_models);
    };
}

/// Link what makes a [`Figure`](crate::Figure) walk. The generated asset catalog says this when it
/// has a model with gaits, so a game without one carries none of that code.
///
/// ```standalone_crate
/// thrum::__figures!();
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __figures {
    () => {
        $crate::__catalog_links!("figures", $crate::__derive::link_figures);
    };
}

/// Link what makes the cloths of a [`Figure`](crate::Figure) swing. The generated asset catalog says
/// this when a model has one, so a game without cloth carries none of that code.
///
/// ```standalone_crate
/// thrum::__cloths!();
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __cloths {
    () => {
        $crate::__catalog_links!("cloths", $crate::__derive::link_cloths);
    };
}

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
    crate::library::register_art(&crate::game::play::hosted::props::LINK);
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
