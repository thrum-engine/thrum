//! Inputs selected once from the launching process, shared by every command and nested game.

use crate::{
    args::{GameCommand, Mode},
    catalog, engine, source, versions,
};
use std::{ffi::OsString, path::Path, sync::Arc};

/// Operations a tools page can start in a session of its own. The command
/// supplies both once, including for any games launched from that page.
#[derive(Clone, Copy)]
pub(crate) struct Review {
    pub(crate) play: fn(&Path, &ProcessEnvironment, crate::review::stage::Turns),
    pub(crate) keep:
        fn(&Path, &ProcessEnvironment, &Recent<'_>) -> crate::Result<serde_json::Value>,
}

pub(crate) struct Recent<'a> {
    pub(crate) address: &'a str,
    pub(crate) seconds: Option<u64>,
    pub(crate) clipboard: Option<fn(&str) -> bool>,
}

/// The owner's opener is interactive. An unattended run has a URL-only route
/// unless its caller explicitly provides an owned browser driver.
#[derive(Clone)]
pub(super) struct Browser {
    pub(super) program: Option<OsString>,
    pub(super) unattended: bool,
    /// Whether it is for an agent's own game, which is not the one that this folder's commands mean
    /// while a person plays there.
    pub(super) beside: bool,
    /// What the tool was started with, for the games that its page starts.
    vars: Arc<[(OsString, OsString)]>,
    review: Review,
}

impl Browser {
    fn new(review: Review) -> Self {
        Self {
            program: None,
            unattended: false,
            beside: false,
            vars: Arc::default(),
            review,
        }
    }

    /// A private replay or engine scene has no opener or inherited game-specific variables.
    pub(crate) fn private(&self) -> Self {
        Self {
            unattended: true,
            ..Self::new(self.review)
        }
    }

    pub(crate) fn review(&self) -> (Review, ProcessEnvironment) {
        (
            self.review,
            ProcessEnvironment::selected(self.vars.iter().cloned(), self.review),
        )
    }

    /// For a game that an agent started: nothing opens by itself, and the games that its page
    /// starts are built as this one was.
    pub(super) fn for_agent(&self) -> Self {
        Self {
            program: None,
            unattended: true,
            beside: true,
            vars: Arc::clone(&self.vars),
            review: self.review,
        }
    }
}

#[derive(Default)]
pub(crate) struct IosEnvironment {
    pub(crate) device: Option<String>,
    pub(crate) witness: Option<OsString>,
    pub(crate) touch_script: Option<OsString>,
    pub(crate) sound_tap: Vec<String>,
}

#[derive(Default, Debug, PartialEq, Eq)]
enum BuildSchedule {
    #[default]
    Automatic,
    Sequential,
    WindowPrebuild,
}

/// Process inputs for the command pipeline.
pub struct ProcessEnvironment {
    pub(super) rustc: Option<OsString>,
    pub(super) path: Option<OsString>,
    pub(super) fixture: Option<OsString>,
    pub(super) web_debug_names: bool,
    schedule: BuildSchedule,
    pub(super) cargo_home: Option<std::path::PathBuf>,
    pub(super) engine: engine::Settings,
    pub(super) browser: Browser,
    pub(super) ios: IosEnvironment,
    /// A live game's silenced output tap, passed to the Mac and simulator shells as launch options.
    pub(super) sound_tap: Vec<String>,
    /// A match service's launch contract, passed to `thrum serve`'s host as launch options.
    launch_contract: Vec<OsString>,
    /// The version of the engine that the game named until now, when `thrum-cli` saw it change.
    moved_from: Option<String>,
    /// Compile what the command needs and end there, for a caller who must not hold a device meanwhile.
    pub(super) only_compile: bool,
    /// How long a trace's replay may go without committing a tick before the tool gives up,
    /// when a test sets it shorter than the tool's own.
    pub(super) trace_silence: Option<std::time::Duration>,
}

impl ProcessEnvironment {
    pub(super) fn empty(review: Review) -> Self {
        Self {
            rustc: None,
            path: None,
            fixture: None,
            web_debug_names: false,
            schedule: BuildSchedule::Automatic,
            cargo_home: None,
            engine: engine::Settings::default(),
            browser: Browser::new(review),
            ios: IosEnvironment::default(),
            sound_tap: Vec::new(),
            launch_contract: Vec::new(),
            moved_from: None,
            only_compile: false,
            trace_silence: None,
        }
    }

