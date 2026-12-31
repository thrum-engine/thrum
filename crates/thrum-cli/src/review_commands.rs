//! `PLAY-REVIEW` entries contributed to the tool's command table.

use std::process::ExitCode;

use serde_json::{Map, Value, json};
use thrum_review::{MarkerPoint, TakeId};

use crate::{
    Result,
    command_entry::{CliContext, CliEntry, CommandEntry, FORMAT, Flag, McpContext, McpEntry, Need},
    mcp::{
        arguments,
        experiment::{
            moment::{self, Moment},
            motion,
        },
        schemas::{actions, choice, flag, reads, text, whole},
    },
};

use crate::review::{
    replay, sent,
    takes::{
        compare_takes, fraction, frame_index, list_takes, mark, open_take, point, resolve, select,
    },
};

const FLAGS: &[Flag] = &[
    Flag::taking(
        "--label",
        "<name>",
        "List takes with this label, or name a new take",
    ),
    Flag::taking("--open", "<id|label>", "Read one take"),
    Flag::taking(
        "--replay",
        "<id|label>",
        "Play a take again and check that it matches",
    ),
    Flag::taking(
        "--mark",
        "<id|label>",
        "Write a marker that names one frame",
    ),
    Flag::taking(
        "--frame",
        "<index>",
        "With --mark or --restore, which frame, from 0",
    ),
    Flag::taking(
        "--point",
        "<x>,<y>",
        "With --mark, a point as shares of the picture",
    ),
    Flag::taking(
        "--resolve",
        "<marker>",
        "Find the frame that a marker names",
    ),
    Flag::taking(
        "--record",
        "fixed|realtime",
        "Record a new take from a fresh game",
    ),
    Flag::taking("--ticks", "<1-120>", "With --record fixed, how many ticks"),
    Flag::taking(
        "--frames",
        "<1-600>",
        "With --record realtime, how many frames",
    ),
    Flag::taking(
        "--duration-ms",
        "<1-10000>",
        "With --record realtime, how long",
    ),
    Flag::taking(
        "--rate",
        "<1-240>",
        "With --record realtime, frames a second (default 60)",
    ),
    Flag::taking(
        "--set",
        "<key>=<value>",
        "With --record, a setting to use. Repeatable",
    ),
    Flag::taking(
        "--action",
        "<json>",
        "With --record, one input to play. Repeatable",
    ),
    Flag::taking(
        "--read",
        "<json>",
        "A resource or entity to read beside the frames. Repeatable",
    ),
    Flag::new("--pin", "Keep the new take when the store is full"),
    Flag::new(
        "--keep",
        "Keep what was just played in the open game, and print its marker",
    ),
    Flag::taking(
        "--seconds",
        "<1-300>",
        "With --keep, how much of it (default 30)",
    ),
    Flag::taking(
        "--pack",
        "<marker>",
        "Write one small file that plays up to a marked moment",
    ),
    Flag::taking("--out", "<file>", "With --pack, the file to write"),
    Flag::taking(
        "--unpack",
        "<file>",
        "Add a play that somebody sent to this project's takes",
    ),
    Flag::taking("--compare", "<id|label>", "Compare this take with another"),
    Flag::taking("--with", "<id|label>", "With --compare, the other take"),
    Flag::taking(
        "--offset",
        "<ticks>",
        "With --compare, ticks from the start",
    ),
    Flag::taking(
        "--fraction",
        "<0-1>",
        "With --compare, how far to the next tick",
    ),
    Flag::taking(
        "--restore",
        "<marker|id|label>",
        "Bring a frame back as a paused live world",
    ),
    Flag::taking(
        "--target",
        "offscreen|chrome-webgpu|attach",
        "Where to run it",
    ),
    FORMAT,
];

const OPERATIONS: &[&str] = &[
    "list", "open", "replay", "record", "compare", "mark", "resolve", "restore", "keep", "pack",
    "unpack",
];

