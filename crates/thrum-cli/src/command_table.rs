//! Unified command table for `thrum` CLI commands and `thrum mcp` tools.
//!
//! Every CLI subcommand and every MCP tool is registered here once. Feature modules
//! (`review`, `playtest`, `bench`, `bake`) contribute their entries from their own
//! folder without editing any shared file.

use std::{collections::HashMap, fmt};

use serde_json::{Value, json};

mod builtin;

pub use crate::command_entry::{
    ArgValidator, CliContext, CliEntry, CliHandler, CommandEntry, Flag, McpContext, McpEntry,
    McpHandler, Need,
};

/// Errors raised when assembling or validating the tool's command table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandTableError {
    /// Two command table entries claimed the same name.
    DuplicateEntry {
        /// The clashing command or MCP tool name.
        name: String,
        /// The owner that registered the name first.
        first_owner: String,
        /// The owner that attempted to register the name again.
        second_owner: String,
    },
    /// An entry declared neither a CLI command nor an MCP tool.
    EmptyEntry {
        /// The entry's name.
        name: String,
        /// The owner that registered the empty entry.
        owner: String,
    },
}

impl fmt::Display for CommandTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateEntry {
                name,
                first_owner,
                second_owner,
            } => write!(
                f,
                "duplicate command table entry `{name}`: already registered by `{first_owner}`, also registered by `{second_owner}`"
            ),
            Self::EmptyEntry { name, owner } => write!(
                f,
                "command table entry `{name}` from `{owner}` has neither a CLI command nor an MCP tool"
            ),
        }
    }
}

impl std::error::Error for CommandTableError {}

/// Cut a schema to what helps somebody write a call. A shape with an example needs no more.
fn brief(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            fields.remove("additionalProperties");
            // The server says so to whoever breaks these.
            for bound in [0, 1] {
                if fields.get("minimum") == Some(&bound.into()) {
                    fields.remove("minimum");
                }
            }
            fields.remove("uniqueItems");
            if fields.get("maximum").and_then(Value::as_u64) > Some(1000) {
                fields.remove("maximum");
            }
            if fields.contains_key("examples") {
                if fields.get("type").and_then(Value::as_str) == Some("array") {
                    if let Some(items) = fields.get_mut("items") {
                        let item_type = items
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("object");
                        *items = serde_json::json!({ "type": item_type });
                    }
                } else {
                    fields.remove("items");
                }
                fields.remove("properties");
                fields.remove("required");
            }
            fields.values_mut().for_each(brief);
        }
        Value::Array(items) => items.iter_mut().for_each(brief),
        _ => {}
    }
}

type ModuleEntriesFn = fn() -> Vec<CommandEntry>;

/// The four feature-module folders wired into the default command table.
pub(crate) const MODULE_FOLDERS: &[(&str, ModuleEntriesFn)] = &[
    ("review", crate::review::commands::entries),
    ("playtest", crate::playtest::entries),
    ("bench", crate::bench::entries),
    ("bake", crate::bake::entries),
];

/// The validated, unified command table for `thrum` and `thrum mcp`.
#[derive(Clone)]
pub struct CommandTable {
    entries: Vec<CommandEntry>,
}

impl CommandTable {
    /// Build the command table containing only the built-in (`core`) entries.
    ///
    /// # Errors
    /// Returns [`CommandTableError`] if any two built-in entries share a name or an entry defines
    /// neither a CLI command nor an MCP tool.
    pub fn builtin_table() -> Result<Self, CommandTableError> {
        Self::from_sources([("core", builtin_entries())])
    }

    /// Build the default command table from built-in entries and the four module folders.
    ///
    /// # Errors
    /// Returns [`CommandTableError`] if any two entries share a name or an entry defines neither
    /// a CLI command nor an MCP tool.
    pub fn default_table() -> Result<Self, CommandTableError> {
        Self::from_sources(
            std::iter::once(("core", builtin_entries()))
                .chain(MODULE_FOLDERS.iter().map(|&(owner, load)| (owner, load()))),
        )
    }

