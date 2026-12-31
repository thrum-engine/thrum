//! `./dev check` and `./dev check-all`: every step a change needs, each timed, with one verdict.

use std::{collections::BTreeSet, error::Error, io::Write, path::Path, time::Instant};

use crate::{
    TaskResult, cargo, cargo_command, check_phone,
    check_record::CheckRecord,
    check_schedule::{self, NOT_RUN, Step},
    check_web, check_windows,
    cpu_tests::{self, Depth, Features},
    doc_tests,
    long_tests::{self, MainTierList},
    nextest::PoolWidth,
    python_cpu_only, script_suites,
    selection::{
        self, CheckSelection, Graph,
        steps::{self, Part},
    },
};

/// The oldest cargo-nextest the test commands accept; `.config/nextest.toml` names the same.
const NEXTEST_MIN: (u64, u64, u64) = (0, 9, 150);

/// Fails before any step when cargo-nextest is missing or older than [`NEXTEST_MIN`].
pub(crate) fn require_nextest() -> TaskResult {
    let (major, minor, patch) = NEXTEST_MIN;
    let install = format!(
        "the tests need cargo-nextest {major}.{minor}.{patch} or newer; \
         install it with `cargo install --locked cargo-nextest`"
    );
    let found = cargo_command()
        .args(["nextest", "--version"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| nextest_version(&String::from_utf8_lossy(&output.stdout)));
    match found {
        Some(version) if version >= NEXTEST_MIN => Ok(()),
        Some((a, b, c)) => Err(format!("{install} (found {a}.{b}.{c})").into()),
        None => Err(format!("{install} (it is not installed)").into()),
    }
}

/// The version in `cargo-nextest 0.9.150 (d225b1daf 2026-10-26)`.
fn nextest_version(text: &str) -> Option<(u64, u64, u64)> {
    let version = text
        .lines()
        .next()?
        .strip_prefix("cargo-nextest ")?
        .split_whitespace()
        .next()?;
    let mut parts = version.split('-').next()?.split('.').map(str::parse::<u64>);
    Some((
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ))
}

/// `./dev check` for this checkout's change, or with `all`, as `./dev check-all`, every CPU test,
/// script suite and guard control. `replay` runs only the workspace tests its filter matches.
pub(crate) fn run(root: &Path, all: bool, replay: Option<&str>) -> Result<u8, Box<dyn Error>> {
    let started = Instant::now();
    let command = if all {
        "./dev check-all"
    } else {
        "./dev check"
    };
    require_nextest()?;
    let mut record = CheckRecord::new(if all {
        PoolWidth::Machine
    } else {
        PoolWidth::One
    });
    if let Some(filter) = replay {
        let result = record.step(Step::WorkspaceTests.name(), |record| {
            let args = ["--workspace", "-E", filter, "--no-tests=fail"];
            record.nextest(root, &args, &[])
        });
        record.summary(command, started)?;
        return record.exit(result);
    }
    let selection = if all {
        CheckSelection::whole("./dev check-all was asked for".to_owned())
    } else {
        CheckSelection::for_checkout(root)
    };
    for line in &selection.lines {
        writeln!(std::io::stdout().lock(), "{line}")?;
    }
    let graph = Graph::read()?;
    let result = check_schedule::run(
        &mut record,
        &|step| selection.steps.runs_step_for(step, all),
        |step, record| run_step(step, record, root, &graph, &selection, all),
    );
    record.summary(command, started)?;
    if all {
        let changed = CheckSelection::for_checkout(root).packages;
        if let Some(line) = long_tests::left_out(root, changed.as_ref())? {
            writeln!(std::io::stdout().lock(), "{line}")?;
        }
    }
    record.exit(result)
}

fn run_step(
    step: Step,
    record: &mut CheckRecord,
    root: &Path,
    graph: &Graph,
    chosen: &CheckSelection,
    all: bool,
) -> TaskResult {
    let depth = if all { Depth::All } else { Depth::Check };
    match step {
        Step::Profile2d => guard(
            &chosen.steps,
            "scripts/sim2d_profile.py",
            (Part::Profile2dCheck, Part::Profile2dControls),
            all,
        ),
        Step::SdkSurface => guard(
            &chosen.steps,
            "scripts/sdk_surface.py",
            (Part::SdkSurfaceCheck, Part::SdkSurfaceControls),
            all,
        ),
        Step::SdkGuides => python_cpu_only(&["scripts/test_sdk_guides.py", "--compile"]),
        Step::RepoGuards => python_cpu_only(&["scripts/repo_check.py"]),
        Step::UndeclaredReads => {
            selection::reads::check_workspace(root, graph).map_err(std::io::Error::other)?;
            Ok(())
        }
        Step::ScriptSuites => script_suites::run(&chosen.suites, all),
        Step::Format => cargo(&["fmt", "--all", "--", "--check"]),
        Step::ClippyWorkspace => clippy(&["--workspace", "--all-targets"]),
        Step::ClippyWasm => check_web(),
        Step::CheckWindows => check_windows(),
        Step::CheckPhone => check_phone(),
        Step::ClippyFeatureTests => {
            let lines = MainTierList::read(root)?.features;
            let packages = lines.into_iter().map(|line| line.package).collect();
            clippy_selected(&packages)
        }
        Step::BuildFeatureTests => {
            cpu_tests::build_feature_lines(root, graph, chosen.packages.as_ref(), depth)
        }
        Step::WorkspaceTests => {
            let names = chosen.packages.as_ref();
            let ran = cpu_tests::run(record, root, graph, names, depth);
            if ran.is_err() && record.tests.is_empty() {
                // It did not build, and neither will these.
                return ran;
            }
            ran.and(cpu_tests::run_feature_lines(
                record, root, graph, names, depth,
            ))?;
            if all {
                python_cpu_only(&["scripts/repo_check.py", "--isolated-tests"])?;
                python_cpu_only(&["scripts/repo_check.py", "--stage-budgets"])?;
                python_cpu_only(&["scripts/repo_check.py", "--work-budgets"])?;
            }
            Ok(())
        }
        Step::DocTests => doc_tests::run(graph, chosen.packages.as_ref()),
    }
}

pub(crate) fn clippy(args: &[&str]) -> TaskResult {
    let mut full = vec!["clippy", "--locked", "--offline"];
    full.extend(args);
    full.extend(["--", "-D", "warnings"]);
    cargo(&full)
}

/// Lints every target of `packages`, with the features of every line of `.config/long-tests.txt` on.
pub(crate) fn clippy_selected(packages: &BTreeSet<String>) -> TaskResult {
    let mut args = vec!["--all-targets".to_owned()];
    args.extend(cpu_tests::package_selection(
        packages,
        Features::WithTheLines,
    )?);
    clippy(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

/// What a guard step runs: its check, and in `./dev check-all` the controls that prove it still refuses.
fn guard_actions(
    steps: &steps::Selection,
    check: Part,
    controls: Part,
    all: bool,
) -> [(Part, &'static str, bool); 2] {
    [
        (check, "check", steps.runs(check)),
        (controls, "controls", all && steps.runs(controls)),
    ]
}

fn guard(
    steps: &steps::Selection,
    script: &str,
    (check, controls): (Part, Part),
    all: bool,
) -> TaskResult {
    for (part, action, active) in guard_actions(steps, check, controls, all) {
        if active {
            python_cpu_only(&[script, action])?;
        } else {
            let why = if action == "controls" && !all {
                "left for ./dev check-all"
            } else {
                NOT_RUN
            };
            writeln!(std::io::stdout().lock(), "{}: {why}", part.name())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NEXTEST_STORE;

    #[test]
    fn the_runner_configuration_names_the_store_and_version_the_check_uses() {
        let config = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.config/nextest.toml"),
        )
        .unwrap();
        assert!(config.contains(&format!("dir = \"{NEXTEST_STORE}\"")));
        let (a, b, c) = NEXTEST_MIN;
        assert!(config.contains(&format!("required = \"{a}.{b}.{c}\"")));
        assert_eq!(
            nextest_version("cargo-nextest 0.9.150 (d225b1daf 2026-10-26)\n"),
            Some((0, 9, 150))
        );
        assert_eq!(nextest_version("cargo 1.99.1"), None);
    }

    #[test]
    fn guard_controls_wait_for_check_all() {
        let every = steps::Selection::All(String::new());
        for all in [false, true] {
            assert_eq!(
                guard_actions(&every, Part::Profile2dCheck, Part::Profile2dControls, all),
                [
                    (Part::Profile2dCheck, "check", true),
                    (Part::Profile2dControls, "controls", all)
                ]
            );
        }
    }
}
