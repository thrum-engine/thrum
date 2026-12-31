//! Shared subprocess, Cargo and Python runners for xtask.

use crate::lane;
use std::{env, error::Error, path::Path, process::Command, sync::OnceLock};

/// Exit code when a check could not be judged (e.g. GPU busy or host load too high).
pub(crate) const EXIT_UNJUDGED: u8 = 75;

pub(crate) type TaskResult = Result<(), Box<dyn Error>>;

/// Where cargo-nextest writes its reports, as `.config/nextest.toml` names it.
pub(crate) const NEXTEST_STORE: &str = "target/nextest";

/// Whether the Cargo of this command builds incrementally, as `./dev cargo` does. Unset, Cargo's own
/// settings say. The compiler can crash on incremental state after a checkout changes revision, so what
/// judges a commit does without.
static INCREMENTAL: OnceLock<bool> = OnceLock::new();

/// Builds incrementally from here on, or not, and answers which. The first call of a run holds.
pub(crate) fn build_incrementally(yes: bool) -> bool {
    *INCREMENTAL.get_or_init(|| yes)
}

/// Keep xtask's own manifest and package identity out of nested Cargo.
/// The ring build script tracks these inputs. A leaked path invalidates a
/// transferred cache, and a leaked name or version rebuilds the network
/// stack and its consumers when switching between Cargo and `./dev`.
pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    match INCREMENTAL.get() {
        // `CARGO_INCREMENTAL=1` would make sccache refuse to run.
        Some(true) => command
            .env_remove("CARGO_INCREMENTAL")
            .env("CARGO_BUILD_INCREMENTAL", "true"),
        Some(false) => command.env("CARGO_INCREMENTAL", "0"),
        None => &mut command,
    };
    command
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("CARGO_MANIFEST_PATH")
        .env_remove("CARGO_PKG_NAME")
        .env_remove("CARGO_PKG_VERSION")
        .env_remove("CARGO_PKG_VERSION_MAJOR")
        .env_remove("CARGO_PKG_VERSION_MINOR")
        .env_remove("CARGO_PKG_VERSION_PATCH")
        .env_remove("CARGO_PKG_VERSION_PRE");
    lane::apply(&mut command);
    command
}

/// Cargo, through [`command`].
pub(crate) fn cargo_command() -> Command {
    command(env!("CARGO"))
}

pub(crate) fn run(program: &str, args: &[&str]) -> TaskResult {
    finish(command(program).args(args), program, args)
}

/// `program` with no leave to open a GPU.
pub(crate) fn cpu_only(program: &str, args: &[&str]) -> Command {
    let mut command = command(program);
    command
        .args(args)
        .env_remove("THRUM_REQUIRE_GPU")
        .env("THRUM_FORBID_GPU", "1");
    command
}

/// Runs `command`, whose program and arguments a failure names.
pub(crate) fn finish(command: &mut Command, program: &str, args: &[&str]) -> TaskResult {
    let status = lane::status(command)?;
    if !status.success() {
        return Err(format!("{program} {} failed ({status})", args.join(" ")).into());
    }
    Ok(())
}

pub(crate) fn run_cpu_only(program: &str, args: &[&str]) -> TaskResult {
    finish(&mut cpu_only(program, args), program, args)
}

pub(crate) fn cargo(args: &[&str]) -> TaskResult {
    run(env!("CARGO"), args)
}

pub(crate) fn python_executable() -> String {
    env::var("THRUM_PYTHON").unwrap_or_else(|_| "python3".into())
}

pub(crate) fn python(args: &[&str]) -> TaskResult {
    run(&python_executable(), args)
}

pub(crate) fn python_cpu_only(args: &[&str]) -> TaskResult {
    run_cpu_only(&python_executable(), args)
}

/// What a run of tests came to: its exit code and, where it can say, everything that did not pass,
/// entries it never reached included, in the words that run them again.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Judged {
    pub(crate) code: u8,
    pub(crate) not_passed: Vec<String>,
}

impl Judged {
    pub(crate) fn passed() -> Self {
        Self::default()
    }

    pub(crate) fn unjudged(code: u8) -> Self {
        Self {
            code,
            not_passed: Vec::new(),
        }
    }

    pub(crate) fn result(&self) -> &'static str {
        match self.code {
            0 => "passed",
            EXIT_UNJUDGED => "unjudged",
            _ => "FAILED",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Profile2d,
    SdkSurface,
    SdkGuides,
    RepoGuards,
    UndeclaredReads,
    ScriptSuites,
    Format,
    ClippyWorkspace,
    ClippyWasm,
    CheckWindows,
    CheckPhone,
    ClippyFeatureTests,
    BuildFeatureTests,
    WorkspaceTests,
    DocTests,
}

impl Step {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Profile2d => "2D profile guard",
            Self::SdkSurface => "game SDK surface guard",
            Self::SdkGuides => "SDK guide examples",
            Self::RepoGuards => "repository guards",
            Self::UndeclaredReads => "undeclared-read guard",
            Self::ScriptSuites => "script suites",
            Self::Format => "rustfmt",
            Self::ClippyWorkspace => "Clippy, workspace",
            Self::ClippyWasm => "Clippy, wasm",
            Self::CheckWindows => "type-check, windows",
            Self::CheckPhone => "type-check, iPhone simulator",
            Self::ClippyFeatureTests => "Clippy, tests behind a feature",
            Self::BuildFeatureTests => "building the tests behind a feature",
            Self::WorkspaceTests => "tests, side by side",
            Self::DocTests => "doc tests",
        }
    }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| format!("git did not start: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

pub(crate) fn nul_paths(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
}