/// What the `takes` tool takes, one shape for all its operations.
fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "operation": choice("Default list. open reads one, replay checks it. record makes one in a fresh game. mark names a frame, resolve reads a marker, restore replays to it. keep takes what was just played. pack writes a file to send, unpack reads one.", OPERATIONS),
            "take": text("A take's ID or label."),
            "label": text("A take's label, or the new take's."),
            "target": choice("Default offscreen. attach records a paused `thrum run`, fixed mode only.",
                &["offscreen", "chrome-webgpu", "attach"]),
            "frame": whole("With mark or restore, the frame's index.", 0, None),
            "point": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2,
                "description": "With mark, [x, y] as shares of the picture."},
            "marker": text("The marker to resolve, restore or pack."),
            "mode": choice("fixed pictures every tick, for ticks. realtime films the clock, for frames or duration_ms.",
                &["fixed", "realtime"]),
            "ticks": whole("With fixed, how many ticks.", 1, Some(motion::MOST_TICKS)),
            "frames": whole("With realtime, how many frames.", 1, Some(motion::MOST_FRAMES.into())),
            "duration_ms": whole("With realtime, how long.", 1, Some(motion::MOST_MS.into())),
            "rate": whole("With realtime offscreen, frames a second. Default 60.", 1, Some(motion::MOST_RATE.into())),
            "settings": {"type": "object", "additionalProperties": true,
                "description": "With record, settings by key."},
            "actions": actions("With record, input to play."),
            "read": reads("With record or restore, what to read."),
            "seconds": whole("With keep. Default 30.", 1, Some(moment::MOST_SECONDS)),
            "file": text("For pack or unpack."),
            "pin": flag("With record or keep, never drop it."),
            "with": text("With compare, the other take."),
            "offset": whole("With compare, ticks from each take's start.", 0, None),
            "fraction": {"type": "number", "minimum": 0, "maximum": 1,
                "description": "With compare, how far to the next tick. Default 1."}
        },
        "additionalProperties": false
    })
}

const NEEDS: &[Need] = &[
    Need {
        field: "operation",
        value: "record",
        needs: &["mode"],
    },
    Need {
        field: "operation",
        value: "compare",
        needs: &["with", "offset"],
    },
    Need {
        field: "operation",
        value: "resolve",
        needs: &["marker"],
    },
    Need {
        field: "operation",
        value: "pack",
        needs: &["marker"],
    },
    Need {
        field: "operation",
        value: "unpack",
        needs: &["file"],
    },
    Need {
        field: "mode",
        value: "fixed",
        needs: &["ticks"],
    },
];

pub(crate) fn entries() -> Vec<CommandEntry> {
    vec![CommandEntry::both(
        "takes",
        CliEntry::new(
            "Keep, compare, replay and mark recorded turns of this game.",
            FLAGS,
            &[
                "thrum takes [--label <name>|--open <id|label>|--replay <id|label>] [--target offscreen|chrome-webgpu] [--message-format text|json]",
                "thrum takes --mark <id|label> [--frame <index>] [--point <x>,<y>] | --resolve <marker>",
                "thrum takes --record fixed --ticks <1-120> | --record realtime [--frames <1-600>] [--duration-ms <1-10000>] [--rate <1-240>]",
                "    [--set <key>=<value>]... [--action <json>]... [--read <json>]... [--label <name>] [--pin] [--target offscreen|chrome-webgpu|attach]",
                "thrum takes --keep [--seconds <1-300>] [--label <name>] [--pin]",
                "thrum takes --pack <marker> [--out <file>] | --unpack <file>",
                "thrum takes --compare <id|label> --with <id|label> --offset <ticks> [--fraction <0-1>]",
                "thrum takes --restore <marker|id|label> [--frame <index>] [--read <json>]... [--target offscreen|chrome-webgpu]",
            ],
            run_cli,
        ),
        tool(),
    )]
}

fn tool() -> McpEntry {
    McpEntry::new(
        "Recorded turns of this project, to compare, mark or restore, and play to keep or send.",
        schema(),
        run_mcp,
    )
    .with_needs(NEEDS)
    .seldom()
}