    /// Build a command table from the default sources plus additional module contributors.
    ///
    /// # Errors
    /// Returns [`CommandTableError`] if any two entries share a name or an entry defines neither
    /// a CLI command nor an MCP tool.
    pub fn with_modules<'a>(
        extra: impl IntoIterator<Item = (&'a str, Vec<CommandEntry>)>,
    ) -> Result<Self, CommandTableError> {
        let mut sources: Vec<(&str, Vec<CommandEntry>)> = Vec::new();
        sources.push(("core", builtin_entries()));
        for &(owner, load) in MODULE_FOLDERS {
            sources.push((owner, load()));
        }
        sources.extend(extra);
        Self::from_sources(sources)
    }

    /// Assemble and validate a command table from `(owner, entries)` pairs.
    ///
    /// # Errors
    /// Returns [`CommandTableError`] if any two entries share a name or an entry defines neither
    /// a CLI command nor an MCP tool.
    pub fn from_sources<'a>(
        sources: impl IntoIterator<Item = (&'a str, Vec<CommandEntry>)>,
    ) -> Result<Self, CommandTableError> {
        let mut entries = Vec::new();
        let mut owners: HashMap<String, String> = HashMap::new();
        for (owner, module_entries) in sources {
            for entry in module_entries {
                if entry.cli.is_none() && entry.mcp.is_none() {
                    return Err(CommandTableError::EmptyEntry {
                        name: entry.name.to_owned(),
                        owner: owner.to_owned(),
                    });
                }
                if let Some(first_owner) = owners.get(entry.name) {
                    return Err(CommandTableError::DuplicateEntry {
                        name: entry.name.to_owned(),
                        first_owner: first_owner.clone(),
                        second_owner: owner.to_owned(),
                    });
                }
                owners.insert(entry.name.to_owned(), owner.to_owned());
                entries.push(entry);
            }
        }
        Ok(Self { entries })
    }

    /// Produce the full `thrum help` usage block from the table's CLI entries.
    pub fn help(&self) -> String {
        let mut lines: Vec<(usize, usize, &str)> = Vec::new();
        let mut seq = 0usize;
        for entry in &self.entries {
            if let Some(cli) = &entry.cli {
                for line in &cli.help {
                    lines.push((line.order.unwrap_or(usize::MAX), seq, line.text));
                    seq += 1;
                }
            }
        }
        lines.sort_by_key(|&(order, seq, _)| (order, seq));
        let mut out = String::new();
        for (index, (_, _, text)) in lines.into_iter().enumerate() {
            if index == 0 {
                out.push_str("usage: ");
            } else {
                out.push('\n');
                out.push_str("       ");
            }
            out.push_str(text);
        }
        out
    }

    /// What `tools/list` answers. A client reads it into every conversation, so it has the tools
    /// used most, and of each schema what a caller needs to write a call: the server refuses the
    /// rest by name, and `describe` has it whole.
    pub fn listed_tools(&self) -> Vec<Value> {
        let tools = self.entries.iter().filter_map(|entry| {
            let mcp = entry.mcp.as_ref().filter(|mcp| !mcp.seldom)?;
            let mut schema = mcp.input_schema.clone();
            brief(&mut schema);
            Some(json!({
                "name": entry.name,
                "description": mcp.description,
                "inputSchema": schema,
            }))
        });
        tools.collect()
    }

    /// Every tool with its whole schema.
    pub fn mcp_tool_schemas(&self) -> Vec<Value> {
        self.entries
            .iter()
            .filter_map(|entry| {
                let mcp = entry.mcp.as_ref()?;
                Some(json!({
                    "name": entry.name,
                    "description": mcp.description,
                    "inputSchema": mcp.input_schema,
                }))
            })
            .collect()
    }

    /// Look up a CLI command entry by name.
    pub(crate) fn find_cli(&self, name: &str) -> Option<&CliEntry> {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .and_then(|entry| entry.cli.as_ref())
    }

    /// Look up an MCP tool entry by name.
    pub(crate) fn find_mcp(&self, name: &str) -> Option<&McpEntry> {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .and_then(|entry| entry.mcp.as_ref())
    }

