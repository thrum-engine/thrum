//! Only the MCP server lists and dispatches tools. A game session can be used without
//! constructing a command table, including the second side of a comparison.

use super::{Connection, Session, arguments, brief, experiment::moment::Moment};
use crate::{
    ProcessEnvironment, Result,
    command_entry::{McpContext, McpRun},
    command_table::CommandTable,
    refusal::{self, Refusal, nearest},
    source,
};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

const PROTOCOL: &str = "2025-11-25";
const MAX_REQUEST: usize = 256 * 1024;

pub(crate) fn serve(
    table: &CommandTable,
    game: &Path,
    environment: &ProcessEnvironment,
) -> Result<()> {
    serve_io(
        table,
        game,
        environment,
        io::stdin().lock(),
        io::stdout().lock(),
    )
}

pub(crate) fn serve_io(
    table: &CommandTable,
    game: &Path,
    environment: &ProcessEnvironment,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<()> {
    let mut server = Server {
        table,
        session: Session::new(game, environment),
    };
    loop {
        use io::Read as _;
        let mut data = Vec::new();
        if (&mut input)
            .take(MAX_REQUEST as u64)
            .read_until(b'\n', &mut data)?
            == 0
        {
            return Ok(());
        }
        if data.len() == MAX_REQUEST && !data.ends_with(b"\n") {
            loop {
                let part = input.fill_buf()?;
                if part.is_empty() {
                    break;
                }
                let newline = part.iter().position(|byte| *byte == b'\n');
                let length = newline.map_or(part.len(), |position| position + 1);
                input.consume(length);
                if newline.is_some() {
                    break;
                }
            }
        }
        let response = match serde_json::from_slice::<Value>(&data) {
            Ok(request) => server.dispatch(&request),
            Err(_) => Some(rpc_error(&Value::Null, -32700, "Invalid JSON")),
        };
        if let Some(response) = response {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
}

fn rpc_error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

pub(super) fn tool_result(name: &str, mut result: Value) -> Value {
    let failed = result.get("error").is_some() || result["success"] == false;
    if failed {
        result = refusal::shaped(result);
        brief::refusal(name, &mut result);
    } else {
        brief::answer(name, &mut result);
    }
    let png = match name {
        "picture" => result.get_mut("result"),
        "screen" => result.get_mut("picture"),
        "experiment" if failed => result.pointer_mut("/running/frame"),
        _ => None,
    }
    .and_then(Value::as_object_mut)
    .and_then(|picture| picture.remove("png"));
    let mut pictures = Vec::new();
    pictures.extend(png);
    if matches!(name, "experiment" | "inspect" | "listen")
        && !failed
        && let Some(Value::Array(images)) =
            result.as_object_mut().and_then(|row| row.remove("images"))
    {
        pictures.extend(images);
    }
    if name == "trace_input"
        && !failed
        && let Some(pixels) = result.pointer_mut("/result/screen/pixels")
    {
        for side in ["before", "after"] {
            pictures.extend(
                pixels[side]
                    .as_object_mut()
                    .and_then(|image| image.remove("png")),
            );
        }
    }
    let mut content = vec![json!({"type": "text", "text": result.to_string()})];
    for png in pictures {
        content.push(json!({"type": "image", "mimeType": "image/png", "data": png}));
    }
    json!({"isError": failed, "structuredContent": result, "content": content})
}

struct Server<'a> {
    table: &'a CommandTable,
    session: Session<'a>,
}

impl Server<'_> {
    fn dispatch(&mut self, message: &Value) -> Option<Value> {
        let id = &message["id"];
        let method = message["method"].as_str();
        if message["jsonrpc"] != "2.0" || method.is_none() {
            return Some(rpc_error(id, -32600, "Invalid request"));
        }
        message.get("id")?;
        let params = &message["params"];
        let result = match method? {
            "initialize" => {
                let version = params["protocolVersion"].as_str().unwrap_or(PROTOCOL);
                let version = match version {
                    "2025-03-26" | "2025-06-18" | PROTOCOL => version,
                    _ => PROTOCOL,
                };
                json!({"protocolVersion": version, "serverInfo": {"name": "thrum", "version": source::VERSION},
                       "capabilities": {"tools": {}}})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": self.table.listed_tools()}),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                // An answer that came through `more` is the answer of the tool it called.
                let through =
                    (name == "more").then(|| arguments["tool"].as_str().map(str::to_owned));
                let through = through.flatten();
                let result = self.guarded_call(name, arguments);
                tool_result(through.as_deref().unwrap_or(name), result)
            }
            _ => return Some(rpc_error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    /// Run a tool and answer with its result or its refusal. A fault inside the tool is a refusal
    /// too: the session and the game in it are worth more than one answer.
    fn guarded_call(&mut self, name: &str, arguments: Value) -> Value {
        let call = std::panic::AssertUnwindSafe(|| {
            self.checked_call(name, arguments)
                .unwrap_or_else(|error| refusal::document(error.as_ref()))
        });
        std::panic::catch_unwind(call).unwrap_or_else(|fault| {
            let why = fault
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| fault.downcast_ref::<&str>().copied())
                .unwrap_or("no message");
            let running = if self.session.running.is_some() {
                "The session and its game go on: `status` shows where it stands"
            } else {
                "The session goes on"
            };
            let told = format!(
                "`{name}` failed inside the tool: {why}. {running}. This is a fault in thrum, not in your game: the same call will fail again, so use other arguments or another tool, and report it with this message"
            );
            refusal::document(&Refusal::new("tool-fault", told).with("tool", name))
        })
    }

    /// Run a tool whose arguments fit its schema. Everything else is refused here, at once.
    fn checked_call(&mut self, name: &str, mut arguments: Value) -> Result<Value> {
        let Some(tool) = self.table.find_mcp(name) else {
            let known: Vec<_> = self
                .table
                .entries()
                .iter()
                .filter(|entry| entry.mcp.is_some())
                .map(|entry| entry.name)
                .collect();
            let near = nearest(name, known.iter().copied(), 3);
            let (told, near) = if near.is_empty() {
                ("The tools are", known)
            } else {
                ("The nearest are", near)
            };
            return Err(Refusal::new(
                "unknown-tool",
                format!("there is no tool `{name}`. {told} {}", near.join(", ")),
            )
            .with("nearest", near)
            .into());
        };
        if arguments.is_null() {
            arguments = json!({});
        }
        if name == "more"
            && let Some(inner) = arguments["arguments"].as_str()
            && let Ok(inner @ Value::Object(_)) = serde_json::from_str(inner)
        {
            // Some clients write an object of any shape as text.
            arguments["arguments"] = inner;
        }
        arguments::settle(&tool.input_schema, &mut arguments);
        arguments::check(name, tool, &arguments)?;
        let game = matches!(
            self.session.running,
            Some(Connection::Owned(_) | Connection::Attached { .. })
        );
        if game && name == "takes" && arguments["operation"] == "keep" {
            // The game that this session has, and not the one a person plays in the same folder.
            return self.session.keep_moment(&Moment::of(&arguments));
        }
        if name == "more" {
            let name = arguments["tool"].take();
            let name = name.as_str().unwrap_or_default();
            if arguments["arguments"].is_object() {
                return self.checked_call(name, arguments["arguments"].take());
            }
            let about = crate::describe::document(self.table, Some("tools"), Some(name))?;
            return Ok(about["tools"][0].clone());
        }
        match tool.run {
            McpRun::Builtin => match name {
                "docs" => self.docs(&arguments),
                "describe" => Ok(crate::describe::document(
                    self.table,
                    arguments["section"].as_str(),
                    arguments["name"].as_str(),
                )?),
                _ => self.session.call_sides(name, arguments),
            },
            McpRun::Module(handler) => {
                let context = McpContext {
                    directory: self.session.game,
                    environment: self.session.environment,
                };
                handler(&context, &arguments)
            }
        }
    }

    /// Look something up in the book that this tool was built with.
    fn docs(&self, input: &Value) -> Result<Value> {
        if let Some(words) = input["search"].as_str() {
            return Ok(crate::search_document(
                words,
                &crate::book::search::search(self.table, words),
            ));
        }
        let full = input["full"] == true;
        let name = input["name"].as_str();
        let found = crate::book::lookup::find(self.table, name, full && name.is_some())?;
        Ok(crate::found_document(&found))
    }
}
