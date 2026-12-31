//! Resolving, marking and comparing retained takes. The page and commands share both the
//! choice of frame and its representation.
use crate::Result;
use serde_json::{Value, json};
use thrum_review::{
    ComparedFrame, Comparison, FrameRecord, Marker, MarkerPoint, PictureStatus, Take, TakeId,
    TakeStore, Unpaired, compare, compare_frame, rule_set_to_hex,
};

fn split_selector(selector: &str) -> (Option<&str>, Option<&str>) {
    if TakeId::from_hex(selector).is_some() {
        (Some(selector), None)
    } else {
        (None, Some(selector))
    }
}

pub(super) fn resolve_take_id(
    store: &TakeStore,
    take: Option<&str>,
    label: Option<&str>,
) -> Result<TakeId> {
    if let Some(hex) = take {
        return TakeId::from_hex(hex)
            .ok_or_else(|| format!("invalid take identity `{hex}`").into());
    }
    if let Some(label) = label {
        let matches = store.find_by_label(label)?;
        return matches
            .last()
            .map(|summary| summary.id)
            .ok_or_else(|| format!("no retained take with label `{label}`").into());
    }
    Err("specify a take identity (`take`) or `label`".into())
}

/// Open the take a caller names by its identity or its label. Of several with one label it is the
/// last.
pub(crate) fn named_take(project_dir: &std::path::Path, name: &str) -> Result<(TakeStore, Take)> {
    let store = TakeStore::open_project(project_dir)?;
    let (id, label) = split_selector(name);
    let take = store.open_take(resolve_take_id(&store, id, label)?)?;
    Ok((store, take))
}

pub(crate) fn list_takes(project_dir: &std::path::Path, label: Option<&str>) -> Result<Value> {
    let store = TakeStore::open_project(project_dir)?;
    let takes = match label {
        Some(lbl) => store.find_by_label(lbl)?,
        None => store.list_takes()?,
    };
    let stored_bytes = store.stored_bytes()?;
    Ok(json!({
        "project_id": store.project_id().as_str(),
        "budget_bytes": store.budget_bytes(),
        "stored_bytes": stored_bytes,
        "takes": takes,
    }))
}

pub(crate) fn open_take(
    project_dir: &std::path::Path,
    take_hex: Option<&str>,
    label: Option<&str>,
) -> Result<Value> {
    let store = TakeStore::open_project(project_dir)?;
    let id = resolve_take_id(&store, take_hex, label)?;
    let take = store.open_take(id)?;
    let recording = store.open_recording(&take)?;
    let digests: Vec<Value> = recording
        .digests()
        .map(|(tick, digest)| json!({"tick": tick, "digest": format!("{digest:016x}")}))
        .collect();
    Ok(take_to_json(&take, recording.first_tick(), &digests))
}

/// One frame of one opened take, chosen by a marker or by a take and a frame index.
pub(crate) struct Selected {
    pub(super) take: Take,
    pub(super) frame: FrameRecord,
    pub(super) marker: String,
}

pub(crate) fn select(
    project_dir: &std::path::Path,
    chosen: &str,
    frame: Option<u32>,
) -> Result<Selected> {
    let store = TakeStore::open_project(project_dir)?;
    let marker: Marker = if chosen.trim_start().starts_with("thrum") && chosen.contains(':') {
        if frame.is_some() {
            return Err("a marker already names its frame".into());
        }
        chosen.parse()?
    } else {
        let (id, label) = split_selector(chosen);
        let id = resolve_take_id(&store, id, label)?;
        let take = store.open_take(id)?;
        Marker::for_frame(&take, one_frame(&take, frame)?, None)?
    };
    let found = store.resolve(&marker)?;
    Ok(Selected {
        take: found.take,
        frame: found.frame,
        marker: marker.to_string(),
    })
}

/// The frame asked for, or the only one there is.
fn one_frame(take: &Take, frame: Option<u32>) -> Result<u32> {
    match (frame, take.captures.as_slice()) {
        (Some(frame), _) => Ok(frame),
        (None, [only]) => Ok(only.frame_index),
        (None, frames) => Err(format!(
            "take {} holds {} frames; choose one with `frame`, counting from 0",
            take.id,
            frames.len()
        )
        .into()),
    }
}

