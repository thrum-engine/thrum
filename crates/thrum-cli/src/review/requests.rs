//! Requests sent to a replaying game and the replies in request order.

use crate::{Result, launch};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
const REPLAY_DEADLINE: Duration = Duration::from_secs(30);

pub(super) fn send_and_wait(
    game: &mut launch::AgentGame,
    serial: &mut u64,
    request: Value,
) -> Result<Value> {
    Ok(send_all(game, serial, vec![request])?.remove(0))
}

/// Send requests in one trip and wait for a reply to each, in order.
pub(super) fn send_all(
    game: &mut launch::AgentGame,
    serial: &mut u64,
    mut requests: Vec<Value>,
) -> Result<Vec<Value>> {
    let first = *serial + 1;
    for request in &mut requests {
        *serial += 1;
        request["id"] = (*serial).into();
    }
    let mut replies: Vec<Option<Value>> = vec![None; requests.len()];
    let mut start = Instant::now();
    loop {
        if let Some(status) = game.exited()? {
            return Err(format!("replay game exited early: {status}").into());
        }
        let events = game
            .tools
            .bridge
            .poll(&json!({"client": "mcp", "requests": requests}))
            .ok_or_else(|| "cannot open dev link client for replay".to_owned())?;
        requests.clear();
        for message in events {
            let at = message["id"]
                .as_u64()
                .and_then(|id| usize::try_from(id.checked_sub(first)?).ok());
            let Some(reply) = at.and_then(|at| replies.get_mut(at)) else {
                continue;
            };
            if message["progress"]["tick"].is_u64() {
                start = Instant::now();
            } else if message.get("event").is_none() {
                *reply = Some(message);
            }
        }
        if replies.iter().all(Option::is_some) {
            return Ok(replies.into_iter().flatten().collect());
        }
        if start.elapsed() >= REPLAY_DEADLINE {
            return Err("timed out waiting for replay response from SDK".into());
        }
        game.tools
            .bridge
            .wait_for_reply("mcp", REPLAY_DEADLINE.saturating_sub(start.elapsed()));
    }
}
