//! The compiled engine that a game's builds use.
//!
//! A [set] is made once for every game on the computer. A plain `cargo build` finds it through the
//! SDK's build script. The tool finds it by the same code and answers Cargo in the script's place, so
//! Cargo compiles the game and nothing else, and macOS has no new script to scan.
//!
//! On a Mac the set also gets the library and the program that a running game reloads into. Both are
//! linked from its crates, once.

// Compiled into other programs too, with nothing but Rust's own library, and they name their files themselves.
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod fetch;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod licences;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
mod objects;
pub(crate) mod parts;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod release;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
mod set;

use crate::fs::{self, Run as _};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
};

use crate::{Result, catalog::Assets, source, stages};
use serde_json::Value;

pub(crate) use objects::remove_old as remove_old_objects;
pub use set::compile_one;
pub(crate) use set::{Checkout, Fit, Set, Stage, name};

mod settings;
pub(crate) use settings::Settings;

pub(crate) use set::PAGE_FLAG;
/// The target of a page in Chrome.
pub(crate) const PAGE: &str = "wasm32-unknown-unknown";

/// A game's resolved package, compiler and compiled SDK inputs for one build.
#[derive(Clone)]
pub(crate) struct Cargo<'a> {
    pub(crate) directory: &'a Path,
    pub(crate) game: &'a Value,
    pub(crate) metadata: &'a Value,
    pub(crate) assets: &'a Assets,
    pub(crate) legacy: Option<&'a Path>,
    pub(crate) structured_findings: bool,
    /// An agent's session asks, which reads nothing but the answer and can ask again.
    pub(crate) agent: bool,
    pub(crate) launch_jobs: Option<usize>,
    /// The command is about the game's page.
    pub(crate) web: bool,
    pub(crate) compiler: std::ffi::OsString,
    pub(crate) path: Option<std::ffi::OsString>,
    pub(crate) engine: Settings,
}

impl Cargo<'_> {
    fn cargo_command(&self) -> Command {
        // The prepared PATH starts with the selected compiler's directory.
        // On macOS an overridden PATH plus a bare program forces std to fork.
        // A replay hit a libnotify abort in that child before exec. Supplying
        // the same executable by absolute path lets std use posix_spawn.
        #[cfg(target_os = "macos")]
        if let Some(path) = &self.path
            && let Some(bin) = std::env::split_paths(path).next()
        {
            use std::os::unix::fs::PermissionsExt;
            let cargo = bin.join("cargo");
            if cargo.is_absolute()
                && fs::metadata(&cargo)
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            {
                return Command::new(cargo);
            }
        }
        Command::new("cargo")
    }

    pub(crate) fn command(&self, subcommand: &str) -> Command {
        let mut command = self.cargo_command();
        command
            .current_dir(self.directory)
            .arg(subcommand)
            .env("RUSTC", &self.compiler);
        if let Some(jobs) = self.launch_jobs
            && matches!(subcommand, "build" | "rustc" | "clippy")
        {
            command.arg(format!("--jobs={jobs}"));
        }
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        if self.legacy.is_some() {
            command.arg("--offline");
        }
        command
    }
}

/// The compiler of the game in `directory`: the one its `rust-toolchain.toml` names, which rustup
/// installs when it is missing, saying so. Without rustup it is the `rustc` on PATH.
pub(crate) fn compiler(
    explicit: Option<std::ffi::OsString>,
    directory: &Path,
) -> Result<std::ffi::OsString> {
    if let Some(compiler) = explicit {
        return Ok(compiler);
    }
    crate::versions::name_the_compiler(directory)?;
    let which = || {
        // To install one here is something that rustup is going to stop doing.
        Command::new("rustup")
            .args(["which", "rustc"])
            .env("RUSTUP_AUTO_INSTALL", "0")
            .current_dir(directory)
            .run_and_read()
    };
    let Ok(mut found) = which() else {
        return Ok("rustc".into());
    };
    if !found.status.success() {
        let installed = Command::new("rustup")
            .args(["toolchain", "install"])
            .current_dir(directory)
            .stdout(Stdio::null())
            .run();
        if installed.is_ok_and(|ended| ended.success()) {
            found = which()?;
        }
    }
    if !found.status.success() {
        return Err(crate::refusal::Refusal::new(
            "missing-tool",
            "rustup has no compiler for this game; it says why above. rust-toolchain.toml names the one this engine \
             was tested with. Install it with rustup toolchain install",
        )
        .into());
    }
    Ok(String::from_utf8(found.stdout)?.trim().into())
}

