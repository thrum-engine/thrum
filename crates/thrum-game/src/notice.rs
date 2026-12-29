//! Lines for the maker of a game that runs.

/// Write a line where its maker reads it: the console of a page, or standard error.
#[cfg(all(thrum_play, target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = warn)]
    fn warn(line: &str);
}

pub(crate) fn say(line: &str) {
    warn(&crate::names::presented(line));
}

#[cfg(not(all(thrum_play, target_arch = "wasm32")))]
#[expect(
    clippy::print_stderr,
    reason = "a running game's maker reads standard error"
)]
fn warn(line: &str) {
    #[cfg(all(feature = "dev", not(any(target_arch = "wasm32", target_os = "ios"))))]
    if crate::fault::said::notice(line) {
        return;
    }
    eprintln!("{line}");
}
