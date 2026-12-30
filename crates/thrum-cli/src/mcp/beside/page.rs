//! *Play beside* on the tools page's Review tab: a kept turn goes on under the rules as they are
//! now, beside itself.
//!
//! The page asks for the games and the steps, and reads what is there to show. A build may take
//! minutes, so the work has a thread of its own.

use std::path::Path;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::super::Session;
use crate::{ProcessEnvironment, Result, review};

pub(crate) fn play(game: &Path, environment: &ProcessEnvironment, turns: review::stage::Turns) {
    let mut session = Session::new(game, environment);
    // The game that the page belongs to keeps its files in the usual place.
    session.apart = Some("review");
    turns.run(|ask| {
        run(&mut session, ask)
            .and_then(|mut answer| {
                let png = answer["result"]
                    .as_object_mut()
                    .and_then(|picture| picture.remove("png"));
                let png = png.as_ref().and_then(Value::as_str).unwrap_or_default();
                Ok((STANDARD.decode(png)?, answer))
            })
            .and_then(|(png, answer)| match answer.get("error") {
                Some(error) => Err(super::said(error).into()),
                None => Ok((png, answer)),
            })
    });
}

fn run(session: &mut Session<'_>, ask: &Value) -> Result<Value> {
    if let Some(id) = ask["take"].as_str() {
        session.close_running();
        let (_, take) = review::takes::named_take(session.game, id)?;
        // What the turn was made to look at is what the two are compared by.
        let mut watch: Vec<Value> = Vec::new();
        for reading in &take.readings {
            if !watch.contains(&reading.query) && watch.len() < 4 {
                watch.push(reading.query.clone());
            }
        }
        let watch: Vec<_> = watch.iter().map(super::asked).collect();
        session.start(json!({"beside": {"take": id}, "watch": watch}))?;
    } else if ask["stop"] == true {
        session.close_running();
        return Ok(json!({}));
    } else if session.running.is_none() {
        return Err("choose *Play beside* on a turn first".into());
    } else if ask["again"] == true {
        let receipt = session.call_sides("reload", json!({}))?;
        if receipt.get("error").is_some() {
            return Ok(receipt);
        }
    }
    let ticks = ask["step"].as_u64().unwrap_or(0).min(60);
    session.call_sides("picture", json!({"step": ticks}))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::review::stage::Stage;

    #[test]
    fn the_page_hears_why_a_turn_cannot_be_played() {
        let scratch = thrum_test_support::Scratch::new("review-beside");
        let mut stage = Stage::default();
        let game = scratch.join("");
        let state = |stage: &Stage| -> Value {
            let (_, body) = stage.get("/review/beside").expect("its state");
            serde_json::from_slice(&body).expect("JSON")
        };
        assert_eq!(state(&stage)["working"], false);
        for (ask, says) in [
            (json!({"step": 1}), "on a turn first"),
            (json!({"take": "ab".repeat(32)}), "abab"),
        ] {
            stage.ask(ask, |turns| {
                let game = game.clone();
                std::thread::spawn(move || play(&game, &ProcessEnvironment::default(), turns))
            });
            let asked = Instant::now();
            while state(&stage)["working"] == true {
                assert!(asked.elapsed() < Duration::from_secs(5), "an answer");
                std::thread::sleep(Duration::from_millis(1));
            }
            let why = state(&stage)["answer"]["error"].to_string();
            assert!(why.contains(says), "{why}");
        }
        assert!(stage.get("/review/beside/picture/0").is_none());
        assert!(stage.get("/review/takes").is_none());
    }
}
