//! The requests and options shared by the parser, launchers and command handlers.

use std::path::PathBuf;

mod game;
mod options;
pub(crate) use game::{Cook, GameCommand, Mode, Page, Saves};
pub(crate) use options::{argument, take_format, wants_json};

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
