//! Dispatch one request to a single live session. Selection and startup of two versions
//! happen before this point.

use super::{Connection, POLL, Session};
use crate::{Result, refusal::Refusal};
use serde_json::{Value, json};
use std::{
    thread,
    time::{Duration, Instant},
};

pub(super) fn one(session: &mut Session<'_>, name: &str, input: Value) -> Result<Value> {
    let automatic = session.auto_reload
        && (matches!(name, "picture" | "screen") || name == "time" && input["operation"] == "step");
    if name == "reload" || automatic {
        if let Some(Connection::Scene(_)) = &session.running {
            return Err(Refusal::new(
                "reload-unavailable",
                "a scene shows a saved shader, material or asset in its next picture. After a change to its Rust, stop it and start it again",
            )
            .into());
        }
        let Some(Connection::Owned(game)) = &mut session.running else {
            return Ok(
                json!({"error":"reload needs a solo game started by this server","error_code":"reload-unavailable"}),
            );
        };
        let mut receipt = game.reload();
        receipt["session"] = session.generation.into();
        if name == "reload" || receipt.get("error").is_some() {
            return Ok(receipt);
        }
    }
    match name {
        "frame_costs" => return session.frame_costs(&input),
        "picture"
            if input.get("costs").is_some_and(|v| v != false)
                || input.get("step").is_some_and(|v| v != 0)
                || input.get("gpu").is_some()
                || input["small"] == true =>
        {
            return session.picture(&input);
        }
        "screen" => return session.screen(input),
        "experiment" => return Ok(session.experiment(&input)),
        "trace_input" => return Ok(session.query_trace(&input)),
        "stop" => {
            let stopped = session.close_running();
            session.events.clear();
            return Ok(json!({"stopped": stopped}));
        }
        "check" => return Ok(session.check(input["cook"] == true)),
        "scenes" => return session.scenes(),
        "settings" if input["operation"] == "set" => return session.set_setting(input),
        "settings" => return session.settings(input),
        "catalog" => return session.catalog(&input),
        "listen" => return session.listen(&input),
        "inspect" => {
            if let Some(ask) = crate::inspect::pose::Ask::told(&input)? {
                return crate::inspect::mcp_pose(session.game, &input, &ask);
            }
            if input["picture"] != true {
                return Ok(crate::inspect::run_mcp(session.game, &input));
            }
            let here = crate::view::Here {
                directory: session.game,
                environment: session.environment,
                json: true,
            };
            let file = input["path"].as_str().ok_or_else(|| {
                Refusal::new("invalid-argument", "a picture needs the path of a model")
            })?;
            return crate::view::document(here, file);
        }
        "log" => return session.log(&input),
        "events" => {
            let until = Instant::now()
                + Duration::from_millis(input["wait_ms"].as_u64().unwrap_or_default().min(3000));
            loop {
                for mut event in session.poll(&[])? {
                    event["session"] = session.generation.into();
                    session.remember(event);
                }
                if !session.events.is_empty() || Instant::now() >= until {
                    return Ok(json!({"events": std::mem::take(&mut session.events)}));
                }
                thread::sleep(POLL);
            }
        }
        _ => {}
    }
    let action = input["operation"].as_str().unwrap_or_default();
    let request = match (name, action) {
        (
            "status" | "entities" | "entity" | "minds" | "figure" | "resource" | "input"
            | "picture" | "watch_entity" | "pixel",
            _,
        ) => name,
        ("time", "pause") => "pause",
        ("time", "resume") => "resume",
        ("time", "step") => "step",
        ("time", "mark") => "mark",
        ("time", "rewind") => "rewind",
        ("time", "go") => "go",
        ("time", "take_over") => "take_over",
        ("profile", "start") => "watch_profile",
        ("profile", "stop") | ("unsubscribe", _) => "stop",
        ("edit", "component") => "set_component",
        ("edit", "resource") => "set_resource",
        ("edit", "spawn") => "spawn",
        ("edit", "despawn") => "despawn",
        ("changes", "list" | "") => "changes",
        ("changes", "undo") => "undo_change",
        ("changes", "keep") => "keep_change",
        ("network", "get" | "") => "network",
        ("network", "set") => "set_network",
        _ => return Err(format!("unknown operation for {name}").into()),
    };
    session.wire(request, input)
}
