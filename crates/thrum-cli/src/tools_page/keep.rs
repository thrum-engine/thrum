//! Keep what the person just played. The key in the game and the button on the page ask for the same
//! thing, and each is answered on a thread of its own, since the game goes on being played.

use std::{
    io::{self, Write as _},
    net::TcpStream,
    path::{Path, PathBuf},
    thread,
};

use serde_json::Value;

use super::http::reply;
use crate::fs::Run as _;
use crate::{
    Result,
    process::{Browser, Recent},
    refusal,
    review::stage::Turns,
};

/// The game that is played, and where its tools answer.
pub(super) struct Keeper {
    game: PathBuf,
    address: String,
    browser: Browser,
}

impl Keeper {
    pub(super) fn new(game: &Path, address: &str, browser: &Browser) -> Self {
        Self {
            game: game.to_owned(),
            address: address.to_owned(),
            browser: browser.clone(),
        }
    }

    /// The person pressed the key in the game. Its marker goes on their clipboard, ready to paste.
    pub(super) fn by_key(&self) {
        let keeper = Self::new(&self.game, &self.address, &self.browser);
        let work = move || {
            let person = !keeper.browser.unattended;
            let told = match keeper.keep(None, person) {
                Ok(kept) => format!(
                    "{}. Paste this to your agent{}:\n{}",
                    kept["says"].as_str().unwrap_or_default(),
                    if kept["on_clipboard"] == true {
                        ", or paste what is on your clipboard"
                    } else {
                        ""
                    },
                    kept["marker"].as_str().unwrap_or_default(),
                ),
                Err(why) => format!("nothing was kept: {why}"),
            };
            let _told = writeln!(io::stderr().lock(), "{told}");
        };
        drop(
            thread::Builder::new()
                .name("keep a moment".into())
                .spawn(work),
        );
    }

    /// The person pressed the button on the page, which waits for the marker on `socket`.
    pub(super) fn for_the_page(&self, mut socket: TcpStream, asked: &Value) {
        let keeper = Self::new(&self.game, &self.address, &self.browser);
        let seconds = asked["seconds"].as_u64();
        let work = move || {
            let answer = keeper
                .keep(seconds, false)
                .unwrap_or_else(|why| refusal::document(why.as_ref()));
            let body = answer.to_string();
            let _sent = reply(&mut socket, "200 OK", "application/json", &body);
        };
        drop(
            thread::Builder::new()
                .name("keep a moment".into())
                .spawn(work),
        );
    }

    pub(super) fn play(&self, turns: Turns) -> thread::JoinHandle<()> {
        let game = self.game.clone();
        let browser = self.browser.for_agent();
        thread::spawn(move || {
            let (review, environment) = browser.review();
            (review.play)(&game, &environment, turns);
        })
    }

    fn keep(&self, seconds: Option<u64>, copy: bool) -> Result<Value> {
        let (review, environment) = self.browser.review();
        (review.keep)(
            &self.game,
            &environment,
            &Recent {
                seconds,
                address: &self.address,
                clipboard: copy.then_some(clip),
            },
        )
    }

    pub(super) fn game(&self) -> &Path {
        &self.game
    }
}

/// Put a line on the clipboard. False where there is no way to.
fn clip(line: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let mut clip = std::process::Command::new("/usr/bin/pbcopy");
    let Ok(mut clip) = clip.stdin(std::process::Stdio::piped()).start() else {
        return false;
    };
    let wrote = clip
        .stdin
        .take()
        .is_some_and(|mut to| to.write_all(line.as_bytes()).is_ok());
    clip.wait().is_ok_and(|ended| ended.success()) && wrote
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProcessEnvironment, process::Review, review::stage::Stage};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn the_review_page_keeps_its_game_and_build_inputs_across_nested_sessions() -> Result<()> {
        let review = Review {
            play: |game, environment, turns| {
                let mut tick = 0;
                turns.run(|ask| {
                    tick += ask["step"].as_u64().ok_or("missing ticks")?;
                    let answer =
                        json!({"game":game, "debug":environment.web_debug_names, "tick":tick});
                    Ok((Vec::new(), answer))
                });
            },
            keep: |game, environment, recent| {
                Ok(json!({
                    "game": game, "debug": environment.web_debug_names, "address": recent.address,
                    "seconds": recent.seconds, "copy": recent.clipboard.is_some(),
                }))
            },
        };
        let environment =
            ProcessEnvironment::selected([("THRUM_WEB_DEBUG_NAMES".into(), "1".into())], review);
        let game = Path::new("one-game");
        let keeper = Keeper::new(game, "here", &environment.browser.for_agent());
        assert_eq!(
            keeper.keep(Some(7), false)?,
            json!({"game":game, "debug":true, "address":"here", "seconds":7, "copy":false})
        );
        let mut stage = Stage::default();
        for ticks in [2, 3] {
            stage.ask(json!({"step":ticks}), |turns| keeper.play(turns));
        }
        let start = Instant::now();
        loop {
            let (_, body) = stage.get("/review/beside").expect("paired turn state");
            let state: Value = serde_json::from_slice(&body)?;
            if state["working"] == false {
                assert_eq!(
                    state["answer"],
                    json!({"game":game, "debug":true, "tick":5})
                );
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "the worker answered"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let private = Keeper::new(game, "replay", &environment.browser.private());
        assert_eq!(
            private.keep(None, false)?,
            json!({"game":game, "debug":false, "address":"replay", "seconds":null, "copy":false})
        );
        let person = Keeper::new(game, "person", &environment.browser);
        assert_eq!(person.keep(None, true)?["copy"], true);
        Ok(())
    }
}