fn run_mcp(context: &McpContext<'_>, arguments: &Value) -> Result<Value> {
    // The store would otherwise be made in whatever folder this is.
    crate::metadata::game_folder(context.directory)?;
    let operation = arguments["operation"].as_str().unwrap_or("list");
    match operation {
        "list" => list_takes(context.directory, arguments["label"].as_str()),
        "open" => open_take(
            context.directory,
            arguments["take"].as_str(),
            arguments["label"].as_str(),
        ),
        "replay" => {
            let target = arguments["target"].as_str().unwrap_or("offscreen");
            replay::replay_take(
                context.directory,
                context.environment,
                arguments["take"].as_str(),
                arguments["label"].as_str(),
                target,
            )
        }
        "mark" => {
            let frame = match &arguments["frame"] {
                Value::Null => None,
                given => Some(frame_index(&given.to_string())?),
            };
            let point = match &arguments["point"] {
                Value::Null => None,
                given => Some(point(given)?),
            };
            mark(
                context.directory,
                arguments["take"].as_str(),
                arguments["label"].as_str(),
                frame,
                point,
            )
        }
        "resolve" => resolve(
            context.directory,
            arguments["marker"]
                .as_str()
                .ok_or("supply the pasted `marker`")?,
        ),
        "keep" => moment::keep_from(
            context.directory,
            context.environment,
            None,
            &Moment::of(arguments),
            |_| false,
        ),
        "pack" => sent::pack(
            context.directory,
            arguments["marker"]
                .as_str()
                .ok_or("supply the pasted `marker`")?,
            arguments["file"].as_str(),
        ),
        "unpack" => sent::unpack(
            context.directory,
            arguments["file"].as_str().ok_or("supply the `file`")?,
        ),
        "record" => motion::record(context.directory, context.environment, arguments),
        "compare" => compare_takes(
            context.directory,
            arguments["take"]
                .as_str()
                .or(arguments["label"].as_str())
                .ok_or("supply `take`, an identity or a label")?,
            arguments["with"]
                .as_str()
                .ok_or("supply `with`, the other take's identity or label")?,
            arguments["offset"]
                .as_u64()
                .ok_or("supply `offset`, in ticks from the turn's start")?,
            fraction(&arguments["fraction"])?,
        ),
        "restore" => {
            let selected = select(
                context.directory,
                arguments["marker"]
                    .as_str()
                    .or(arguments["take"].as_str())
                    .or(arguments["label"].as_str())
                    .ok_or("supply the pasted `marker`, or a `take` and its `frame`")?,
                match &arguments["frame"] {
                    Value::Null => None,
                    given => Some(frame_index(&given.to_string())?),
                },
            )?;
            replay::restore(
                context.directory,
                context.environment,
                &selected,
                arguments["target"].as_str().unwrap_or("offscreen"),
                &motion::reads(&arguments["read"])?,
            )
        }
        other => Err(format!(
            "unknown takes operation `{other}`; choose list, open, record, compare, replay, mark, resolve, restore, keep, pack or unpack"
        ).into()),
    }
}

/// What the flags ask for, gathered as the MCP tool's arguments so that both go through one
/// reader.
#[derive(Default)]
struct Asked {
    arguments: Map<String, Value>,
    /// A flag that only a recording, comparison or restore reads.
    motion: Option<String>,
}

impl Asked {
    fn put(&mut self, name: &str, value: impl Into<Value>) {
        self.arguments.insert(name.to_owned(), value.into());
    }

    fn push(&mut self, name: &str, item: Value) {
        let list = self.arguments.entry(name).or_insert_with(|| json!([]));
        list.as_array_mut().expect("a list").push(item);
    }

    fn operation(&self) -> &str {
        self.arguments
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("list")
    }

    fn operate(&mut self, name: &str) -> Result<()> {
        if self.arguments.contains_key("operation") {
            return Err(format!("--{} and --{name} are two commands", self.operation()).into());
        }
        self.put("operation", name);
        Ok(())
    }

    /// Start an operation on one take, named by its identity or its label.
    fn on_take(&mut self, name: &str, selector: &str) -> Result<()> {
        self.operate(name)?;
        let by = if TakeId::from_hex(selector).is_some() {
            "take"
        } else {
            "label"
        };
        self.put(by, selector);
        Ok(())
    }

