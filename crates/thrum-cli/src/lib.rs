//! Pipeline shared by the installed command and the repository's existing Cargo alias.

use std::{
    io::{self, BufRead, Write},
    path::Path,
    process::ExitCode,
};

mod args;
mod bake;
mod bench;
mod bind;
mod book;
mod catalog;
mod cli_parser;
mod cloth;
mod command_entry;
#[doc(hidden)]
pub mod command_table;
mod describe;
pub mod dev_link;
mod direct;
mod edition;
mod editor;
mod engine;
mod engine_kit;
mod export;
mod figure;
mod get;
mod inspect;
mod launch;
mod listen;
mod loopback;
mod mcp;
mod metadata;
mod one_graph;
mod own;
mod playtest;
mod pointed;
mod process;
mod project;
mod reach;
mod refusal;
mod response;
mod review;
mod review_commands;
mod rules;
mod scene;
mod source;
mod stages;
mod starts;
mod targets;
mod template;
mod tools_page;
mod versions;
mod view;
mod written;

use args::{Action, ExportTarget};
#[doc(hidden)]
pub use catalog::asset_catalog;
use cli_parser::parse;
use command_entry::{CliContext, CliRun};
use command_table::{CommandTable, CommandTableError};
#[doc(hidden)]
pub use engine::compile_one;
use refusal::{Refusal, Result};
use serde_json::{Value, json};
use thrum_cook::fs;

use book::answer::{found_document, found_text, search_document, search_text};
pub use process::ProcessEnvironment;
use process::prepared_path;
use project::{dispatch, prepared_game};
use response::{answer, fail_to};

const REVIEW: process::Review = process::Review {
    play: mcp::beside::page::play,
    keep: mcp::experiment::moment::keep_recent,
};

impl Default for ProcessEnvironment {
    fn default() -> Self {
        Self::empty(REVIEW)
    }
}

impl ProcessEnvironment {
    /// Select process inputs without letting libraries read process-global configuration.
    pub fn from_vars(
        vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    ) -> Self {
        Self::selected(vars, REVIEW)
    }
}

/// Dispatch the installed command or the checkout's legacy alias.
pub fn entry(
    input: impl IntoIterator<Item = String>,
    legacy: Option<&Path>,
    environment: &ProcessEnvironment,
) -> ExitCode {
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    environment.report_move();
    entry_with_table(
        CommandTable::default_table(),
        input,
        legacy,
        environment,
        &mut stdout,
        &mut stderr,
    )
}

