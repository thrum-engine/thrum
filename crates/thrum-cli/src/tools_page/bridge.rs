//! One broker per running game. Clients, the watcher and the game can wait
//! on a reply or publication without blocking a second connection.

use super::{broker::Broker, changes};
use crate::Result;
use serde_json::{Value, json};
use std::{
    io::{self, Write as _},
    sync::{Arc, Condvar, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use thrum_link::pulse::Busy;

/// The longest wait for a page whose rule hangs. It stops the rule after five seconds.
const STOPPED: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
pub(crate) struct Bridge(pub(super) Arc<Mutex<Broker>>, pub(super) Arc<Condvar>);

impl Bridge {
    /// A reload request that needs only the reported result. A write whose
    /// acceptance is tracked by the caller uses the full reply instead.
    pub(crate) fn reload_result(&self, query: Value) -> Result<Value> {
        let reply = self.reload_request(query, Duration::from_secs(20))?;
        if reply.get("error").is_some() {
            return Err(reply.to_string().into());
        }
        Ok(reply["result"].clone())
    }

    pub(crate) fn game_page(&self, url: String) {
        self.0.lock().expect("tools broker").game_page = Some(url);
    }

    pub(crate) fn watching(&self) {
        self.0.lock().expect("tools broker").watch = Some(std::collections::BTreeMap::new());
    }

    // A reader arriving just after the scan needn't wait for another
    // periodic wake. The watcher still observes both snapshots itself.
    pub(crate) fn wait_for_scan(&self, period: Duration) {
        let broker = self.0.lock().expect("tools broker");
        drop(
            self.1
                .wait_timeout_while(broker, period, |broker| {
                    broker
                        .watch
                        .as_ref()
                        .is_none_or(std::collections::BTreeMap::is_empty)
                })
                .expect("tools broker"),
        );
    }

    pub(crate) fn waiters(&self) -> std::collections::BTreeMap<String, u64> {
        self.0
            .lock()
            .expect("tools broker")
            .watch
            .clone()
            .unwrap_or_default()
    }

    pub(crate) fn publish(&self, waiting: std::collections::BTreeMap<String, u64>, result: &Value) {
        let mut broker = self.0.lock().expect("tools broker");
        for (client, id) in waiting {
            broker.receipt(&client, id, result);
        }
        self.1.notify_all();
        // Leave the broker free for inputs, pictures and the final rewind.
        // A stopped client costs at most one lease after its last poll.
        while let Some(left) = broker.observation_remaining() {
            broker = self.1.wait_timeout(broker, left).expect("tools broker").0;
        }
    }

    /// Whether somebody watches the game's program, and says with [`Bridge::failed`] what ended it.
    pub(crate) fn watch_program(&self, watched: bool) {
        self.0.lock().expect("tools broker").watched = watched;
    }

    /// The game's program closed its link.
    pub(super) fn lose(&self) {
        self.0.lock().expect("tools broker").lose();
        self.1.notify_all();
    }

    pub(crate) fn give_up(&self) {
        if self.0.lock().expect("tools broker").give_up() {
            self.1.notify_all();
        }
    }

    pub(crate) fn reset(&self) {
        self.0.lock().expect("tools broker").disconnect();
        self.1.notify_all();
    }

    /// A step, read and picture can complete separately. Sleep until a reply
    /// arrives instead of adding a polling interval to each round trip.
    pub(crate) fn wait_for_reply(&self, client: &str, remaining: Duration) {
        let broker = self.0.lock().expect("tools broker");
        drop(
            self.1
                .wait_timeout_while(
                    broker,
                    remaining.min(Duration::from_millis(100)),
                    |broker| broker.waiting(client),
                )
                .expect("tools broker"),
        );
    }

    /// Whether what somebody keeps goes into the files that the game was made from. A copy of them is
    /// thrown away.
    pub(crate) fn writes_source(&self, writes: bool) {
        if !writes {
            self.0.lock().expect("tools broker").changes.game = None;
        }
    }

    /// Say in the terminal which changes go with the game, since nobody kept them.
    pub(crate) fn tell_what_is_left(&self) {
        let left = self.0.lock().expect("tools broker").changes.left();
        if !left.is_empty() {
            let left = left.join("\n  ");
            let _told = writeln!(
                io::stderr().lock(),
                "changed by hand, and not in your source:\n  {left}"
            );
        }
    }

    /// The source goes to the compiler, or what went there runs now. An entity says which line made it
    /// by the code that ran then.
    pub(crate) fn source_built(&self, runs: bool) {
        let mut broker = self.0.lock().expect("tools broker");
        let errand = if runs {
            changes::Errand::Running
        } else {
            changes::Errand::Building
        };
        broker.changes.errands.push_back(errand);
        drop(broker);
        self.1.notify_all();
    }

    pub(crate) fn ready(&self) -> bool {
        self.0.lock().expect("tools broker").ready()
    }

    /// Whether a page is there to take a new build. One whose rule hangs comes back when that rule is
    /// stopped, so this waits for it: a page that is replaced meanwhile would lose its world.
    pub(crate) fn page_ready(&self) -> bool {
        let start = Instant::now();
        while self.hanging().is_some() && start.elapsed() < STOPPED {
            thread::sleep(Duration::from_millis(12));
        }
        self.ready()
    }

    /// Show in the terminal what the game says, besides keeping it for the tools.
    pub(crate) fn show_said(&self) {
        self.0.lock().expect("tools broker").voice.shows = true;
    }

    /// Hear a line that the game's program wrote, to its standard output or its standard error.
    pub(crate) fn hear(&self, line: &str, output: bool) {
        self.0
            .lock()
            .expect("tools broker")
            .voice
            .line(line, output);
    }

    /// Tell the maker something, here and for whoever asks later.
    pub(crate) fn notice(&self, notice: String) {
        self.0.lock().expect("tools broker").voice.notice(notice);
    }

    /// Once in a while, show what the game said last, although it says nothing more.
    pub(crate) fn show_waiting(&self) {
        self.0.lock().expect("tools broker").voice.show_waiting();
    }

    /// The game answers nothing because of this rule since then, or it answers again.
    pub(crate) fn hangs(&self, hang: Option<(Busy, Instant)>) {
        self.0.lock().expect("tools broker").hangs(hang);
        self.1.notify_all();
    }

    /// The rule that hangs now, in the fields of every answer about it.
    pub(crate) fn hanging(&self) -> Option<Value> {
        self.0.lock().expect("tools broker").hanging()
    }

    /// The game's program ended because of this fault. Tell it to everybody.
    pub(crate) fn failed(&self, fault: &Value) {
        let mut broker = self.0.lock().expect("tools broker");
        broker.fail(fault);
        broker.fault(&json!({"event": "fault", "result": fault}));
        self.1.notify_all();
    }

    /// A page says, while a rule in it runs on, which one it is.
    pub(crate) fn told(&self, line: &[u8]) {
        let Ok(told) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if let Some(busy) = Busy::told(&told["result"]["fault"]) {
            let taking = Duration::from_secs(1);
            if self.hanging().is_none() {
                let _shown = writeln!(io::stderr().lock(), "{}", busy.hangs(taking));
            }
            self.hangs(
                Instant::now()
                    .checked_sub(taking)
                    .map(|since| (busy, since)),
            );
        }
    }

    pub(crate) fn poll(&self, input: &Value) -> Option<std::collections::VecDeque<Value>> {
        let mut broker = self.0.lock().expect("tools broker");
        broker.expire_game();
        let events = broker.poll(input, true);
        if broker.has_outgoing() {
            self.1.notify_all();
        }
        events
    }

    pub(crate) fn reload_request(&self, mut request: Value, timeout: Duration) -> Result<Value> {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        request["id"] = json!(id);
        let name = request["request"].as_str().unwrap_or("reload");
        let initial = self.poll(&json!({
            "client": "reload",
            "requests": [request],
        }));
        if let Some(events) = initial
            && let Some(reply) = events.into_iter().find(|event| event["id"] == id)
        {
            return Ok(reply);
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            self.wait_for_reply("reload", deadline.saturating_duration_since(Instant::now()));
            if let Some(events) = self.poll(&json!({
                "client": "reload",
                "requests": [],
            })) {
                for event in events {
                    if event["id"] == id {
                        return Ok(event);
                    }
                    if event["event"] == "disconnected" {
                        return Err(
                            format!("the game disconnected before confirming {name}").into()
                        );
                    }
                }
            }
        }
        Err(format!("timed out waiting for the running game to confirm {name}. The active revision is unconfirmed. Check status and the submitted picture before continuing.").into())
    }

    /// The first exchange of a page that has just started, after the page before it was reloaded.
    pub(crate) fn joined(&self) {
        self.0.lock().expect("tools broker").joined();
        self.1.notify_all();
    }

    pub(crate) fn exchange(&self, input: &[u8]) -> String {
        let mut broker = self.0.lock().expect("tools broker");
        broker.expire_game();
        broker.heard();
        // A page that exchanges has a rule that came back, or was stopped.
        broker.hangs(None);
        for message in input.split(|byte| *byte == b'\n') {
            if let Ok(value) = serde_json::from_slice(message) {
                broker.deliver(value);
            }
        }
        if !input.is_empty() {
            self.1.notify_all();
        }
        as_lines(broker.outgoing())
    }
}

pub(super) fn as_lines(lines: impl IntoIterator<Item = String>) -> String {
    lines.into_iter().fold(String::new(), |mut output, line| {
        output.push_str(&line);
        output.push('\n');
        output
    })
}
