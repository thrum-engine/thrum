//! Rust's own library for a page or an iPhone, which rustup brings the first time it is wanted.

use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Stdio},
};

use crate::{Result, fs::Run as _, refusal::Refusal};

/// The simulator on a Mac with Apple silicon.
pub(crate) const SIMULATOR: &str = "aarch64-apple-ios-sim";

/// The iPhone itself, for which only what players get is ever compiled.
pub(crate) const IPHONE: &str = "aarch64-apple-ios";

/// Have Rust's library for `target` beside a game's compiler. rustup says what it fetches.
pub(crate) fn have(compiler: &OsStr, target: &str) -> Result<()> {
    if is_here(compiler, target)? {
        return Ok(());
    }
    // `~/.rustup/toolchains/<name>/bin/rustc`. Another compiler's libraries are not rustup's to bring.
    let folder = Path::new(compiler).ancestors().nth(2);
    let name = folder.filter(|folder| {
        let above = folder.parent().and_then(Path::file_name);
        above.is_some_and(|above| above == "toolchains")
    });
    if let Some(name) = name.and_then(Path::file_name) {
        let mut rustup = Command::new("rustup");
        rustup
            .args(["target", "add", target, "--toolchain"])
            .arg(name)
            .stdout(Stdio::null());
        let ended = rustup.run();
        if ended.is_ok_and(|ended| ended.success()) && is_here(compiler, target)? {
            return Ok(());
        }
    }
    let compiler = compiler.display();
    Err(Refusal::new(
        "missing-tool",
        format!("{compiler} has no library for {target}. Add it with: rustup target add {target}"),
    )
    .into())
}

fn is_here(compiler: &OsStr, target: &str) -> Result<bool> {
    let mut asked = Command::new(compiler);
    let said = asked
        .args(["--print", "target-libdir", "--target", target])
        .run_and_read()?;
    let folder = String::from_utf8_lossy(&said.stdout);
    Ok(said.status.success() && Path::new(folder.trim()).is_dir())
}
