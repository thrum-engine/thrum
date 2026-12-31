//! Per-step wall times, test durations and rerun verdicts gathered by `./dev check` and `./dev quick`.

use std::{
    error::Error,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

use crate::{
    lane,
    load_verdict::{self, Verdict},
    nextest::{self, PoolWidth, SLOW_TEST_SECONDS, TestTime},
    runner::{self, NEXTEST_STORE, TaskResult},
};

/// What a check has done so far: each step's wall time, and each test's time.
#[derive(Default)]
pub(crate) struct CheckRecord {
    pub(crate) steps: Vec<(String, Duration, bool)>,
    pub(crate) tests: Vec<TestTime>,
    /// The cases the time limit stopped, after their second run alone.
    pub(crate) retried: Vec<load_verdict::Retried>,
    width: Option<PoolWidth>,
}

impl CheckRecord {
    pub(crate) fn new(width: PoolWidth) -> Self {
        Self {
            width: Some(width),
            ..Self::default()
        }
    }

    /// An empty record for steps that run at the same time as this one's.
    pub(crate) fn beside(&self) -> Self {
        Self {
            width: self.width,
            ..Self::default()
        }
    }

    /// Adds what [`beside`](Self::beside)'s record gathered.
    pub(crate) fn add(&mut self, other: Self) {
        self.steps.extend(other.steps);
        self.tests.extend(other.tests);
        self.retried.extend(other.retried);
    }

    pub(crate) fn step(
        &mut self,
        name: &str,
        work: impl FnOnce(&mut Self) -> TaskResult,
    ) -> TaskResult {
        writeln!(std::io::stdout().lock(), "==> {name}")?;
        let start = Instant::now();
        let result = work(self);
        self.steps
            .push((name.to_owned(), start.elapsed(), result.is_ok()));
        result
    }

    /// A step beside others: what its commands write is printed in one piece when it ends.
    pub(crate) fn captured_step(
        &mut self,
        name: &str,
        work: impl FnOnce(&mut Self) -> TaskResult,
    ) -> TaskResult {
        let start = Instant::now();
        let (result, output) = lane::captured(|| work(self))?;
        let time = start.elapsed();
        self.steps.push((name.to_owned(), time, result.is_ok()));
        let mut out = std::io::stdout().lock();
        writeln!(out, "==> {name}, {:.1} s", time.as_secs_f64())?;
        out.write_all(&output)?;
        result
    }

    /// Runs cargo-nextest with `args` after `cargo nextest run`, then judges its report. A case the
    /// limit stopped runs once more after the others, alone, with the same build and limit, while
    /// the Mac's load is measured.
    pub(crate) fn nextest(
        &mut self,
        root: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> TaskResult {
        let store = root.join(NEXTEST_STORE);
        let width = self.width.unwrap_or(PoolWidth::One);
        let (ran, xml) = nextest::run(&store, "default", args, width, env)?;
        let mut rerun = load_verdict::NextestRerun {
            junit: store.join(nextest::RERUN_PROFILE).join("junit.xml"),
            command: |case: &load_verdict::Stopped| {
                let filter = load_verdict::exact_filter(&case.name);
                let alone = nextest::serial_args(args, &filter);
                let mut command = nextest::command(nextest::RERUN_PROFILE, &alone, width);
                command.envs(env.iter().copied());
                Ok(command)
            },
        };
        self.judge(
            ran,
            nextest::junit_times(&xml),
            &mut rerun,
            &mut load_verdict::MacProbe::new(),
        )
    }

    /// A pass alone passes a stopped case. One stopped again on a busy Mac is recorded as unjudged
    /// and leaves the step passing, so the command exits 75 only when nothing else failed. One
    /// stopped again on a quiet Mac, an assertion or a runner error fails the step.
    fn judge(
        &mut self,
        ran: TaskResult,
        times: Vec<TestTime>,
        rerun: &mut impl load_verdict::Rerun,
        probe: &mut impl load_verdict::Probe,
    ) -> TaskResult {
        let stopped: Vec<load_verdict::Stopped> = times
            .iter()
            .filter(|test| test.timed_out)
            .map(|test| load_verdict::Stopped {
                name: test.name.clone(),
                first: test.seconds,
                run: 0,
            })
            .collect();
        let other_failure = times.iter().any(|test| test.failed && !test.timed_out)
            || (ran.is_err() && stopped.is_empty());
        for test in &stopped {
            writeln!(
                std::io::stdout().lock(),
                "stopped at its time limit: {}; it runs once more, alone, after the others",
                test.name
            )?;
        }
        let retried = load_verdict::retry_stopped(stopped, nextest::RERUN_SECONDS, rerun, probe)?;
        let verdict = load_verdict::judge(other_failure, &retried);
        self.tests.extend(times);
        self.retried.extend(retried);
        match verdict {
            Verdict::Pass | Verdict::Unjudged => Ok(()),
            Verdict::Fail if other_failure => ran.and(Err("a test failed".into())),
            Verdict::Fail => Err(
                "a stopped test did not pass alone: make it fast, or mark it \
                                  #[ignore = \"long: <why>\"] and list its binary in \
                                  .config/long-tests.txt"
                    .into(),
            ),
        }
    }

    /// The command's exit: a failed step fails it; otherwise a case stopped twice on a busy Mac
    /// leaves it unjudged (75).
    pub(crate) fn exit(&self, result: TaskResult) -> Result<u8, Box<dyn Error>> {
        result?;
        let unjudged: Vec<&str> = self
            .retried
            .iter()
            .filter(|case| case.verdict() == Verdict::Unjudged)
            .map(|case| case.stopped.name.as_str())
            .collect();
        if unjudged.is_empty() {
            return Ok(0);
        }
        writeln!(
            std::io::stderr().lock(),
            "unjudged: the Mac was busy when these were stopped a second time: {}",
            unjudged.join(", ")
        )?;
        Ok(runner::EXIT_UNJUDGED)
    }

    /// The closing summary, printed whether the check passed or failed.
    pub(crate) fn summary(&mut self, command: &str, started: Instant) -> TaskResult {
        let mut out = std::io::stdout().lock();
        writeln!(out, "\n{command} step times (wall):")?;
        for (name, elapsed, passed) in &self.steps {
            let mark = if *passed { "" } else { "  FAILED" };
            writeln!(out, "  {:>8.1} s  {name}{mark}", elapsed.as_secs_f64())?;
        }
        writeln!(
            out,
            "  {:>8.1} s  total{}",
            started.elapsed().as_secs_f64(),
            crate::load::average()
                .map_or_else(String::new, |load| format!(", load average {load:.0}"))
        )?;
        if self.tests.is_empty() {
            return Ok(());
        }
        self.tests.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
        writeln!(out, "{} tests ran; the slowest:", self.tests.len())?;
        for (index, test) in self.tests.iter().enumerate() {
            let slow = test.seconds > SLOW_TEST_SECONDS;
            if index >= 5 && !slow {
                break;
            }
            let over = if slow {
                "  (over 10 s: make it fast)"
            } else {
                ""
            };
            writeln!(out, "  {:>8.1} s  {}{over}", test.seconds, test.name)?;
        }
        for line in load_verdict::lines(command, &self.retried) {
            writeln!(out, "{line}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_verdict::fixture::{Ended, FixedLoad, ScriptedRerun, junit};

    /// The step's result and the command's exit code after `cases` and the scripted second runs.
    fn exit(
        cases: &[(&str, &str, f64, Ended)],
        mut rerun: ScriptedRerun,
        mut load: FixedLoad,
    ) -> (Option<u8>, Vec<(String, usize)>, u32) {
        let mut record = CheckRecord::default();
        let failed = cases.iter().any(|case| !matches!(case.3, Ended::Pass));
        let ran = if failed {
            Err("exit 100".into())
        } else {
            Ok(())
        };
        let times = nextest::junit_times(&junit(cases));
        let result = record.judge(ran, times, &mut rerun, &mut load);
        (record.exit(result).ok(), rerun.started, load.samples)
    }

    #[test]
    fn a_stopped_case_is_judged_by_its_run_alone_and_the_load() {
        let slow = ("p::it", "slow", 10.0, Ended::Stopped);
        let rerun = |seconds, timed_out| {
            ScriptedRerun::default().with("p::it slow", seconds, timed_out, false)
        };
        let (code, started, _) = exit(&[slow], rerun(2.0, false), FixedLoad::quiet());
        assert_eq!(code, Some(0));
        assert_eq!(started, [("p::it slow".to_owned(), 0)]);
        let (code, _, _) = exit(&[slow], rerun(30.0, true), FixedLoad::busy());
        assert_eq!(code, Some(75));
        let (code, _, _) = exit(&[slow], rerun(30.0, true), FixedLoad::quiet());
        assert_eq!(code, None);
        // An assertion fails whatever the load, and is not run again.
        let wrong = ("p::it", "wrong", 0.1, Ended::Assertion);
        let (code, started, _) = exit(&[slow, wrong], rerun(30.0, true), FixedLoad::busy());
        assert_eq!(code, None);
        assert_eq!(started.len(), 1);
        let (code, _, samples) = exit(
            &[("p::it", "fast", 0.1, Ended::Pass)],
            ScriptedRerun::default(),
            FixedLoad::busy(),
        );
        assert_eq!((code, samples), (Some(0), 0));
    }
}