/// Dispatch a command line against a supplied command table and output sinks.
#[doc(hidden)]
pub fn entry_with_table(
    table: std::result::Result<CommandTable, CommandTableError>,
    input: impl IntoIterator<Item = String>,
    legacy: Option<&Path>,
    environment: &ProcessEnvironment,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let table = match table {
        Ok(table) => table,
        Err(error) => return fail_to(&error, false, stdout, stderr),
    };
    let input: Vec<String> = input.into_iter().collect();
    let json = args::wants_json(&input);
    let action = match parse(&table, input, legacy.is_some()) {
        Ok(action) => action,
        Err(error) => {
            let refusal = Refusal::new("invalid-command", error);
            return fail_to(&refusal, json, stdout, stderr);
        }
    };
    let result: Result<ExitCode> = match action {
        Action::Help(None) if json => describe::document(&table, None, None)
            .map_err(Into::into)
            .and_then(|document| answer(stdout, &document, "", true)),
        Action::Help(Some(name)) if json => {
            describe::document(&table, Some("commands"), Some(&name))
                .map_err(Into::into)
                .and_then(|document| answer(stdout, &document, "", true))
        }
        Action::Help(name) => {
            let text = name.and_then(|name| table.command_help(&name));
            answer(
                stdout,
                &json!({}),
                &text.unwrap_or_else(|| table.help()),
                false,
            )
        }
        Action::Version => answer(
            stdout,
            &json!({"success": true, "version": source::VERSION, "revision": source::REVISION}),
            &format!("thrum {} ({})", source::VERSION, source::REVISION),
            json,
        ),
        Action::New { folder, template } => {
            let name = template.as_deref().unwrap_or(template::NAMES[0]);
            template::create(&folder, name)
                .map_err(Into::into)
                .and_then(|()| made(&folder, name, template.is_some(), environment, json, stdout))
        }
        Action::Tools => std::env::current_dir()
            .map_err(Into::into)
            .and_then(|directory| tools_page::open_running(&directory, &environment.browser))
            .and_then(|address| {
                let opened = json!({"success": true, "address": address});
                answer(stdout, &opened, "", json)
            }),
        Action::Trace(args) => std::env::current_dir()
            .map_err(Into::into)
            .and_then(|directory| mcp::trace::cli(&directory, environment, &args, json, stdout))
            .map(|()| ExitCode::SUCCESS),
        Action::Docs {
            search: Some(words),
            ..
        } => {
            let hits = book::search::search(&table, &words);
            answer(
                stdout,
                &search_document(&words, &hits),
                &search_text(&words, &hits),
                json,
            )
        }
        Action::Docs { name, full, .. } => book::lookup::find(&table, name.as_deref(), full)
            .map_err(Into::into)
            .and_then(|found| {
                let text = if full {
                    found.text.clone()
                } else {
                    found_text(&found)
                };
                answer(stdout, &found_document(&found), &text, json)
            }),
        Action::Describe { section, name } => {
            let (section, name) = (section.as_deref(), name.as_deref());
            describe::document(&table, section, name)
                .map_err(Into::into)
                .and_then(|document| {
                    let text = if json {
                        String::new()
                    } else {
                        describe::text(&table, section, name)
                    };
                    answer(stdout, &document, &text, json)
                })
        }
        Action::Inspect(path, ask) => std::env::current_dir()
            .map_err(Into::into)
            .and_then(|directory| match &path {
                Some(path) if ask != inspect::pose::Ask::default() => {
                    inspect::run_pose(&directory, path, &ask, json, stdout)
                }
                _ => inspect::run_cli(&directory, path.as_deref(), json, stdout),
            })
            .map(|()| ExitCode::SUCCESS),
        Action::Mcp => std::env::current_dir()
            .map_err(Into::into)
            .and_then(|directory| mcp::protocol::serve(&table, &directory, environment))
            .map(|()| ExitCode::SUCCESS),
        Action::Export(export) => std::env::current_dir()
            .map_err(Into::into)
            .and_then(|directory| export::run(&directory, &export, legacy, environment))
            .and_then(|(mut record, folder)| {
                record["success"] = true.into();
                record["folder"] = json!(folder);
                let mut text = format!(
                    "Exported {} for {} to {} ({} bytes)",
                    record["game"].as_str().unwrap_or_default(),
                    export.target.name(),
                    folder.display(),
                    record["bytes"]
                );
                if let Some(advice) = record["advice"].as_str() {
                    text += "\n";
                    text += advice;
                }
                answer(stdout, &record, &text, json)
            }),
        Action::Module { name, args } => {
            std::env::current_dir()
                .map_err(Into::into)
                .and_then(
                    |directory| match table.find_cli(&name).map(|cli| &cli.run) {
                        Some(CliRun::Module(handler)) => {
                            let mut context = CliContext {
                                directory: &directory,
                                environment,
                                stdout,
                                stderr,
                                json,
                            };
                            Ok(handler(&mut context, &args))
                        }
                        _ => Err(format!("unknown command {name}").into()),
                    },
                )
        }
        Action::Game(mut game) => {
            environment.launch_options(&mut game);
            std::env::current_dir()
                .map_err(Into::into)
                .and_then(|directory| dispatch(&directory, &game, legacy, environment, stdout))
                .map(|()| ExitCode::SUCCESS)
        }
    };
    match result {
        Ok(code) => code,
        Err(error) => fail_to(error.as_ref(), json, stdout, stderr),
    }
}