impl Cargo<'_> {
    pub(crate) fn rules_package(&self) -> Result<Option<(&Value, &Value)>> {
        let marked = |package: &Value| package["metadata"]["thrum"]["rules"] == true;
        let dependencies = self.metadata["resolve"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|node| node["id"] == self.game["id"])
            .ok_or("missing game resolution")?;
        let rule_deps: Vec<_> = dependencies["deps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edge| {
                self.metadata["packages"]
                    .as_array()?
                    .iter()
                    .find(|package| package["id"] == edge["pkg"] && marked(package))
                    .map(|package| (edge, package))
            })
            .collect();
        if rule_deps.len() > 1 {
            return Err("mark one direct dependency as the game's rules package".into());
        }
        Ok(rule_deps.first().copied())
    }
}

/// Run a Cargo build with what is already downloaded. Reading the game's metadata downloaded all it
/// needs, but Cargo may still ask the network, holding a lock that every other Cargo waits for.
pub(crate) fn without_network(command: &mut Command) -> std::io::Result<std::process::Output> {
    let output = command.env("CARGO_NET_OFFLINE", "true").run_and_read()?;
    if output.status.success() || !String::from_utf8_lossy(&output.stderr).contains("offline") {
        return Ok(output);
    }
    command.env_remove("CARGO_NET_OFFLINE").run_and_read()
}

pub(crate) fn sha256(text: &str) -> String {
    use sha2::{Digest as _, Sha256};
    format!("{:x}", Sha256::digest(text))
}

impl Cargo<'_> {
    /// Have a Cargo command use the compiled engine, on `target` or this computer. None is the
    /// repository's own examples, which compile the engine with themselves.
    pub(crate) fn use_engine(
        &self,
        command: &mut Command,
        target: Option<&str>,
        stage: Stage,
    ) -> Result<Option<Set>> {
        let Some(set) = self.engine_set(target, stage)? else {
            return Ok(None);
        };
        let target = target.map_or_else(|| self.host(), |target| Ok(target.to_owned()))?;
        // Cargo then neither compiles nor runs the build script that would say this.
        let searches = set.searches();
        let marked = format!("thrum_set={:?}", set.mark);
        for (key, values) in [
            ("rustc-link-search", &searches[..]),
            ("rustc-cfg", &[marked]),
        ] {
            command.arg("--config");
            command.arg(format!("target.{target}.thrum.{key}={values:?}"));
        }
        if stage == Stage::Making {
            // The tool loads a game into programs of its own, and says why one stopped.
            command.args(["--config", "profile.dev.panic=\"unwind\""]);
        }
        Ok(Some(set))
    }

    /// The compiled engine for this game, made first where it is not there or is out of date.
    pub(crate) fn engine_set(&self, target: Option<&str>, stage: Stage) -> Result<Option<Set>> {
        let Some(checkout) = self.engine_source()? else {
            return Ok(None);
        };
        let fit = self.fit(target, stage)?;
        stages::time("engine_ms", || {
            parts::arrive(&checkout, &fit)?;
            Ok(Some(checkout.set(&fit)?))
        })
    }

    /// The engine that a game in development on this computer had last, without compiling anything.
    pub(crate) fn engine_here(&self) -> Result<Option<Set>> {
        let Some(checkout) = self.engine_source()? else {
            return Ok(None);
        };
        Ok(checkout.latest(&self.fit(None, Stage::Making)?))
    }

    /// What the engine has to agree with a build of this game about.
    pub(crate) fn fit(&self, target: Option<&str>, stage: Stage) -> Result<Fit> {
        let workspace = self.metadata["workspace_root"].as_str().unwrap_or("/");
        let beside = Path::new(&self.compiler).with_file_name("cargo");
        Ok(Fit {
            target: target.map_or_else(|| self.host(), |target| Ok(target.to_owned()))?,
            stage,
            abort: stage != Stage::Making && self.engine.aborts(Path::new(workspace), "release"),
            compiler: self.compiler.clone(),
            identity: self.compiler_says()?,
            cargo: if beside.is_file() {
                beside.into()
            } else {
                "cargo".into()
            },
            wrapper: self.engine.wrapper(self.directory),
            home: self.engine.home()?,
            shows: true,
            here: self.engine.compiles_here(),
        })
    }

    /// The folder with the module that mixes a page's sound, and the scripts that load it.
    pub(crate) fn sound_mix(&self, stage: Stage) -> Result<PathBuf> {
        if let Some(set) = self.engine_set(Some(PAGE), stage)? {
            return Ok(set.folder.join("sound"));
        }
        // One of this repository's examples, whose engine is no set.
        let engine = source::resolved_thrum(self.metadata, self.game)?;
        let manifest = Path::new(engine["manifest_path"].as_str().unwrap_or_default());
        let root = manifest.ancestors().nth(3).unwrap_or(manifest);
        let target = self.metadata["target_directory"].as_str();
        let target = Path::new(target.ok_or("Cargo metadata omitted target_directory")?);
        let work = target.join("thrum-sound");
        let folder = work.join("sound");
        let checkout = Checkout::around(&root.join("crates/thrum-engine"), &self.engine.home()?)?;
        checkout.sound(&self.fit(Some(PAGE), stage)?, &work, &folder)?;
        Ok(folder)
    }

    /// Where the engine a game names has its source.
    pub(crate) fn engine_source(&self) -> Result<Option<Checkout>> {
        let engine = source::resolved_thrum(self.metadata, self.game)?;
        if engine["name"] != source::GAME_CRATE {
            return Ok(None);
        }
        let manifest = Path::new(engine["manifest_path"].as_str().unwrap_or_default());
        let package = manifest.parent().unwrap_or(manifest);
        Ok(Some(Checkout::around(package, &self.engine.home()?)?))
    }

    /// The compiler's name for this computer.
    pub(crate) fn host(&self) -> Result<String> {
        let says = self.compiler_says()?;
        let host = says.lines().find_map(|line| line.strip_prefix("host: "));
        Ok(host.ok_or("the compiler did not name its host")?.to_owned())
    }

    /// What the compiler says about itself, asked once for each compiler.
    fn compiler_says(&self) -> Result<String> {
        static SAID: Mutex<BTreeMap<Vec<u8>, String>> = Mutex::new(BTreeMap::new());
        let key = compiler_identity(self);
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(says) = said.get(&key) {
            return Ok(says.clone());
        }
        let says = set::identity(&self.compiler)?;
        said.insert(key, says.clone());
        Ok(says)
    }
}

