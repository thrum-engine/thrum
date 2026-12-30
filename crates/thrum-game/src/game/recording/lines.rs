//! A streaming recording has one admitted input followed by its outcome.
//! If a restore fails, the replacement input for the same tick supersedes it.
//! A torn final outcome never supplies a digest.

use super::{Committed, Input, Pending, RecordedRun};
use crate::{Error, Result, game::observation::Observation};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line<F, S> {
    Admitted {
        tick: u64,
        input: F,
    },
    Committed {
        tick: u64,
        digest: u64,
        tool_hold: Option<bool>,
        screen_events: S,
    },
    Refused {
        tick: u64,
    },
}

impl RecordedRun {
    pub(super) fn read_stream(bytes: &[u8], paired: bool) -> Result<Self> {
        let invalid = |why: serde_json::Error| Error::invalid("recording", why.to_string());
        let terminated = bytes.ends_with(b"\n");
        let mut lines = bytes
            .strip_suffix(b"\n")
            .unwrap_or(bytes)
            .split(|&byte| byte == b'\n')
            .peekable();
        let mut run: Self =
            serde_json::from_slice(lines.next().unwrap_or_default()).map_err(invalid)?;
        if !run.ticks.is_empty() || run.pending.is_some() {
            return Err(Error::invalid("recording", "stream header contains ticks"));
        }
        let mut last = run.initial_tick();
        while let Some(bytes) = lines.next() {
            let item = if paired {
                serde_json::from_slice::<Line<Box<Input>, Vec<Observation>>>(bytes)
                    .map(Either::Line)
            } else {
                serde_json::from_slice::<Box<Committed>>(bytes).map(Either::Whole)
            };
            let item = match item {
                Ok(item) => item,
                Err(_) if lines.peek().is_none() && (!paired || !terminated) => {
                    run.cut_off = true;
                    break;
                }
                Err(why) => return Err(invalid(why)),
            };
            let tick = last.checked_add(1).ok_or_else(invalid_order)?;
            let entry = match item {
                Either::Whole(whole) if whole.tick == tick => *whole,
                Either::Line(Line::Admitted { tick: at, input }) if at == tick => {
                    run.pending = Some(Box::new(Pending {
                        tick,
                        input: *input,
                    }));
                    continue;
                }
                Either::Line(Line::Committed {
                    tick: at,
                    digest,
                    tool_hold,
                    screen_events,
                }) if at == tick => {
                    let pending = run.pending.take().ok_or_else(invalid_order)?;
                    Committed {
                        tick,
                        digest,
                        input: pending.input,
                        tool_hold,
                        screen_events,
                    }
                }
                Either::Line(Line::Refused { tick: at }) if at == tick => {
                    run.pending.take().ok_or_else(invalid_order)?;
                    continue;
                }
                _ => return Err(invalid_order()),
            };
            run.ticks.push(entry);
            last = tick;
        }
        run.cut_off |= run.pending.is_some();
        Ok(run)
    }
}

fn invalid_order() -> Error {
    Error::invalid(
        "recording",
        "admitted inputs and outcomes are not consecutive",
    )
}

enum Either {
    Whole(Box<Committed>),
    Line(Line<Box<Input>, Vec<Observation>>),
}

#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
impl super::Stream {
    pub(in crate::game) fn begin(&mut self, tick: u64, input: &Input) -> Result {
        self.append(&Line::<_, ()>::Admitted { tick, input })?;
        self.admitted = Some(tick);
        Ok(())
    }

    pub(in crate::game) fn refuse(&mut self, tick: u64) -> Result {
        if self.admitted.take() != Some(tick) {
            return Err(invalid_order());
        }
        self.append(&Line::<(), ()>::Refused { tick })
    }

    pub(in crate::game) fn finish(&mut self, entry: &Committed) -> Result {
        // A retained tick reattached from history needs no rule execution.
        if self.admitted.is_none() {
            self.begin(entry.tick, &entry.input)?;
        }
        if self.admitted.take() != Some(entry.tick) {
            return Err(invalid_order());
        }
        self.append(&Line::<(), _>::Committed {
            tick: entry.tick,
            digest: entry.digest,
            tool_hold: entry.tool_hold,
            screen_events: &entry.screen_events,
        })
    }
}