/// Finish a new game, with its first picture where the engine arrives compiled. `chosen` is false
/// for somebody who named no template.
fn made(
    folder: &Path,
    template: &str,
    chosen: bool,
    environment: &ProcessEnvironment,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<ExitCode> {
    let mut made = json!({
        "success": true, "folder": folder, "template": template,
        "next": ["thrum check", "thrum run"],
    });
    if let Some(about) = template::about(template) {
        made["about"] = json!(about);
    }
    let shown = folder.display();
    let mut text = format!("{shown} is made. Play it with: cd {shown} && thrum run");
    let picture = project::first_picture(folder, environment).map_err(|why| {
        let folder = folder.display();
        format!("{folder} is made, and its first picture is not drawn yet: {why}\nThe next command in it tries again")
    })?;
    if let Some(picture) = picture {
        made["picture"] = json!(picture);
        text = format!(
            "{shown} is made, and {shown}/target/first.png shows it. Play it with: cd {shown} && thrum run"
        );
    } else {
        // A help for an editor, and nothing the game needs.
        let _unwritten = editor::describe_new(folder, environment);
    }
    if !chosen {
        // Whoever named no template may not know that there are others, or that this one is 2D.
        text = format!(
            "{text}\n\nIt starts from the {template} template. For another start, delete it and run: thrum new {shown} --template <name>\n{}",
            template::list()
        );
        made["templates"] = json!(template::NAMES);
    }
    answer(stdout, &made, &text, json)
}

/// Serve MCP JSON-RPC requests over caller-supplied streams using a supplied command table.
#[doc(hidden)]
pub fn serve_mcp_io(
    table: std::result::Result<CommandTable, CommandTableError>,
    directory: &Path,
    environment: &ProcessEnvironment,
    input: impl BufRead,
    output: impl Write,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let table = table?;
    mcp::protocol::serve_io(&table, directory, environment, input, output)
}

/// The SDK's features as `thrum export` resolves them for the game in `directory`, for each of `builds`: a
/// target (`mac`, `web`, `ios` or `server`) and Cargo options such as the `--features` that `thrum run`
/// adds. The checkout's tests resolve a game that names this checkout's SDK by path.
#[doc(hidden)]
pub fn export_features(
    directory: &Path,
    checkout: &Path,
    builds: &[(&str, &[String])],
) -> std::result::Result<Vec<Vec<String>>, String> {
    let metadata = metadata::matched(directory, Some(checkout)).map_err(|e| e.to_string())?;
    let game = metadata::package(&metadata, directory).map_err(|e| e.to_string())?;
    let assets = catalog::Assets::empty(directory);
    let compiler = rules::compiler(None, directory).map_err(|e| e.to_string())?;
    let path = prepared_path(&compiler, None);
    let cargo = rules::Cargo {
        directory,
        game,
        metadata: &metadata,
        assets: &assets,
        legacy: Some(checkout),
        structured_findings: false,
        agent: false,
        launch_jobs: None,
        web: false,
        compiler,
        path,
        engine: engine::Settings::default(),
    };
    let features = |&(target, extra): &(&str, &[String])| {
        let target = match target {
            "mac" => ExportTarget::Mac,
            "web" => ExportTarget::Web,
            "ios" => ExportTarget::Ios,
            "server" => ExportTarget::Server,
            other => return Err(format!("unknown export target {other}")),
        };
        let resolved =
            export::resolved_features(&cargo, target, extra).map_err(|e| e.to_string())?;
        resolved
            .into_iter()
            .find(|(package, _)| package.as_str() == source::SDK)
            .map(|(_, features)| features)
            .ok_or_else(|| "Cargo did not resolve the SDK".to_owned())
    };
    builds.iter().map(features).collect()
}

/// Test the installed tool's syntax without running a command.
#[doc(hidden)]
pub fn accepts_command(input: impl IntoIterator<Item = String>) -> bool {
    command_refusal(input).is_none()
}

/// Why the installed tool refuses a command line, read without running it. A `trace` line's
/// options are checked as `thrum trace` reads them.
#[doc(hidden)]
pub fn command_refusal(input: impl IntoIterator<Item = String>) -> Option<String> {
    let table = match CommandTable::default_table() {
        Ok(table) => table,
        Err(error) => return Some(error.to_string()),
    };
    match parse(&table, input, false) {
        Err(error) => Some(error),
        Ok(Action::Trace(options)) => mcp::trace::option_refusal(&options),
        Ok(_) => None,
    }
}

/// What the installed tool offers, for the book's guard: each command with its flags, the
/// global flags, the templates, the book's chapters and each `thrum mcp` tool with its schema.
#[doc(hidden)]
pub fn surface() -> Value {
    let table = CommandTable::default_table().expect("valid built-in command table");
    let commands: serde_json::Map<_, _> = table
        .cli_commands()
        .map(|(name, flags)| (name.to_owned(), json!(flags)))
        .collect();
    json!({
        "commands": commands,
        "global": ["--help", "--version"],
        "templates": template::NAMES,
        "chapters": book::chapters().collect::<Vec<_>>(),
        "mcp": table.mcp_tool_schemas(),
    })
}