    pub(super) fn report_move(&self) {
        if let Some(from) = &self.moved_from {
            versions::tell_of_the_move(from);
        }
    }

    pub(super) fn launch_options(&self, game: &mut GameCommand) {
        game.web_debug_names = self.web_debug_names;
        match game.mode {
            Mode::Mac | Mode::Offscreen => game.game_args.extend(self.sound_tap.iter().cloned()),
            Mode::Serve => game.game_args.extend(
                self.launch_contract
                    .iter()
                    .map(|value| value.to_string_lossy().into_owned()),
            ),
            _ => {}
        }
    }

    pub(super) fn prebuild(&self) -> bool {
        self.schedule == BuildSchedule::WindowPrebuild
    }

    pub(super) fn parallel(&self, command: &GameCommand) -> bool {
        match self.schedule {
            BuildSchedule::Automatic => true,
            BuildSchedule::Sequential => false,
            BuildSchedule::WindowPrebuild => command.mode == Mode::Mac && !command.mcp,
        }
    }

    /// Say what changed for a game whose art was of another version. `thrum-cli` saw no move if a plain
    /// Cargo, an editor or a command that builds nothing came first.
    pub(crate) fn tell_of_the_move(&self, art: &catalog::Assets) {
        let Some(moved) = &art.moved else { return };
        if let Some(from) = &moved.from
            && self.moved_from.is_none()
            && source::released().is_some()
        {
            versions::tell_of_the_move(from);
        }
        if moved.renamed {
            crate::engine_kit::release::say(format_args!(
                "thrum: src/art.rs names your assets as this version does now"
            ));
        }
    }

    pub(super) fn selected(
        vars: impl IntoIterator<Item = (OsString, OsString)>,
        review: Review,
    ) -> Self {
        let vars: Vec<_> = vars.into_iter().collect();
        let mut selected = Self::empty(review);
        let mut default_cargo_home = None;
        let mut lease = None;
        let mut join_offered = false;
        let mut background = None;
        let mut automation = false;
        let (mut tap, mut tap_seconds) = (None, None);
        for (key, value) in vars.iter().cloned() {
            match key.to_str() {
                Some("RUSTC") => selected.rustc = Some(value),
                Some("PATH") => selected.path = Some(value),
                Some("CARGO_HOME") if !value.is_empty() => selected.cargo_home = Some(value.into()),
                Some("HOME") => default_cargo_home = Some(Path::new(&value).join(".cargo")),
                Some("THRUM_PROOF_ASSETS") => selected.fixture = Some(value),
                Some("THRUM_WEB_DEBUG_NAMES") => selected.web_debug_names = value == "1",
                Some("CARGO_BUILD_JOBS" | "CARGO_MAKEFLAGS") => {
                    selected.schedule = BuildSchedule::Sequential;
                }
                Some("THRUM_MOVED_FROM") => selected.moved_from = value.into_string().ok(),
                Some("THRUM_ONLY_COMPILE") => selected.only_compile = value == "1",
                Some("THRUM_LEASE_BUILD_MODE") => lease = Some(value),
                Some("THRUM_LEASE_BUILD_JOIN") => join_offered = value == "offer",
                Some("THRUM_BROWSER") => selected.browser.program = Some(value),
                Some("THRUM_BACKGROUND") => background = Some(value == "1"),
                Some("THRUM_IOS_DEVICE") => selected.ios.device = value.into_string().ok(),
                Some("THRUM_IOS_WITNESS") => selected.ios.witness = Some(value),
                Some("THRUM_IOS_TOUCH_SCRIPT") => selected.ios.touch_script = Some(value),
                Some("THRUM_SOUND_TAP") => tap = value.into_string().ok(),
                Some("THRUM_SOUND_TAP_SECONDS") => tap_seconds = value.into_string().ok(),
                Some("THRUM_TRACE_SILENCE_MS") => {
                    if let Some(ms) = value.to_str().and_then(|ms| ms.parse().ok()) {
                        selected.trace_silence = Some(std::time::Duration::from_millis(ms));
                    }
                }
                Some(
                    name @ ("THRUM_HOST_BIND"
                    | "THRUM_HOST_EMPTY_SECONDS"
                    | "THRUM_HOST_LONGEST_SECONDS"),
                ) => {
                    let flag = format!("--{}", name.to_ascii_lowercase().replace('_', "-"));
                    selected.launch_contract.extend([flag.into(), value]);
                }
                Some("AGENT_ROLE") => {
                    automation = matches!(value.to_str(), Some("build" | "review"));
                }
                _ => (),
            }
        }
        selected.cargo_home = selected.cargo_home.or(default_cargo_home);
        selected.engine = engine::Settings::from_vars(&vars, selected.cargo_home.as_deref());
        // An older prebuild kills the tool at the first game build. Overlap
        // the rules check only if the helper can wait for both results.
        if let Some(mode) = lease
            && selected.schedule == BuildSchedule::Automatic
        {
            selected.schedule = if mode == "prebuild" && join_offered {
                BuildSchedule::WindowPrebuild
            } else {
                BuildSchedule::Sequential
            };
        }
        selected.browser.unattended = background.unwrap_or(automation);
        selected.browser.vars = vars.into();
        if let Some(tap) = tap {
            selected.sound_tap = vec!["--thrum-sound-tap".into(), tap];
            if let Some(seconds) = tap_seconds {
                selected
                    .sound_tap
                    .extend(["--thrum-sound-tap-seconds".into(), seconds]);
            }
        }
        selected.ios.sound_tap.clone_from(&selected.sound_tap);
        selected
    }
}

