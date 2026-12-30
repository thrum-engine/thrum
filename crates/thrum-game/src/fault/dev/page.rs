//! A page's own way to survive a rule that fails.
//!
//! In a page a panic, a stack that is full and a trap all end the call into the game's program, and no
//! code of the program runs on the way out. JavaScript can catch that. So a rule is called through a
//! JavaScript function, which puts the program's stack back where it was.
//!
//! A page also has one thread, so that nothing else runs while a rule does. `thrum` therefore counts the
//! rounds of every loop in the game's own code, and calls [`thrum_look`] now and then. That reads the
//! clock, tells the tool, and at last stops the rule.

use std::{any::Any, time::Duration};

use thrum_link::pulse::Busy;
use wasm_bindgen::prelude::*;

use super::events::{PageWatch, current};

/// What ended a rule that no panic did, which only a page finds out by itself.
pub(in crate::fault) const HUNG: &str = "it did not come back for 5 s, so it was stopped";
pub(in crate::fault) const STACK: &str = "it overflowed its stack";

#[wasm_bindgen(inline_js = r#"
export function thrumGuard(exports, run) {
    const stack = exports.__stack_pointer;
    const before = stack?.value;
    try {
        run();
    } catch (error) {
        if (stack) stack.value = before;
        return error instanceof RangeError ? "stack" : String(error?.message ?? error);
    }
}
export function thrumTell(line) {
    // Nothing that waits for its turn is sent while a rule runs, so this waits for its answer.
    const request = new XMLHttpRequest();
    const generation = window.thrumGeneration;
    if (generation === undefined) return;
    request.open("POST", "./__thrum/told?generation=" + generation, false);
    request.setRequestHeader("Authorization", document.querySelector('meta[name="thrum-authorization"]')?.content ?? "");
    try { request.send(line); } catch { /* The tool went away. */ }
}
export function thrumNow() { return performance.now(); }
"#)]
extern "C" {
    #[wasm_bindgen(js_name = thrumGuard)]
    fn guarded(exports: &JsValue, run: &mut dyn FnMut()) -> Option<String>;
    #[wasm_bindgen(js_name = thrumTell)]
    fn tell(line: &str);
    #[wasm_bindgen(js_name = thrumNow)]
    fn now() -> f64;
}

/// How long a rule runs before the tool hears of it, in milliseconds.
const TOLD: f64 = 1000.0;
/// How long a rule runs before it is stopped, in milliseconds.
const STOPS: f64 = 5000.0;
/// The most rounds of loops between two readings of the clock.
const MOST: u32 = 1 << 12;
/// The most that one reading adds to how long a rule runs, in milliseconds. A page that a busy computer
/// leaves standing comes back to one long step, and a rule that hangs takes many short ones.
const LONGEST: f64 = 250.0;

/// Call the game's own code, and come back whatever becomes of it.
pub(crate) fn guard<O>(run: impl FnOnce() -> O) -> Result<O, Box<dyn Any + Send>> {
    let mut run = Some(run);
    let mut out = None;
    let ended = guarded(&wasm_bindgen::exports(), &mut || {
        if let Some(run) = run.take() {
            out = Some(run());
        }
    });
    let Some(ended) = ended else {
        return Ok(out.expect("it ran"));
    };
    // The subscriber lives outside the JavaScript guard. No tracing or
    // state borrow crosses a call into game code or a deliberate trap.
    let (panicked, stopped) = current(|event| {
        (
            event
                .observed
                .panic
                .as_ref()
                .map(|panic| panic.words.clone()),
            std::mem::take(&mut event.watch.stopped),
        )
    });
    Err(Box::new(panicked.unwrap_or_else(|| {
        if stopped {
            HUNG.to_owned()
        } else if ended == "stack" || ended.contains("out of bounds") {
            STACK.to_owned()
        } else {
            format!("the program was stopped: {ended}")
        }
    })))
}

/// Read the clock, and say after how many rounds of the game's loops to do so again.
#[unsafe(no_mangle)]
#[expect(
    unsafe_code,
    unreachable_pub,
    reason = "`thrum` puts the calls into the finished program, by this name"
)]
pub extern "C" fn thrum_look() -> u32 {
    let time = now();
    let (here, mut watch) = current(|event| (event.here, event.watch));
    let (Some(at), call) = here else {
        return MOST;
    };
    if watch.rounds == 0 {
        watch = PageWatch {
            read: time,
            rounds: MOST,
            ..PageWatch::default()
        };
    }
    // A loop whose rounds take long is looked at more often.
    let step = time - watch.read;
    watch.read = time;
    if step > 50.0 {
        watch.rounds = (watch.rounds / 8).max(1);
    } else if step < 5.0 {
        watch.rounds = (watch.rounds * 2).min(MOST);
    }
    watch.taking += step.min(LONGEST);
    let taking = watch.taking;
    if taking > TOLD && !watch.told {
        watch.told = true;
        let busy = Busy {
            turn: call,
            name: at.name.to_owned(),
            tick: at.tick,
            kind: at.into(),
        };
        let told = busy.hangs(Duration::from_secs_f64(taking / 1000.0));
        let line = serde_json::json!({
            "event": "hangs",
            "result": {"error": told, "error_code": thrum_link::pulse::HANGS, "fault": busy.fault()},
        });
        tell(&line.to_string());
    }
    watch.stopped = taking > STOPS;
    current(|event| event.watch = watch);
    if watch.stopped {
        current(|event| event.observed.panic = None);
        core::arch::wasm32::unreachable();
    }
    watch.rounds
}
