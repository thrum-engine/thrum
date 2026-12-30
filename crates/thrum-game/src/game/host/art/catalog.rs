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
