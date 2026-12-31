//! Small host-only contributor command runner.

use std::{
    env,
    error::Error,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

mod check;
mod check_record;
mod check_schedule;
mod cpu_tests;
// platform-only tests: the stand-in C/C++ toolchain is the Mac's, for cross-checks run from macOS
#[cfg(target_os = "macos")]
mod cross_target;
mod device_tests;
mod doc_tests;
mod gpu_slot;
mod help;
mod inventory;
mod lane;
mod load;
mod load_verdict;
mod long_tests;
mod main_tier;
mod nextest;
mod pictures;
mod quick;
mod runner;
mod script_suites;
mod selection;
mod shader_cache;
mod shape_syntax;
mod slow_tests;
mod targets;

use runner::{TaskResult, build_incrementally, cargo, python};
use targets::{check_phone, check_web, check_windows};

fn scene_package(folder: &str) -> Result<(String, String), Box<dyn Error>> {
    let output = Command::new(env::var("THRUM_PYTHON").unwrap_or_else(|_| "python3".into()))
        .args(["scripts/scene_package.py", folder])
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(
            format!("{folder} is not a runnable scene package; the reason is above").into(),
        );
    }
    let line = String::from_utf8(output.stdout)?;
    let (package, binary) = line
        .trim_end()
        .split_once('\t')
        .ok_or("scripts/scene_package.py printed no package and binary")?;
    Ok((package.to_owned(), binary.to_owned()))
}

/// Build a scene package and the cooker, cook the scene's `assets/` into a store under the
/// build directory, keep G5's watcher cooking edits while the scene's window is open, and stop
/// the watcher when the window closes or the scene fails. The scene gets `THRUM_ASSET_STORE`
/// and, unless already set, `THRUM_PARAMS` for `<folder>/<folder name>.params.json` and
/// `THRUM_MATERIAL` for `<folder>/material.wgsl` when they exist; the window reloads both on
/// `L`. `THRUM_SCENE_ASSETS` cooks another source folder, such as a copy to experiment on.
fn scene(root: &Path, folder: &str) -> TaskResult {
    if !cfg!(target_os = "macos") {
        return Err("scene windows run on macOS only".into());
    }
    let folder = folder.trim_end_matches('/');
    let directory = root.join(folder);
    let (package, binary) = scene_package(folder)?;
    // `./dev` has already added a new scene package to Cargo.lock.
    cargo(&[
        "build",
        "--locked",
        "--offline",
        "--release",
        "--package",
        &package,
        "--bin",
        &binary,
        "--package",
        "thrum-cook",
        "--bins",
        // A saved engine shader shows in the running scene, and `thrum mcp` starts the same build.
        "--features",
        "thrum-scene-kit/dev-link",
    ])?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let release = target.join("release");
    let cook = release.join("thrum-cook");
    let source =
        env::var_os("THRUM_SCENE_ASSETS").map_or_else(|| directory.join("assets"), PathBuf::from);
    if !source.is_dir() {
        return Err(format!(
            "{} does not exist; put the scene's glTF meshes and PNG textures there",
            source.display()
        )
        .into());
    }
    let store = target.join("scenes").join(&package).join("store");
    let status = Command::new(&cook)
        .arg("cook")
        .arg(&source)
        .arg(&store)
        .status()?;
    if !status.success() {
        return Err(format!(
            "cooking {} into {} failed ({status}); fix the asset the cooker names and rerun ./dev scene {folder}",
            source.display(),
            store.display()
        )
        .into());
    }
    let mut run = Command::new(release.join(&binary));
    run.env("THRUM_ASSET_STORE", &store);
    let name = Path::new(folder).file_name().unwrap_or_default();
    let params = directory.join(format!("{}.params.json", name.to_string_lossy()));
    if env::var_os("THRUM_PARAMS").is_none() && params.is_file() {
        run.env("THRUM_PARAMS", params);
    }
    let material = directory.join("material.wgsl");
    if env::var_os("THRUM_MATERIAL").is_none() && material.is_file() {
        run.env("THRUM_MATERIAL", material);
    }
    let mut watcher = Command::new(&cook)
        .arg("watch")
        .arg(&source)
        .arg(&store)
        .spawn()?;
    let ran = run.status();
    // Stop the watcher however the scene ended.
    let stopped = watcher.kill().and_then(|()| watcher.wait());
    let ran = ran?;
    stopped.map_err(|error| format!("stopping thrum-cook watch: {error}"))?;
    if !ran.success() {
        return Err(format!("{package} failed ({ran}); its message is above").into());
    }
    Ok(())
}

