//! The `scripts/test_*` suites and how the check runs them. A suite needs no entry here: every
//! `test_*.py` runs, and every `test_*.mjs` where node is installed.

use std::{
    collections::VecDeque,
    io::Write,
    path::Path,
    process::Command,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use crate::{TaskResult, command, python_executable, selection::suites::Selection};

/// The SDK book's suite. The check runs it as the step that also compiles the book's examples.
const SDK_GUIDES: &str = "test_sdk_guides.py";

/// Suites at a time. They use folders of their own, and a few wait far longer than they compute.
const SIDE_BY_SIDE: usize = 4;

/// Every suite in `scripts/`, in filename order.
pub(crate) fn discover(root: &Path) -> std::io::Result<Vec<String>> {
    let mut suites = Vec::new();
    for entry in std::fs::read_dir(root.join("scripts"))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let extension = Path::new(&name).extension().and_then(|e| e.to_str());
        if name.starts_with("test_") && matches!(extension, Some("py" | "mjs")) {
            suites.push(name);
        }
    }
    suites.sort();
    Ok(suites)
}

/// The arguments that run one Python suite. Discovery includes cases after a `__main__` guard.
fn python_args<'a>(name: &'a str, only: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["-m", "unittest", "discover", "-s", "scripts", "-p", name];
    for case in only {
        args.extend(["-k", case]);
    }
    args
}

/// Keep the guard suites in a single interpreter. Selection and module fixtures stay independent.
fn jobs(names: Vec<String>) -> VecDeque<Vec<String>> {
    let mut queue = VecDeque::new();
    let mut guards = Vec::new();
    for name in names {
        match name.as_str() {
            "test_repo_check.py" | "test_shape_rules.py" | "test_shape_ratchet.py" => {
                guards.push(name);
            }
            _ => queue.push_back(vec![name]),
        }
    }
    if !guards.is_empty() {
        queue.push_front(guards);
    }
    queue
}

/// A single suite keeps its ordinary discovery and slow-case filters.
fn suite(names: &[String], all: bool) -> Command {
    let name = &names[0];
    let mut command = if names.len() > 1 {
        let mut python = command(python_executable());
        python.arg("scripts/guard_suites.py");
        python.args(names);
        python
    } else if Path::new(name).extension().is_some_and(|ext| ext == "mjs") {
        let mut node = command("node");
        node.args(["--test", &format!("scripts/{name}")]);
        node
    } else {
        // The display-host drills start and kill hosts for half a minute.
        let only: &[&str] = if !all && name == "test_background_launch.py" {
            &[
                "LeaseCallerTests",
                "VirtualDisplayPolicyTests",
                "test_host_connection_stays_open_until_the_helper_accepts_the_grant",
            ]
        } else {
            &[]
        };
        let mut python = command(python_executable());
        python.args(python_args(name, only));
        python
    };
    command
        .env_remove("THRUM_REQUIRE_GPU")
        .env("THRUM_FORBID_GPU", "1");
    command
}

/// Runs the chosen suites, a few at a time, and prints each one's output when it ends; `all` adds
/// the slow drills. A failure stops no other suite, and the error names every one that failed.
pub(crate) fn run(chosen: &Selection, all: bool) -> TaskResult {
    let node = std::sync::LazyLock::new(|| {
        Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    });
    let (names, skipped): (Vec<String>, Vec<String>) = discover(Path::new("."))?
        .into_iter()
        .filter(|name| name != SDK_GUIDES && chosen.includes(name))
        .partition(|name| Path::new(name).extension().is_none_or(|ext| ext != "mjs") || *node);
    for name in skipped {
        writeln!(
            std::io::stdout().lock(),
            "script suite {name} skipped: node is not installed"
        )?;
    }
    let queue = Mutex::new(jobs(names));
    let done: Mutex<Vec<(Duration, String, bool)>> = Mutex::default();
    thread::scope(|scope| {
        for _ in 0..SIDE_BY_SIDE {
            scope.spawn(|| {
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pop_front();
                    let Some(names) = next else { break };
                    let started = Instant::now();
                    let output = suite(&names, all).output();
                    let name = names.join(" ");
                    let time = started.elapsed();
                    let mut out = std::io::stdout().lock();
                    drop(writeln!(out, "==> script suite: {name}"));
                    let passed = match output {
                        Ok(output) => {
                            drop(out.write_all(&output.stdout));
                            drop(out.write_all(&output.stderr));
                            output.status.success()
                        }
                        Err(error) => {
                            drop(writeln!(out, "{error}"));
                            false
                        }
                    };
                    done.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((time, name, passed));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort();
    let slowest: Vec<String> = done
        .iter()
        .rev()
        .take(5)
        .map(|(time, name, _)| format!("{name} {:.1} s", time.as_secs_f64()))
        .collect();
    if !slowest.is_empty() {
        writeln!(
            std::io::stdout().lock(),
            "slowest script suites: {}",
            slowest.join(", ")
        )?;
    }
    let failed: Vec<&str> = done
        .iter()
        .filter(|(_, _, passed)| !passed)
        .map(|(_, name, _)| name.as_str())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")).into())
    }
}

#[cfg(test)]
mod tests {
    use super::{jobs, suite};

    #[test]
    fn grouped_guards_run_exactly_the_chosen_modules() {
        let mut queue = jobs(vec![
            "test_repo_check.py".into(),
            "test_background_launch.py".into(),
            "test_shape_rules.py".into(),
        ]);
        let guards = queue.pop_front().unwrap();
        assert_eq!(
            suite(&guards, false).get_args().collect::<Vec<_>>(),
            [
                "scripts/guard_suites.py",
                "test_repo_check.py",
                "test_shape_rules.py"
            ]
        );
        assert_eq!(queue.pop_front().unwrap(), ["test_background_launch.py"]);
        assert_eq!(queue.pop_front(), None);
    }
}
