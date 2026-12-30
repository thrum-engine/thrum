//! A contribution to the CLI, MCP, or both. Handlers receive only their command context.

use crate::{ProcessEnvironment, response};
use serde_json::{Value, json};
use std::{io::Write, path::Path, process::ExitCode};

/// One `--flag` of a command, as `thrum <command> --help` and `thrum describe` show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flag {
    pub(crate) name: &'static str,
    pub(crate) value: Option<&'static str>,
    pub(crate) help: &'static str,
}

impl Flag {
    /// A flag that takes no value.
    #[must_use]
    pub const fn new(name: &'static str, help: &'static str) -> Self {
        Self {
            name,
            value: None,
            help,
        }
    }

    /// A flag that takes a value, named as the help shows it, such as `<file>` or `text|json`.
    #[must_use]
    pub const fn taking(name: &'static str, value: &'static str, help: &'static str) -> Self {
        Self {
            name,
            value: Some(value),
            help,
        }
    }
}

/// The flag of every command that finishes: with `json`, one document on standard output.
pub(crate) const FORMAT: Flag = Flag::taking(
    "--message-format",
    "text|json",
    "Print text (default) or one JSON document, a refusal included",
);

/// Execution context passed to a module-contributed CLI command handler.
pub struct CliContext<'a> {
    /// Working directory the command runs in.
    pub directory: &'a Path,
    /// Process environment inputs.
    pub environment: &'a ProcessEnvironment,
    /// Standard output sink.
    pub stdout: &'a mut dyn Write,
    /// Standard error sink.
    pub stderr: &'a mut dyn Write,
    /// Whether the command line asked for `--message-format json`.
    pub json: bool,
}

impl CliContext<'_> {
    /// Report a refusal in the format asked for. Its code settles the exit code.
    pub fn refuse(&mut self, error: &(dyn std::error::Error + 'static)) -> ExitCode {
        response::fail_to(error, self.json, self.stdout, self.stderr)
    }

    /// Print what the command answers with, as one JSON document or as `text`.
    pub fn answer(&mut self, document: &Value, text: &str) -> ExitCode {
        match response::answer(self.stdout, document, text, self.json) {
            Ok(code) => code,
            Err(error) => self.refuse(error.as_ref()),
        }
    }

    /// Report that the command line was not understood.
    pub fn misread(&mut self, error: &str) -> ExitCode {
        let refusal = crate::refusal::Refusal::new("invalid-command", error);
        response::fail_to(&refusal, self.json, self.stdout, self.stderr)
    }
}

/// Handler for a module-contributed CLI command.
pub type CliHandler = fn(&mut CliContext<'_>, &[String]) -> ExitCode;

/// Optional argument validator for syntax checks without running a command.
pub type ArgValidator = fn(&[String]) -> Result<(), String>;

/// Execution context passed to a module-contributed MCP tool handler.
pub struct McpContext<'a> {
    /// Working directory the server runs in.
    pub directory: &'a Path,
    /// Process environment inputs.
    pub environment: &'a ProcessEnvironment,
}