/// Start this tool again behind the command, to do what nobody has to wait for. It goes on when the
/// terminal is closed or the command is stopped.
pub(crate) fn behind(tool: &Path, words: &[&str], folder: &Path) -> Result<()> {
    let mut command = Command::new(tool);
    command
        .args(words)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.start()?;
    Ok(())
}

/// Make a file that every game uses, unless it is there. `make` writes it at the path it is given.
pub(crate) fn once(file: &Path, make: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if file.is_file() {
        return Ok(());
    }
    let folder = file.parent().ok_or("a shared file has no folder")?;
    fs::create_dir_all(folder)?;
    // Another game may be making the same one.
    let lock = fs::create(folder.join("lock"))?;
    lock.lock()?;
    if !file.is_file() {
        let staged = file.with_extension("new");
        make(&staged)?;
        fs::rename(staged, file)?;
    }
    Ok(())
}

/// What tells a compiler from the one that takes its place: the file its name leads to, and when
/// that was written.
pub(crate) fn compiler_identity(cargo: &Cargo<'_>) -> Vec<u8> {
    let named = Path::new(&cargo.compiler);
    let file = if named.components().count() > 1 {
        cargo.directory.join(named)
    } else {
        // Without rustup the compiler is only a name, which PATH leads to an installed version.
        let name = format!("{}{}", named.display(), std::env::consts::EXE_SUFFIX);
        cargo
            .path
            .as_ref()
            .or(cargo.engine.path())
            .into_iter()
            .flat_map(std::env::split_paths)
            .map(|folder| cargo.directory.join(folder).join(&name))
            .find(|file| file.is_file())
            .unwrap_or_else(|| named.to_owned())
    };
    let file = fs::canonicalize(&file).unwrap_or(file);
    let mut identity = cargo.compiler.as_encoded_bytes().to_owned();
    identity.extend(file.as_os_str().as_encoded_bytes());
    if let Ok(data) = fs::metadata(&file) {
        identity.extend(data.len().to_le_bytes());
        identity.extend(format!("{:?}", data.modified().ok()).into_bytes());
    }
    // A version manager's stand-in stays the same file while the compiler it starts changes.
    let stand_in = file.file_stem().is_none_or(|name| name != "rustc")
        || file.with_file_name("rustup").is_file();
    if stand_in
        && let Ok(version) = Command::new(&cargo.compiler)
            .arg("-vV")
            .current_dir(cargo.directory)
            .run_and_read()
    {
        identity.extend(version.stdout);
    }
    identity
}

#[cfg(test)]
mod tests;
