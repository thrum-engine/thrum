//! One reported rule or frame failure. Stepping again closes the wait.
//! The diagnostic stays available until the next successful turn.
use crate::Error;
use serde_json::{Map, Value, json};

/// What went wrong, for whoever asks.
#[derive(Debug)]
pub(crate) struct Stopped {
    /// The fields of [`told`].
    pub(crate) told: Map<String, Value>,
    /// Whether the game waits. A tool that steps it, resumes it or takes it back tries again.
    waits: bool,
    /// Whether the maker has been told.
    said: bool,
}

/// An error in the words and the fields that every answer about it has.
pub(crate) fn told(error: &Error) -> Map<String, Value> {
    let mut told = Map::new();
    told.insert("error".to_owned(), error.to_string().into());
    told.insert("error_code".to_owned(), error.code().into());
    if let Some(fault) = error.fault() {
        let busy = thrum_link::pulse::Busy {
            turn: 0,
            name: fault.at.name.to_owned(),
            tick: fault.at.tick,
            kind: fault.at.into(),
        };
        let mut place = busy.fault();
        if let Some(line) = &fault.line {
            place["at"] = line.clone().into();
        }
        if !fault.hands.is_empty() {
            place["entities"] = json!(fault.hands);
        }
        told.insert("fault".to_owned(), place);
    }
    told
}

/// The answer to a request that failed.
pub(crate) fn refusal(id: u64, tick: u64, error: &Error) -> Value {
    let mut answer = told(error);
    answer.insert("id".to_owned(), id.into());
    answer.insert("tick".to_owned(), tick.into());
    Value::Object(answer)
}

impl Stopped {
    /// What stopped the program before this one, which its tool has told already.
    #[cfg(all(thrum_play, target_os = "macos"))]
    pub(crate) fn before(why: Value) -> Self {
        let told = match why {
            Value::Object(told) => told,
            _ => Map::new(),
        };
        Self {
            told,
            waits: true,
            said: true,
        }
    }

    pub(crate) fn by(error: &Error) -> Self {
        Self {
            told: told(error),
            waits: true,
            said: false,
        }
    }
}

impl Stopped {
    pub(crate) const fn waits(&self) -> bool {
        self.waits
    }
    pub(crate) const fn resume(&mut self) {
        self.waits = false;
    }
    pub(crate) const fn announce(&mut self) -> bool {
        !std::mem::replace(&mut self.said, true)
    }
}