    fn read(args: &[String]) -> Result<Self> {
        let mut asked = Self::default();
        let mut args = args.iter();
        let mut label = None;
        let (mut pins, mut out) = (false, false);
        while let Some(flag) = args.next() {
            let flag = flag.as_str();
            if flag == "--pin" {
                asked.put("pin", true);
                pins = true;
                continue;
            }
            if flag == "--keep" {
                asked.operate("keep")?;
                continue;
            }
            // The tool reads the format itself, so here it is only a value to step over.
            if let Some(format) = flag.strip_prefix("--message-format=") {
                known_format(format)?;
                continue;
            }
            if !FLAGS.iter().any(|known| known.name == flag) {
                return Err(format!("unexpected argument `{flag}`").into());
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?;
            match flag {
                "--message-format" => known_format(value)?,
                "--label" => label = Some(value.as_str()),
                "--open" => asked.on_take("open", value)?,
                "--replay" => asked.on_take("replay", value)?,
                "--mark" => asked.on_take("mark", value)?,
                "--target" => asked.put("target", value.as_str()),
                "--frame" => asked.put("frame", frame_index(value)?),
                "--point" => asked.put("point", json!(value.parse::<MarkerPoint>()?.share())),
                "--resolve" | "--restore" => {
                    asked.operate(&flag[2..])?;
                    asked.put("marker", value.as_str());
                }
                "--pack" => {
                    asked.operate("pack")?;
                    asked.put("marker", value.as_str());
                }
                "--unpack" => {
                    asked.operate("unpack")?;
                    asked.put("file", value.as_str());
                }
                "--out" => {
                    out = true;
                    asked.put("file", value.as_str());
                }
                "--record" => {
                    asked.operate("record")?;
                    asked.put("mode", value.as_str());
                }
                "--compare" => {
                    asked.operate("compare")?;
                    asked.put("take", value.as_str());
                }
                "--seconds" => asked.motion_flag(flag, value)?,
                _ => {
                    asked.motion_flag(flag, value)?;
                    asked.motion = Some(flag.to_owned());
                }
            }
        }
        if let Some(label) = label {
            if !matches!(asked.operation(), "list" | "record" | "keep") {
                return Err(
                    "--label goes with --record or --keep, or lists the takes that have it".into(),
                );
            }
            asked.put("label", label);
        }
        if pins && !matches!(asked.operation(), "record" | "keep") {
            return Err("--pin goes with --record or --keep".into());
        }
        if out && asked.operation() != "pack" {
            return Err("--out goes with --pack".into());
        }
        asked.placed()?;
        Ok(asked)
    }

    /// The flags of `--record`, `--compare` and `--restore`.
    fn motion_flag(&mut self, flag: &str, value: &str) -> Result<()> {
        let parsed = || serde_json::from_str::<Value>(value).map_err(|e| format!("{flag}: {e}"));
        match flag {
            "--with" => self.put("with", value),
            "--fraction" => self.put("fraction", parsed()?),
            "--action" => self.push("actions", parsed()?),
            "--read" => self.push("read", parsed()?),
            "--set" => {
                let (key, value) = value
                    .split_once('=')
                    .ok_or("--set is written <key>=<value>")?;
                // A bare word is text, so a choice needs no quotes.
                let value = serde_json::from_str(value).unwrap_or_else(|_| value.to_owned().into());
                let settings = self
                    .arguments
                    .entry("settings")
                    .or_insert_with(|| json!({}));
                settings[key] = value;
            }
            number => {
                let count: u64 = value
                    .parse()
                    .map_err(|_| format!("{number} needs a whole number"))?;
                self.put(&number[2..].replace('-', "_"), count);
            }
        }
        Ok(())
    }

    /// Refuse a flag that the operation would leave unread.
    fn placed(&self) -> Result<()> {
        let operation = self.operation();
        if self.arguments.contains_key("point") && operation != "mark" {
            return Err("--point goes with --mark".into());
        }
        if self.arguments.contains_key("frame") && !matches!(operation, "mark" | "restore") {
            return Err("--frame goes with --mark or --restore".into());
        }
        if self.arguments.contains_key("seconds") && operation != "keep" {
            return Err("--seconds goes with --keep".into());
        }
        match &self.motion {
            Some(flag) if !matches!(operation, "record" | "compare" | "restore") => {
                Err(format!("{flag} goes with --record, --compare or --restore").into())
            }
            _ => Ok(()),
        }
    }
}

fn run_cli(context: &mut CliContext<'_>, args: &[String]) -> ExitCode {
    let asked = match Asked::read(args) {
        Ok(asked) => asked,
        Err(error) => return context.misread(&error.to_string()),
    };
    let mark = matches!(asked.operation(), "mark" | "keep");
    let told = asked.operation() == "unpack";
    let asked = Value::Object(asked.arguments);
    if let Err(refusal) = arguments::check("takes", &tool(), &asked) {
        return context.refuse(&refusal.misread());
    }
    let place = McpContext {
        directory: context.directory,
        environment: context.environment,
    };
    match run_mcp(&place, &asked) {
        Ok(value) => {
            let text = if let Some(takes) = value["takes"].as_array() {
                takes.iter().map(listed).collect()
            } else if let Some(file) = value["file"].as_str() {
                format!("{file}\n{}", value["says"].as_str().unwrap_or_default())
            } else if let (true, Some(says)) = (told, value["says"].as_str()) {
                format!("{says}\n{}", value["marker"].as_str().unwrap_or_default())
            } else if mark {
                // The line on its own, ready to copy or pipe.
                value["marker"].as_str().unwrap_or_default().to_owned()
            } else {
                value.to_string()
            };
            context.answer(&value, &text)
        }
        Err(error) => context.refuse(error.as_ref()),
    }
}

/// A take's line in the list.
fn listed(take: &Value) -> String {
    let id = take["id"].as_str().unwrap_or_default();
    let pin = if take["pinned"] == true {
        "pinned"
    } else {
        "unpinned"
    };
    let label = take["label"].as_str().unwrap_or("-");
    let mode = take["mode"].as_str().unwrap_or_default();
    format!("{id}  {pin}  {mode}  {label}\n")
}

fn known_format(format: &str) -> Result<()> {
    if matches!(format, "text" | "json") {
        Ok(())
    } else {
        Err(format!("unsupported message format `{format}`. Use text or json").into())
    }
}
