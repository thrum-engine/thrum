//! The requests and options shared by the parser, launchers and command handlers.

use std::path::PathBuf;

mod game;
mod options;
pub(crate) mod parser;
pub(crate) use game::{Cook, GameCommand, Mode, Page, Saves};
pub(crate) use options::{take_format, wants_json};

#[derive(Debug)]
pub(crate) enum Action {
    /// Every command's usage, or one command's own help.
    Help(Option<String>),
    Version,
    Tools,
    Mcp,
    Docs {
        name: Option<String>,
        search: Option<String>,
        full: bool,
    },
    Describe {
        section: Option<String>,
        name: Option<String>,
    },
    Inspect(Option<PathBuf>, crate::inspect::pose::Ask),
    Trace(Vec<String>),
    New {
        folder: PathBuf,
        /// The template that was asked for, if one was.
        template: Option<String>,
    },
    Game(GameCommand),
    Export(ExportCommand),
    Module {
        name: String,
        args: Vec<String>,
    },
}

/// What `thrum export` makes, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportTarget {
    /// An app bundle for the Mac.
    Mac,
    /// A folder any static host serves.
    Web,
    /// An Xcode project for the iPhone.
    Ios,
    /// The windowless match host for Linux, as the `host/` folder of an operator's package.
    Server,
}

impl ExportTarget {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Web => "web",
            Self::Ios => "ios",
            Self::Server => "server",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExportCommand {
    pub(crate) target: ExportTarget,
    pub(crate) out: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::{Action, GameCommand, Mode, parser::parse};
    use crate::command_table::CommandTable;

    #[test]
    fn a_viewer_starts_its_game_with_the_run_arguments_for_that_target() {
        let table = CommandTable::default_table().unwrap();
        for (flag, mode) in [
            ("--mac", Mode::Mac),
            ("--web", Mode::Web),
            ("--ios", Mode::Ios),
            ("--offscreen", Mode::Offscreen),
        ] {
            let Action::Game(run) = parse(&table, ["run", flag].map(str::to_owned), false).unwrap()
            else {
                panic!("{flag} starts no game");
            };
            let mut view = GameCommand::default();
            view.select_target(mode);
            assert_eq!(view.mode, run.mode);
            assert_eq!(view.game_args, run.game_args);
            if mode == Mode::Offscreen {
                assert_eq!(run.game_args, ["--thrum-dev-session", "offscreen"]);
            } else {
                assert_eq!(run.game_args, Vec::<String>::new());
            }
        }
    }

    fn game_args(input: &[&str]) -> Vec<String> {
        let table = CommandTable::builtin_table().expect("the commands");
        match parse(&table, input.iter().map(|&arg| arg.to_owned()), false) {
            Ok(Action::Game(game)) => game.game_args,
            Ok(_) => panic!("{input:?} starts no game"),
            Err(why) => panic!("{input:?}: {why}"),
        }
    }

    #[test]
    fn a_shot_with_a_plan_is_its_last_picture_or_a_film_of_it() {
        let here = |name: &str| std::path::absolute(name).unwrap().display().to_string();
        let (plan, png, film) = (here("throw.json"), here("throw.png"), here("film"));
        assert_eq!(
            game_args(&["shot", "throw.png", "--plan", "throw.json"]),
            ["--thrum-shot", &png, "--thrum-capture-plan", &plan]
        );
        assert_eq!(
            game_args(&["shot", "film", "--plan", "throw.json"]),
            [
                "--thrum-fixed",
                &film,
                "--thrum-capture-plan",
                &plan,
                "--thrum-shot-size",
                "960x540"
            ]
        );
        assert_eq!(
            game_args(&["shot", "film", "--size", "64x36", "--plan", "throw.json"]).len(),
            6
        );
        // With nothing to play, a name is the picture's own.
        assert_eq!(game_args(&["shot", "film"]), ["--thrum-shot", &film]);
    }
}
