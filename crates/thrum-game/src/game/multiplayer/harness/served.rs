//! An in-memory match service. Requests and replies use the real service vocabulary.
use crate::{
    Error, Result,
    game::multiplayer::service::{self, Ask, Word},
};
use std::sync::{Arc, Mutex};

/// A match service that runs inside a test. It keeps `MATCH-HOSTING`'s requests and
/// refusals, and starts the test match's windowless host at the first Host.
///
/// ```
/// let service = thrum::TestService::new();
/// service.refuse("busy").unwrap();
/// service.answer();
/// ```
#[derive(Clone, Default)]
pub struct TestService(Arc<Mutex<Served>>);

#[derive(Default)]
struct Served {
    mode: Mode,
    rule_set: String,
    code: Option<String>,
    drawn: u64,
    asked: u64,
}

#[derive(Clone, Copy, Default)]
enum Mode {
    #[default]
    Answers,
    Refuses(Word),
    Unreachable,
    Unreadable,
}

impl TestService {
    /// A service that answers every request.
    ///
    /// ```
    /// let _service = thrum::TestService::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuse every later request with one of the service's nine words, such as `"busy"`.
    ///
    /// # Errors
    /// The word is not one the match service refuses with.
    ///
    /// ```
    /// thrum::TestService::new().refuse("too_many_requests").unwrap();
    /// ```
    pub fn refuse(&self, word: &str) -> Result {
        let word = Word::read(word).ok_or_else(|| {
            Error::invalid(
                "test service",
                format!("{word:?} is not one of the match service's refusals"),
            )
        })?;
        self.set(Mode::Refuses(word));
        Ok(())
    }

    /// Make the service unreachable: no request gets an answer.
    ///
    /// ```
    /// thrum::TestService::new().unreachable();
    /// ```
    pub fn unreachable(&self) {
        self.set(Mode::Unreachable);
    }

    /// Answer with a page that is not the service's JSON, as a proxy's error page is.
    ///
    /// ```
    /// thrum::TestService::new().answer_unreadably();
    /// ```
    pub fn answer_unreadably(&self) {
        self.set(Mode::Unreadable);
    }

    /// Answer every later request again.
    ///
    /// ```
    /// thrum::TestService::new().answer();
    /// ```
    pub fn answer(&self) {
        self.set(Mode::Answers);
    }

    /// How many requests reached the service.
    ///
    /// ```
    /// assert_eq!(thrum::TestService::new().requests(), 0);
    /// ```
    pub fn requests(&self) -> u64 {
        self.served().asked
    }

    fn served(&self) -> std::sync::MutexGuard<'_, Served> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set(&self, mode: Mode) {
        self.served().mode = mode;
    }

    fn open(&self, rule_set: String) {
        let mut served = self.served();
        served.rule_set = rule_set;
        served.code = None;
    }

    /// One request, as the HTTP status and body the real service would send.
    pub(super) fn call(&self, asking: &service::Asking) -> Option<(u16, Vec<u8>)> {
        let mut served = self.served();
        served.asked += 1;
        let refusal = |word: Word| {
            Some((
                word.status(),
                format!("{{\"reason\":\"{}\"}}", word.word()).into_bytes(),
            ))
        };
        match served.mode {
            Mode::Unreachable => return None,
            Mode::Unreadable => {
                return Some((502, b"<html><body>Bad gateway</body></html>".to_vec()));
            }
            Mode::Refuses(word) => return refusal(word),
            Mode::Answers => {}
        }
        let body: serde_json::Value = serde_json::from_str(&asking.body).ok()?;
        let rule_set = body["rule_set"].as_str().unwrap_or_default();
        let ticket = format!("thrum1@127.0.0.1:47000@{}", "0".repeat(64));
        match &asking.ask {
            Ask::Create => {
                if served.code.is_some() {
                    return refusal(Word::Full);
                }
                if rule_set != served.rule_set {
                    // The host the service started reports another identity.
                    return refusal(Word::OtherBuild);
                }
                served.drawn += 1;
                let code = draw(served.drawn);
                served.code = Some(code.clone());
                Some((
                    200,
                    serde_json::json!({ "code": code, "ticket": ticket })
                        .to_string()
                        .into_bytes(),
                ))
            }
            Ask::Resolve(code) => {
                if served.code.as_deref() != Some(code.as_str()) {
                    return refusal(Word::NoSuchMatch);
                }
                if rule_set != served.rule_set {
                    return refusal(Word::OtherBuild);
                }
                Some((
                    200,
                    serde_json::json!({ "ticket": ticket })
                        .to_string()
                        .into_bytes(),
                ))
            }
        }
    }
}

/// A code in the service's alphabet, distinct for each draw.
fn draw(seed: u64) -> String {
    const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    let mut bits = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 24;
    (0..8)
        .map(|_| {
            let index = usize::try_from(bits & 31).expect("five bits");
            bits >>= 5;
            char::from(ALPHABET[index])
        })
        .collect()
}

pub(super) fn open(service: &TestService, identity: thrum_core::sim::RuleSetIdentity) {
    service.open(service::rule_set_hex(identity));
}