/// What a new motion take holds, without a row for every frame.
pub(crate) fn summary(project_dir: &std::path::Path, id: TakeId) -> Result<Value> {
    let store = TakeStore::open_project(project_dir)?;
    let take = store.open_take(id)?;
    let mut frames = captures_to_json(&take);
    let count = frames.len();
    let last = frames.pop();
    let first = if count > 1 {
        frames.swap_remove(0)
    } else {
        json!(last)
    };
    Ok(json!({
        "sequence": take.manifest.sequence,
        "rule_set_identity": rule_set_to_hex(take.rule_set),
        "start_tick": take.start_state.tick,
        "frame_count": count,
        "first_frame": first,
        "last_frame": last,
        "readings": take.readings.iter().filter(|reading| {
            take.captures.last().is_some_and(|frame| frame.newer_tick == reading.tick)
        }).collect::<Vec<_>>(),
    }))
}

pub(crate) fn fraction(value: &Value) -> Result<f64> {
    match value {
        Value::Null => Ok(1.0),
        given => given
            .as_f64()
            .filter(|share| (0.0..=1.0).contains(share))
            .ok_or_else(|| "`fraction` is a number from 0 through 1".into()),
    }
}

pub(crate) fn compare_takes(
    project_dir: &std::path::Path,
    before: &str,
    after: &str,
    offset: u64,
    fraction: f64,
) -> Result<Value> {
    let store = TakeStore::open_project(project_dir)?;
    let open = |selector: &str| -> Result<Take> {
        let (id, label) = split_selector(selector);
        let id = resolve_take_id(&store, id, label)?;
        Ok(store.open_take(id)?)
    };
    let (before, after) = (open(before)?, open(after)?);
    let mut answer = comparison_to_json(&compare(&before, &after, offset, fraction));
    answer["offset"] = offset.into();
    answer["fraction"] = fraction.into();
    for (side, take) in [("before", &before), ("after", &after)] {
        let index = answer[side]["frame_index"].as_u64();
        let row = captures_to_json(take)
            .into_iter()
            .find(|row| row["frame_index"].as_u64() == index);
        answer[side] = json!({
            "take": take.id.to_hex(),
            "label": take.label,
            "sequence": take.manifest.sequence,
            "start_tick": take.start_state.tick,
            "frame": row,
        });
    }
    Ok(answer)
}

/// Whether two frames pair, the frames themselves by index, and why not when they don't.
pub(super) fn comparison_to_json(found: &Comparison) -> Value {
    let side = |frame: &Option<ComparedFrame>| {
        frame
            .as_ref()
            .map(|side| json!({"take": side.take.to_hex(), "frame_index": side.frame.frame_index}))
    };
    json!({
        "paired": found.unpaired.is_none(),
        "reason": found.unpaired.as_ref().map(ToString::to_string),
        "reason_code": found.unpaired.as_ref().map(Unpaired::code),
        "pixels_changed": found.pixels_changed,
        "before": side(&found.before),
        "after": side(&found.after),
    })
}

/// Every frame of `before`, beside where `after` is at the same moment.
pub(super) fn compare_every_frame(before: &Take, after: &Take) -> Vec<Value> {
    before
        .captures
        .iter()
        .map(|frame| comparison_to_json(&compare_frame(before, frame, after)))
        .collect()
}

fn take_to_json(take: &Take, recording_first_tick: u64, digests: &[Value]) -> Value {
    let captures = captures_to_json(take);

    json!({
        "id": take.id.to_hex(),
        "project_id": take.project_id.as_str(),
        "label": take.label,
        "pinned": take.pinned,
        "build": take.build,
        "rule_set_identity": rule_set_to_hex(take.rule_set),
        "content": take.content,
        "settings": take.settings,
        "start": {
            "kind": take.start_state.kind,
            "tick": take.start_state.tick,
            "digest": format!("{:016x}", take.start_state.digest),
            "bytes_len": take.start_state.bytes.len(),
        },
        "seed": take.seed,
        "sequence": take.manifest.sequence,
        "recording": {
            "first_tick": recording_first_tick,
            "digests": digests,
        },
        "events": take.events,
        "readings": take.readings,
        "captures": captures,
    })
}

/// Every frame of a take, each with the marker that names it.
pub(super) fn captures_to_json(take: &Take) -> Vec<Value> {
    take.captures
        .iter()
        .zip(&take.picture_statuses)
        .map(|(frame, status)| {
            let mut row = frame_to_json(frame, status);
            row["marker"] = Marker::for_frame(take, frame.frame_index, None)
                .map_or(Value::Null, |marker| marker.to_string().into());
            row
        })
        .collect()
}

