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
    if notice(line) {
        return;
    }
    eprintln!("{line}");
}

#[cfg(all(feature = "dev", not(any(target_arch = "wasm32", target_os = "ios"))))]
use std::sync::atomic::{AtomicBool, Ordering};

/// Only stdout itself is shared across the games of a tool process.
#[cfg(all(feature = "dev", not(any(target_arch = "wasm32", target_os = "ios"))))]
static TOLD: AtomicBool = AtomicBool::new(false);

/// Mark what the game says, for the tool that reads this program's output from now on.
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
pub(crate) fn to_tool() {
    TOLD.store(true, Ordering::Relaxed);
}

/// Hand a line for the game's maker to the tool. False without one.
#[cfg(all(feature = "dev", not(any(target_arch = "wasm32", target_os = "ios"))))]
fn notice(line: &str) -> bool {
    serde_json::to_string(line).is_ok_and(|line| mark(thrum_link::said::NOTICE, &line))
}

/// Write a marked line for the tool that reads this program's output, if one does.
#[cfg(all(feature = "dev", not(any(target_arch = "wasm32", target_os = "ios"))))]
pub(crate) fn mark(mark: &str, line: &str) -> bool {
    use std::io::Write as _;
    let read = TOLD.load(Ordering::Relaxed);
    if read {
        // A tool that went away hears nothing more, and the game goes on.
        let _heard = writeln!(std::io::stdout().lock(), "{mark}{line}");
    }
    read
}