pub(crate) fn prepared_path(
    compiler: &std::ffi::OsStr,
    path: Option<&OsString>,
) -> Option<OsString> {
    let compiler_folder = Path::new(compiler)
        .parent()
        .filter(|path| path.is_absolute())?;
    std::env::join_paths(
        std::iter::once(compiler_folder.to_owned())
            .chain(path.into_iter().flat_map(std::env::split_paths)),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::{BuildSchedule, ProcessEnvironment};

    #[test]
    fn only_a_cooperating_prebuild_can_share_the_default_job_budget() {
        let schedule = |settings: &[(&str, &str)]| {
            ProcessEnvironment::from_vars(settings.iter().map(|&(k, v)| (k.into(), v.into())))
                .schedule
        };
        let offer = ("THRUM_LEASE_BUILD_JOIN", "offer");
        let prebuild = ("THRUM_LEASE_BUILD_MODE", "prebuild");
        let lease = ("THRUM_LEASE_BUILD_MODE", "lease");
        assert_eq!(schedule(&[]), BuildSchedule::Automatic);
        assert_eq!(schedule(&[offer]), BuildSchedule::Automatic);
        assert_eq!(schedule(&[prebuild, offer]), BuildSchedule::WindowPrebuild);
        assert_eq!(schedule(&[prebuild]), BuildSchedule::Sequential);
        assert_eq!(schedule(&[offer, lease]), BuildSchedule::Sequential);
        for budget in [("CARGO_BUILD_JOBS", "3"), ("CARGO_MAKEFLAGS", "-j")] {
            assert_eq!(
                schedule(&[prebuild, budget, offer]),
                BuildSchedule::Sequential
            );
        }
    }

    /// `thrum serve` hands the match service's three launch-contract values to the game's
    /// host as the options its contract reader takes (`live/contract.rs`), and nothing else.
    #[test]
    fn the_launch_contract_environment_becomes_the_hosts_launch_options() {
        let contract = |settings: &[(&str, &str)]| {
            ProcessEnvironment::from_vars(settings.iter().map(|&(k, v)| (k.into(), v.into())))
                .launch_contract
                .into_iter()
                .map(|value| value.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            contract(&[("THRUM_HOST", "x"), ("THRUM_MATCH_LISTEN", "y")]),
            Vec::<String>::new()
        );
        assert_eq!(
            contract(&[
                ("THRUM_HOST_BIND", "127.0.0.1:47000"),
                ("THRUM_HOST_EMPTY_SECONDS", "300"),
                ("THRUM_HOST_LONGEST_SECONDS", "3600"),
            ]),
            [
                "--thrum-host-bind",
                "127.0.0.1:47000",
                "--thrum-host-empty-seconds",
                "300",
                "--thrum-host-longest-seconds",
                "3600",
            ]
        );
    }
}
