//! State published to the Review tab as paired games advance on a separate thread.
use crate::Result;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::JoinHandle,
};

/// Requests for one pair of games. The first request starts the worker.
/// Dropping the page closes the queue and joins its worker.
#[derive(Default)]
pub(crate) struct Stage {
    shown: Arc<Mutex<Shown>>,
    worker: Option<(mpsc::Sender<Value>, JoinHandle<()>)>,
}

#[derive(Default)]
struct Shown {
    /// Asks that are not done.
    waiting: usize,
    /// Changes with every picture, so that the page fetches each one once.
    picture: u64,
    png: Vec<u8>,
    answer: Value,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some((asks, worker)) = self.worker.take() {
            // The games end with the thread that holds them.
            drop(asks);
            drop(worker.join());
        }
    }
}

fn locked(shown: &Mutex<Shown>) -> std::sync::MutexGuard<'_, Shown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Stage {
    /// Do one of `{"take": id}`, `{"step": ticks}`, `{"again": true}` and `{"stop": true}`, after
    /// what was asked before it.
    pub(crate) fn ask(&mut self, ask: Value, start: impl FnOnce(Turns) -> JoinHandle<()>) {
        let (asks, _) = self.worker.get_or_insert_with(|| {
            let (asks, asked) = mpsc::channel();
            let worker = start(Turns {
                asked,
                shown: Arc::clone(&self.shown),
            });
            (asks, worker)
        });
        let mut shown = locked(&self.shown);
        shown.waiting += 1;
        if ask.get("take").is_some() {
            // Nothing of the games before it is this turn's.
            (shown.png, shown.answer) = Default::default();
        }
        drop(shown);
        if asks.send(ask).is_err() {
            locked(&self.shown).waiting -= 1;
        }
    }

    /// Answer a GET: what both games are doing, or their last joined picture.
    pub(crate) fn get(&self, path: &str) -> Option<(&'static str, Vec<u8>)> {
        let shown = locked(&self.shown);
        let path = path.strip_prefix("/review/beside")?;
        if path.is_empty() {
            let state = json!({
                "working": shown.waiting > 0,
                "picture": if shown.png.is_empty() { 0 } else { shown.picture },
                "answer": shown.answer,
            });
            return Some(("application/json", state.to_string().into_bytes()));
        }
        let number: u64 = path.strip_prefix("/picture/")?.parse().ok()?;
        (number == shown.picture && !shown.png.is_empty()).then(|| ("image/png", shown.png.clone()))
    }
}

/// Only the worker gets the receiving half. It publishes the picture and
/// its matching answer together, keeping the previous picture on refusal.
pub(crate) struct Turns {
    asked: mpsc::Receiver<Value>,
    shown: Arc<Mutex<Shown>>,
}

impl Turns {
    pub(crate) fn run(self, mut play: impl FnMut(&Value) -> Result<(Vec<u8>, Value)>) {
        for ask in self.asked {
            let answer = play(&ask);
            let mut shown = locked(&self.shown);
            shown.waiting -= 1;
            match answer {
                Ok((png, answer)) => {
                    if !png.is_empty() {
                        shown.picture += 1;
                    }
                    shown.png = png;
                    shown.answer = answer;
                }
                // What stood there still does.
                Err(why) => shown.answer["error"] = why.to_string().into(),
            }
        }
    }
}