    /// Iterate over all CLI command names and their accepted flags (including `--help`).
    pub(crate) fn cli_commands(
        &self,
    ) -> impl Iterator<Item = (&'static str, Vec<&'static str>)> + '_ {
        self.entries.iter().filter_map(|entry| {
            let cli = entry.cli.as_ref()?;
            Some((entry.name, cli.accepted_flags()))
        })
    }

    /// Check whether `option` is allowed for CLI command `name`.
    pub(crate) fn check_cli_flag(&self, name: &str, option: &str) -> Result<(), String> {
        let flag = option.split_once('=').map_or(option, |(flag, _)| flag);
        if !flag.starts_with("--") || flag == "--help" {
            return Ok(());
        }
        if let Some(cli) = self.find_cli(name)
            && cli.accepted_flags().contains(&flag)
        {
            return Ok(());
        }
        let known = self.find_cli(name).map_or_default(CliEntry::accepted_flags);
        let near = crate::refusal::nearest(flag, known, 1);
        let hint = near
            .first()
            .map_or_else(String::new, |near| format!("Did you mean {near}? "));
        Err(format!(
            "unexpected argument {option}. {hint}`thrum {name} --help` lists the flags"
        ))
    }

    /// What `thrum <command> --help` prints: what it is for, its usage, flags and exit codes.
    pub(crate) fn command_help(&self, name: &str) -> Option<String> {
        use fmt::Write as _;
        let cli = self.find_cli(name)?;
        let mut text = format!("thrum {name}: {}\n", cli.summary);
        for (index, line) in cli.help.iter().enumerate() {
            let lead = if index == 0 { "usage:" } else { "      " };
            let _written = write!(text, "\n{lead} {}", line.text);
        }
        let named = |flag: &Flag| match flag.value {
            Some(value) => format!("{} {value}", flag.name),
            None => flag.name.to_owned(),
        };
        let help = Flag::new("--help", "Print this");
        let flags: Vec<_> = cli.flags.iter().chain([&help]).collect();
        let width = flags
            .iter()
            .map(|flag| named(flag).len())
            .max()
            .unwrap_or(0);
        let width = width.min(36);
        text.push_str("\n\nflags:");
        for flag in flags {
            let _written = write!(text, "\n  {:width$}  {}", named(flag), flag.help);
        }
        if !cli.extra_flags.is_empty() {
            let names: Vec<_> = cli.extra_flags.iter().map(|flag| flag.name).collect();
            let _written = write!(
                text,
                "\n\nThrum's own test harnesses also pass {}.",
                names.join(", ")
            );
        }
        text.push_str("\n\nexit codes:");
        for ending in crate::refusal::Ending::ALL {
            let _written = write!(text, "\n  {}  {}", ending.code(), ending.meaning());
        }
        let _written = write!(
            text,
            "\n\n`thrum docs <name>` looks up anything named here, and `thrum describe` lists what Thrum offers."
        );
        Some(text)
    }

    /// Every entry, in table order.
    pub(crate) fn entries(&self) -> &[CommandEntry] {
        &self.entries
    }
}

/// Report the four module folders wired into the default table and their contributed entries.
#[doc(hidden)]
pub fn module_folder_entries() -> Vec<(&'static str, Vec<CommandEntry>)> {
    MODULE_FOLDERS
        .iter()
        .map(|&(name, load)| (name, load()))
        .collect()
}

/// Report the four module folders wired into the default table and how many entries each gives.
#[doc(hidden)]
pub fn module_folder_counts() -> Vec<(&'static str, usize)> {
    MODULE_FOLDERS
        .iter()
        .map(|&(name, load)| (name, load().len()))
        .collect()
}

fn builtin_entries() -> Vec<CommandEntry> {
    let mut tools = crate::mcp::schemas::builtin_tools();
    let mut entries: Vec<_> = builtin::commands()
        .into_iter()
        .map(|(name, cli)| {
            match tools.iter().position(|(tool, _)| *tool == name) {
                // A command and a tool of one name are one entry.
                Some(at) => CommandEntry::both(name, cli, tools.remove(at).1),
                None => CommandEntry::cli(name, cli),
            }
        })
        .collect();
    entries.extend(
        tools
            .into_iter()
            .map(|(name, mcp)| CommandEntry::mcp(name, mcp)),
    );
    entries
}
