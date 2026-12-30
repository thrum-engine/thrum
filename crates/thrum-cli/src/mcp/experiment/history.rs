//! Only the latest experiment and its reference outlive the session's rewind.

use super::{different, plan::Plan};
use crate::Result;
use serde_json::{Value, json};

#[derive(Default)]
pub(in crate::mcp) struct History {
    last: Option<Plan>,
    reference: Option<Comparison>,
    pinned: bool,
    revision: u64,
}

pub(super) struct Comparison {
    pub(super) label: Value,
    pub(super) plan: Plan,
    pub(super) start: Value,
    pub(super) samples: Vec<Value>,
    /// Whether the client was sent these pictures.
    pub(super) seen: bool,
}

impl History {
    pub(super) fn plan(&self, input: &Value) -> Result<Plan> {
        Plan::parse(input, self.last.as_ref())
    }

    pub(super) fn remember(&mut self, before: Comparison, pinned: bool) {
        self.pinned = pinned;
        self.reference = Some(before);
    }

    pub(super) fn receipt(&mut self, revision: u64, mut receipt: Value) -> Value {
        if receipt.is_null() || (revision == self.revision && receipt.get("error").is_none()) {
            receipt = json!({"reloaded":[]});
        }
        receipt["watch_revision"] = revision.into();
        self.revision = revision;

        receipt
    }

    /// Whether the kept result shows this plan's ticks from this start.
    pub(super) fn compares(&self, plan: &Plan, start: &Value) -> bool {
        let kept = self.reference.as_ref();
        kept.is_some_and(|prior| prior.start == *start && prior.plan.frames == plan.frames)
    }

    /// Compare on from `after` with what was kept from `before`. A save that changes the level
    /// changes the world that stands at the same tick.
    pub(super) fn follow(&mut self, before: &Value, after: &Value) {
        if let Some(kept) = &mut self.reference
            && kept.start == *before
            && before["tick"] == after["tick"]
        {
            kept.start = after.clone();
        }
    }

    pub(super) fn compare(&mut self, current: Comparison, input: &Value) -> Result<Value> {
        let compares = self.compares(&current.plan, &current.start);
        let previous = self.reference.as_ref().filter(|_| compares);
        let mut rows = Vec::new();
        let mut images = Vec::new();
        for (index, sample) in current.samples.iter().enumerate() {
            let png = &sample["frame"]["png"];
            let mut row = json!({"offset":sample["offset"]});
            if current.plan.read.is_some() {
                row["state"] = sample["state"].clone();
            }
            let mut news = true;
            if let Some(prior) = previous {
                let other = &prior.samples[index];
                let old = &other["frame"]["png"];
                if current.plan.read.is_some()
                    && current.plan.read == prior.plan.read
                    && other["state"] != sample["state"]
                {
                    row["previous_state"] = other["state"].clone();
                }
                row["world"] = different::worlds(&other["world"], &sample["world"]);
                let mut part = None;
                row["picture"] = if png == old {
                    json!({"changed":0})
                } else {
                    let before = different::image(old.as_str().ok_or("missing PNG")?)?;
                    let after = different::image(png.as_str().ok_or("missing PNG")?)?;
                    let mut told = different::pictures(&before, &after);
                    if told["changed"] == 0 && before != after {
                        told["slightly"] = true.into();
                    }
                    part = different::cut(&before, &told["box"])?;
                    told
                };
                // Only the part that changed is worth a second look at how it was.
                let was = match input["pairs"].as_bool() {
                    Some(true) => Some(old.clone()),
                    Some(false) => None,
                    None => part.map(Value::from),
                };
                if let Some(was) = was {
                    row["previous_image"] = images.len().into();
                    images.push(was);
                }
                news = !prior.seen || input["pairs"] == true || row["picture"]["changed"] != 0;
            }
            // The client has the picture already when nothing in it changed.
            if news {
                row["image"] = images.len().into();
                images.push(png.clone());
            }
            rows.push(row);
        }
        let replace = previous.is_none() || !self.pinned || input.get("pin").is_some();
        let pinned = input["pin"]
            .as_bool()
            .unwrap_or(self.pinned && previous.is_some());
        let mut reply = json!({"start":current.start,"samples":rows,"pinned":pinned});
        if !current.label.is_null() {
            reply["label"] = current.label.clone();
        }
        if let Some(prior) = previous {
            reply["comparison"] =
                json!({"same_actions":prior.plan.actions == current.plan.actions});
            if !prior.label.is_null() {
                reply["comparison"]["label"] = prior.label.clone();
            }
            let same = |row: &Value| row["picture"]["changed"] == 0 && row["world"] == json!([]);
            let slight = |row: &Value| row["picture"]["slightly"] == true;
            let rows = reply["samples"].as_array().map_or(&[][..], Vec::as_slice);
            if rows.iter().any(slight) && rows.iter().all(same) {
                reply["next"] =
                    "The picture differs only slightly at these ticks. Send pairs to look \
                    at both, or give later frames, such as [30], for a changed rule."
                        .into();
            } else if rows.iter().all(same) {
                reply["next"] = "Nothing differs at these ticks. A changed rule shows once it has \
                    run: give later frames, such as [30], and the actions that need it."
                    .into();
            }
        }
        if input["small"] == true {
            for image in &mut images {
                *image = different::small(image.as_str().ok_or("missing PNG")?)?.into();
            }
        }
        reply["images"] = images.into();
        self.last = Some(current.plan.clone());
        self.pinned = pinned;
        if replace {
            self.reference = Some(current);
        } else if let Some(kept) = &mut self.reference {
            kept.seen = false;
        }
        Ok(reply)
    }
}
