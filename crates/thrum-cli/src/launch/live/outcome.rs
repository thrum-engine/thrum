//! Describe the result of a handoff for both code and data edits.

use crate::rules::{CheckedBy, warm};
use serde_json::{Value, json};
use std::time::Instant;

pub(super) fn elapsed(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

pub(super) struct Promotion {
    reply: Value,
    units: Vec<String>,
    /// The compiler's and linker's times, when a Mac save did not need Cargo.
    direct: Option<[f64; 2]>,
    check_ms: f64,
    compile_ms: f64,
    checked_by: Option<CheckedBy>,
    handoff: Instant,
}

impl Promotion {
    pub(super) fn compiled<T>(
        build: &warm::Candidate<T>,
        handoff: Instant,
        reply: Value,
        units: Vec<String>,
        direct: Option<[f64; 2]>,
    ) -> Self {
        Self {
            reply,
            units,
            check_ms: build.check_ms,
            compile_ms: build.compile_ms,
            checked_by: build.checked_by,
            handoff,
            direct,
        }
    }

    pub(super) fn data(reply: Value, check_ms: f64, handoff: Instant) -> Self {
        Self {
            reply,
            check_ms,
            handoff,
            compile_ms: 0.,
            checked_by: None,
            units: Vec::new(),
            direct: None,
        }
    }

    pub(super) fn waiting_for_tab(&self) -> bool {
        self.reply["waiting_for_tab"] == true
    }

    pub(super) fn result(
        &self,
        status: &Value,
        started: Instant,
        cook_ms: f64,
        reloaded: &[&str],
    ) -> Value {
        let outcome = &self.reply;
        let world = if self.waiting_for_tab() {
            "waiting_for_tab"
        } else if outcome["restart"] == true {
            "restarted_host"
        } else if outcome["kept_world"] == false {
            "reentered_scene"
        } else {
            "kept"
        };
        let mut reply = json!({"reloaded":reloaded,"world":world,"tick":status["tick"],"digest":status["result"]["digest"],
            "compiled_units":self.units.len(),"rules_clippy_runs":u32::from(self.checked_by.is_some()),
            "step_ms":{"cook_ms":cook_ms,"check_ms":self.check_ms,"compile_ms":self.compile_ms,
            "handoff_ms":elapsed(self.handoff),"total_ms":elapsed(started)}});
        if reloaded.contains(&"assets") {
            reply["assets"] = status["result"]["assets"].clone();
        }
        if !self.units.is_empty() {
            reply["compiled_by"] = if self.direct.is_some() {
                "rustc"
            } else {
                "cargo"
            }
            .into();
        }
        if let Some(checked_by) = self.checked_by {
            reply["rules_checked_by"] = checked_by.name().into();
        }
        if let Some([rustc, link]) = self.direct {
            reply["step_ms"]["rustc_ms"] = rustc.into();
            reply["step_ms"]["link_ms"] = link.into();
        }
        let said = [&outcome["diagnostic"], &outcome["restart_warning"]];
        if let Some(message) = said.into_iter().find_map(Value::as_str) {
            reply["reason"] = message.into();
        }
        // The rest of what the game said is in the fields above, or in `status`.
        for (name, usual) in [
            ("loaded_by", json!("memory")),
            ("setting_clamps", json!([])),
        ] {
            let said = &outcome[name];
            let way = said.get("way").unwrap_or(said);
            if !said.is_null() && *way != usual {
                reply["handoff"][name] = said.clone();
            }
        }
        for time in reply["step_ms"].as_object_mut().into_iter().flatten() {
            // A tenth of a millisecond is as well as anybody can compare two saves.
            if let Some(ms) = time.1.as_f64() {
                *time.1 = ((ms * 10.).round() / 10.).into();
            }
        }
        reply
    }
}