/// Handler for a module-contributed MCP tool. Its error keeps its code on the way out.
pub type McpHandler = fn(&McpContext<'_>, &Value) -> Result<Value, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HelpLine {
    pub(crate) text: &'static str,
    pub(crate) order: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltinCli {
    New,
    Run,
    Serve,
    Check,
    Shot,
    Export,
    Trace,
    Tools,
    Mcp,
    Docs,
    Inspect,
    Describe,
    Help,
}

#[derive(Clone)]
pub(crate) enum CliRun {
    Builtin(BuiltinCli),
    Module(CliHandler),
}

/// The CLI half of a command table entry.
#[derive(Clone)]
pub struct CliEntry {
    pub(crate) summary: &'static str,
    pub(crate) flags: &'static [Flag],
    /// Flags of the repository's own harnesses, which the help keeps apart.
    pub(crate) extra_flags: &'static [Flag],
    pub(crate) help: Vec<HelpLine>,
    pub(crate) validate: Option<ArgValidator>,
    pub(crate) run: CliRun,
}

impl CliEntry {
    /// Define a CLI command contributed by a module folder. `summary` is the sentence its
    /// `--help` opens with.
    pub fn new(
        summary: &'static str,
        flags: &'static [Flag],
        help: &'static [&'static str],
        run: CliHandler,
    ) -> Self {
        Self {
            summary,
            flags,
            extra_flags: &[],
            help: help
                .iter()
                .map(|&text| HelpLine { text, order: None })
                .collect(),
            validate: None,
            run: CliRun::Module(run),
        }
    }

    /// Attach an optional argument validator checked without running the command.
    #[must_use]
    pub fn with_validator(mut self, validate: ArgValidator) -> Self {
        self.validate = Some(validate);
        self
    }

    pub(super) fn builtin(
        kind: BuiltinCli,
        summary: &'static str,
        flags: &'static [Flag],
        extra_flags: &'static [Flag],
        help: &[(usize, &'static str)],
    ) -> Self {
        Self {
            summary,
            flags,
            extra_flags,
            help: help
                .iter()
                .map(|&(order, text)| HelpLine {
                    text,
                    order: Some(order),
                })
                .collect(),
            validate: None,
            run: CliRun::Builtin(kind),
        }
    }

    /// All `--flag` names this CLI command accepts, including `--help`.
    pub(crate) fn accepted_flags(&self) -> Vec<&'static str> {
        self.flags
            .iter()
            .chain(self.extra_flags.iter())
            .map(|flag| flag.name)
            .chain(["--help"])
            .collect()
    }

    /// Whether the command answers with one JSON document when asked.
    pub(crate) fn answers_in_json(&self) -> bool {
        self.flags.iter().any(|flag| flag.name == FORMAT.name)
    }
}

#[derive(Clone)]
pub(crate) enum McpRun {
    Builtin,
    Module(McpHandler),
}

/// Arguments that a tool needs only when another argument has one value.
#[derive(Debug, Clone, Copy)]
pub struct Need {
    /// The deciding argument, as a dotted path such as `group.by`.
    pub field: &'static str,
    /// The value that brings the need.
    pub value: &'static str,
    /// The arguments then needed, beside the deciding one.
    pub needs: &'static [&'static str],
}

/// The MCP half of a command table entry.
#[derive(Clone)]
pub struct McpEntry {
    pub(crate) description: &'static str,
    pub(crate) input_schema: Value,
    pub(crate) needs: &'static [Need],
    /// Whether `tools/list` leaves it out and the tool `more` calls it.
    pub(crate) seldom: bool,
    pub(crate) run: McpRun,
}

impl McpEntry {
    /// Define an MCP tool contributed by a module folder.
    pub fn new(description: &'static str, input_schema: Value, run: McpHandler) -> Self {
        Self {
            description,
            input_schema,
            needs: &[],
            seldom: false,
            run: McpRun::Module(run),
        }
    }

    /// Name the arguments that one operation needs, which JSON Schema for tools cannot say.
    #[must_use]
    pub fn with_needs(mut self, needs: &'static [Need]) -> Self {
        self.needs = needs;
        self
    }

    /// Leave it out of the list that every client reads into every conversation. The tool `more`
    /// names it and calls it.
    #[must_use]
    pub fn seldom(mut self) -> Self {
        self.seldom = true;
        self
    }

    pub(crate) fn builtin(description: &'static str, input_schema: Value) -> Self {
        Self {
            description,
            input_schema,
            needs: &[],
            seldom: false,
            run: McpRun::Builtin,
        }
    }
}

/// One entry in the tool's unified command table: a CLI command, an MCP tool, or both.
#[derive(Clone)]
pub struct CommandEntry {
    pub(crate) name: &'static str,
    pub(crate) cli: Option<CliEntry>,
    pub(crate) mcp: Option<McpEntry>,
}

impl CommandEntry {
    /// Create an entry that provides a CLI command.
    pub fn cli(name: &'static str, cli: CliEntry) -> Self {
        Self {
            name,
            cli: Some(cli),
            mcp: None,
        }
    }

    /// Create an entry that provides an MCP tool.
    pub fn mcp(name: &'static str, mcp: McpEntry) -> Self {
        Self {
            name,
            cli: None,
            mcp: Some(mcp),
        }
    }

    /// Create an entry that provides both a CLI command and an MCP tool under the same name.
    pub fn both(name: &'static str, cli: CliEntry, mcp: McpEntry) -> Self {
        Self {
            name,
            cli: Some(cli),
            mcp: Some(mcp),
        }
    }

    /// The entry's registered command or MCP tool name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Usage lines contributed to `thrum help` by this entry, if it defines a CLI command.
    #[must_use]
    pub fn cli_help_lines(&self) -> Vec<&'static str> {
        self.cli
            .as_ref()
            .map_or_default(|cli| cli.help.iter().map(|line| line.text).collect())
    }

    /// The `tools/list` schema entry contributed by this entry, if it defines an MCP tool.
    #[must_use]
    pub fn mcp_tool_schema(&self) -> Option<Value> {
        let mcp = self.mcp.as_ref()?;
        Some(json!({
            "name": self.name,
            "description": mcp.description,
            "inputSchema": mcp.input_schema,
        }))
    }
}