fn frame_to_json(frame: &FrameRecord, status: &PictureStatus) -> Value {
    let picture = match status {
        PictureStatus::None => Value::Null,
        PictureStatus::Available { reference } => json!({
            "status": "available",
            "hash": reference.hash.to_hex(),
            "sha256": reference.sha256,
            "mime": reference.mime,
        }),
        PictureStatus::Unavailable { reference } => json!({
            "status": "unavailable",
            "hash": reference.hash.to_hex(),
            "sha256": reference.sha256,
            "mime": reference.mime,
        }),
    };
    json!({
        "frame_index": frame.frame_index,
        "offset": frame.offset,
        "capture": frame.capture,
        "older_tick": frame.older_tick,
        "newer_tick": frame.newer_tick,
        "fraction": frame.fraction,
        "drawn_publication": frame.drawn_publication,
        "view": frame.view,
        "extent": frame.extent,
        "camera": frame.camera,
        "elapsed_ms": frame.elapsed_ms,
        "picture": picture,
    })
}

pub(crate) fn frame_index(text: &str) -> Result<u32> {
    text.parse()
        .map_err(|_| format!("`{text}` is not a frame index").into())
}

pub(crate) fn point(value: &Value) -> Result<MarkerPoint> {
    let shares = value.as_array().filter(|pair| pair.len() == 2);
    let at = |index: usize| shares.and_then(|pair| pair[index].as_f64());
    let (Some(x), Some(y)) = (at(0), at(1)) else {
        return Err("a point is [x, y], each a share from 0 through 1".into());
    };
    Ok(MarkerPoint::new(x, y)?)
}

/// Write the marker of one retained frame. The command, `thrum mcp` and the tools page all come
/// here, so they give the same text.
pub(crate) fn mark(
    project_dir: &std::path::Path,
    take_hex: Option<&str>,
    label: Option<&str>,
    frame: Option<u32>,
    point: Option<MarkerPoint>,
) -> Result<Value> {
    let store = TakeStore::open_project(project_dir)?;
    let id = resolve_take_id(&store, take_hex, label)?;
    let take = store.open_take(id)?;
    let frame = one_frame(&take, frame)?;
    let marker = Marker::for_frame(&take, frame, point)?;
    Ok(json!({
        "marker": marker.to_string(),
        "take_id": id.to_hex(),
        "frame_index": frame,
        "tick": marker.tick,
        "fraction": marker.fraction,
        "point": marker.point.map(MarkerPoint::share),
    }))
}

pub(crate) fn resolve(project_dir: &std::path::Path, text: &str) -> Result<Value> {
    let marker: Marker = text.parse()?;
    let store = TakeStore::open_project(project_dir)?;
    let found = store.resolve(&marker)?;
    let mut frame = frame_to_json(&found.frame, &found.picture);
    if let PictureStatus::Available { reference } = &found.picture {
        frame["picture"]["path"] = store
            .picture_path(reference.hash)
            .display()
            .to_string()
            .into();
    }
    Ok(json!({
        "marker": marker.to_string(),
        "project_id": found.take.project_id.as_str(),
        "take": {
            "id": found.take.id.to_hex(),
            "label": found.take.label,
            "pinned": found.take.pinned,
            "build": found.take.build,
            "rule_set_identity": rule_set_to_hex(found.take.rule_set),
            "seed": found.take.seed,
            "start_tick": found.take.start_state.tick,
            "sequence": found.take.manifest.sequence,
        },
        "frame": frame,
        "point": found.point.map(|point| json!({
            "share": point.share,
            "pixel": point.pixel,
            "object": thing_at(&found.take.events, marker.point),
        })),
        "pointed": thing_at(&found.take.events, None),
    }))
}

/// Where in its picture a thing was pointed at, as shares of the width and height.
pub(crate) fn place(found: &Value) -> Option<MarkerPoint> {
    let share =
        |axis: usize| Some(found["pixel"][axis].as_f64()? / found["extent"][axis].as_f64()?);
    MarkerPoint::new(share(0)?, share(1)?).ok()
}

/// What the person pointed at, as a take keeps it. A marker with the same point names the thing.
pub(crate) fn thing_at(events: &[thrum_review::TakeEvent], point: Option<MarkerPoint>) -> Value {
    let told = events.iter().find(|event| event.kind == "pointed");
    let told = told.filter(|event| point.is_none() || place(&event.payload["what"]) == point);
    told.map_or(Value::Null, |event| event.payload["what"].clone())
}