fn print_selection(root: &Path, flag: Option<&str>) -> TaskResult {
    let lines = match flag {
        None => selection::CheckSelection::for_checkout(root).lines,
        Some("--paths") => {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
            let paths: Vec<String> = input
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            selection::CheckSelection::for_paths(root, &paths, "were given on standard input").lines
        }
        Some(other) => return Err(format!("unknown selection flag {other:?}").into()),
    };
    let mut out = std::io::stdout().lock();
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

#[expect(
    clippy::print_stderr,
    reason = "the contributor CLI reports failures to stderr before exiting with a status code"
)]
fn main() -> std::process::ExitCode {
    // A page's sound mix is compiled with this program in place of the compiler.
    #[cfg(feature = "play")]
    if let Some(done) = thrum_cli::compile_one() {
        return done;
    }
    let ran = doc_tests::stand_in().map_or_else(dispatch, |rustdoc| {
        let code = rustdoc?.code().and_then(|code| u8::try_from(code).ok());
        Ok(code.unwrap_or(1))
    });
    match ran {
        Ok(code) => std::process::ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[expect(
    clippy::print_stdout,
    reason = "the contributor CLI's help command intentionally writes to stdout"
)]
fn dispatch() -> Result<u8, Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    #[cfg(feature = "play")]
    if let [command, rest @ ..] = args.as_slice()
        && command == "play"
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        return if thrum_cli::entry(
            rest.to_vec(),
            Some(&root),
            &thrum_cli::ProcessEnvironment::from_vars(env::vars_os()),
        ) == std::process::ExitCode::SUCCESS
        {
            Ok(0)
        } else {
            Err("game command failed".into())
        };
    }
    // What scripts/shader_cache.sh runs, from the folder of the test's package.
    #[cfg(unix)]
    if let [command, test @ ..] = args.as_slice()
        && command == "shader-cache"
    {
        return Err(shader_cache::run(test).into());
    }
    // Locate the checkout at runtime; no build-machine path is embedded in the tool.
    let root = env::current_dir()?;
    if !Path::new(".config/architecture.toml").is_file() {
        return Err(format!(
            "run from the Thrum repository root (current: {})",
            root.display()
        )
        .into());
    }
    if let Some(command) = args.first() {
        match command.as_str() {
            "quick" => _ = build_incrementally(true),
            "check" | "check-all" | "long-tests" | "pictures" | "slow" => {
                _ = build_incrementally(false);
            }
            _ => {}
        }
    }
    if let [command, rest @ ..] = args.as_slice() {
        match command.as_str() {
            "gpu-tests" => {
                let judged = device_tests::run(&root, rest)?;
                if !judged.not_passed.is_empty() {
                    println!("run these again with ./dev gpu-tests, each after --case:");
                    for case in &judged.not_passed {
                        println!("  '{case}'");
                    }
                }
                return Ok(judged.code);
            }
            "slow" => return slow_tests::run(&root, rest),
            "long-tests" => return long_tests::command(&root, rest),
            "pictures" => return pictures::command(&root, rest),
            _ => {}
        }
    }
    let valid_args = match args.as_slice() {
        [] | [_] => true,
        [command, _] if command == "help" => true,
        [command, _] if command == "scene" => true,
        [command, _, flag] if command == "scene" && flag == "--web" => true,
        [command, flag] if command == "selection" && flag == "--paths" => true,
        [command, flag, _] if command == "quick" && flag == "--since" => true,
        [command, flag, _]
            if matches!(command.as_str(), "check" | "check-all") && flag == "--replay" =>
        {
            true
        }
        _ => false,
    };
    if !valid_args {
        return Err("expected one command; see ./dev help".into());
    }
    match args.first().map_or("help", String::as_str) {
        "help" | "--help" | "-h" => println!("{}", help::text(args.get(1).map(String::as_str))?),
        "shape-syntax" => shape_syntax::run()?,
        "check-docs" => {
            python(&["scripts/repo_check.py"])?;
            // The website shows how far Thrum is from README.md and what comes next from the roadmap.
            python(&["scripts/test_site.py", "StoryTests"])?;
            let event_base = env::var("THRUM_BOOK_BASE").ok();
            let base = event_base.as_deref().unwrap_or(selection::MAIN_BRANCH);
            let change = selection::change(&root, base);
            if let Some(why) = selection::steps::book_changed(&change) {
                println!("SDK book: compiled against the SDK, because {why}");
                python(&["scripts/test_sdk_guides.py", "--compile"])?;
            } else {
                println!(
                    "SDK book: examples not compiled; the change reaches none of their inputs"
                );
                python(&["scripts/test_sdk_guides.py", "--text"])?;
            }
        }
        "quick" => return quick::run(&root, args.get(2).map(String::as_str)),
        "fmt" => cargo(&["fmt", "--all"])?,
        "scene" if args.get(2).map(String::as_str) == Some("--web") => {
            python(&["scripts/scene_web.py", &args[1]])?;
        }
        "scene" => match args.get(1) {
            Some(folder) => scene(&root, folder)?,
            None => {
                return Err(
                    "usage: ./dev scene <folder>, such as ./dev scene examples/starter".into(),
                );
            }
        },
        "check-web" => check_web()?,
        "check-windows" => check_windows()?,
        "check-phone" => check_phone()?,
        #[cfg(target_os = "macos")]
        "cross-target-env" => {
            let (dir, vars) = cross_target::prepared()?;
            println!("THRUM_CROSS_TARGET_SHIMS={}", dir.display());
            for (name, value) in vars {
                println!("{name}={value}");
            }
        }
        "check-mobile-core" => {
            for target in [
                "aarch64-apple-ios",
                "aarch64-apple-ios-sim",
                "aarch64-linux-android",
            ] {
                cargo(&[
                    "check",
                    "--locked",
                    "--offline",
                    "--package",
                    "thrum-core",
                    "--target",
                    target,
                ])?;
                if target == "aarch64-apple-ios-sim" {
                    cargo(&[
                        "check",
                        "--locked",
                        "--offline",
                        "--package",
                        "thrum-starter",
                        "--target",
                        target,
                    ])?;
                }
            }
        }
        "check" => return check::run(&root, false, args.get(2).map(String::as_str)),
        "check-all" => return check::run(&root, true, args.get(2).map(String::as_str)),
        "selection" => print_selection(&root, args.get(1).map(String::as_str))?,
        other => return Err(format!("unknown command {other:?}; see ./dev help").into()),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn web_lint_covers_the_sdk_and_audio_worklet() {
        for (package, features) in [
            ("thrum-game", None),
            ("thrum-game", Some("multiplayer,dev")),
            ("thrum-audio", Some("mix-module")),
            ("water-scene", None),
        ] {
            assert!(
                crate::targets::WEB_LINT
                    .iter()
                    .any(|lint| lint.packages == [package]
                        && lint.targets == "--lib"
                        && lint.features == features),
                "missing Wasm library lint for {package} with features {features:?}"
            );
        }
    }

    #[test]
    fn cargo_commands_strip_the_parent_package_identity() {
        let command = crate::runner::cargo_command();
        for name in [
            "CARGO_MANIFEST_DIR",
            "CARGO_MANIFEST_PATH",
            "CARGO_PKG_NAME",
            "CARGO_PKG_VERSION",
            "CARGO_PKG_VERSION_MAJOR",
            "CARGO_PKG_VERSION_MINOR",
            "CARGO_PKG_VERSION_PATCH",
            "CARGO_PKG_VERSION_PRE",
        ] {
            assert!(
                command
                    .get_envs()
                    .any(|(key, value)| key == name && value.is_none()),
                "{name} still inherited"
            );
        }
    }
}
