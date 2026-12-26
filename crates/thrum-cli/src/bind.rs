//! Bind a game's page to the browser: write the scripts that call its program, and what that calls.
//!
//! The library that does this is part of the tool. One lock file chooses its version and that of the
//! `wasm-bindgen` which the engine is compiled with, so the two always fit.

use std::path::Path;

use wasm_bindgen_cli_support::Bindgen;

use crate::Result;

/// Write `game.js` and `game_bg.wasm` in a folder. Without `names`, the program keeps no names of its
/// functions, which in a game that is being made take more room than the functions.
pub(crate) fn page(program: &Path, folder: &Path, names: bool) -> Result<()> {
    let mut bind = Bindgen::new();
    bind.input_path(program)
        .out_name("game")
        .typescript(false)
        // The page of a game that is being made does not say where its program is.
        .omit_default_module_path(false)
        .demangle(names)
        .remove_name_section(!names);
    let bound = bind.web(true).and_then(|bind| bind.generate(folder));
    bound.map_err(|why| format!("could not bind the game to the browser: {why:#}").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs;

    #[test]
    fn a_page_keeps_the_names_of_its_functions_only_where_somebody_reads_them() {
        let folder = std::env::temp_dir().join(format!("thrum-bind-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("made.wasm");
        // An empty program, called `ship` in the section of names.
        fs::write(&program, b"\0asm\x01\0\0\0\0\x0c\x04name\0\x05\x04ship").unwrap();
        let names = |names| {
            page(&program, &folder, names).unwrap();
            let bound = fs::read(folder.join("game_bg.wasm")).unwrap();
            let script = fs::read_to_string(folder.join("game.js")).unwrap();
            assert!(script.contains("new URL('game_bg.wasm', import.meta.url)"));
            bound.windows(4).any(|part| part == b"ship")
        };
        assert!(names(true));
        assert!(!names(false));
        fs::write(&program, "no program").unwrap();
        let why = page(&program, &folder, false).unwrap_err().to_string();
        assert!(why.contains("could not bind the game"), "{why}");
        fs::remove_dir_all(folder).unwrap();
    }
}
