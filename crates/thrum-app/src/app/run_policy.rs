//! Frame limits and reports for interactive windows and bounded qualification runs.

use std::time::Duration;

const DEFAULT_FRAMES: usize = 600;
const MAX_FRAMES: usize = 100_000;

#[derive(Clone, Copy)]
pub(super) enum RunMode {
    Ordinary,
    Bounded,
    QuietUntilClosed,
    /// Hold the whole screen for this long and account for every refresh.
    FullScreen(Duration),
}

/// The ordinary window and proofs print their reports. Starter windows report on request.
pub(super) fn prints_report(mode: RunMode, requested: Option<&str>) -> bool {
    !matches!(mode, RunMode::QuietUntilClosed | RunMode::FullScreen(_)) || requested == Some("1")
}

/// The run's presented-frame bound, or `None` to run until the window closes.
pub(super) fn frame_limit(
    variable: &str,
    value: Option<&str>,
    until_closed: bool,
) -> Result<Option<usize>, String> {
    if until_closed && value.is_none() {
        return Ok(None);
    }
    run_frames(variable, value).map(Some)
}

pub(super) fn run_frames(variable: &str, value: Option<&str>) -> Result<usize, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_FRAMES);
    };
    let frames = value
        .parse::<usize>()
        .map_err(|_| format!("{variable} must be a positive integer"))?;
    if !(1..=MAX_FRAMES).contains(&frames) {
        return Err(format!("{variable} must be between 1 and {MAX_FRAMES}"));
    }
    Ok(frames)
}

/// The likely cause when the display never asked for a frame, which the counters alone do not say.
pub(super) fn never_drawn_hint(presented: usize, display_link_callbacks: usize) -> &'static str {
    if presented == 0 && display_link_callbacks == 0 {
        "; the display never asked for a frame, so the window drew nothing. A locked or sleeping screen, or a \
         window on no display, does this; review frames offscreen with THRUM_CAPTURE_PNG instead"
    } else {
        ""
    }
}

/// The outcome of a run that presented no surface frame. A run until closed whose window
/// closed first ends normally, as closing is how it ends, whether the close came before the
/// first display callback or while the first frame was in flight. A bounded run, which never
/// sets `window_closed`, still fails.
pub(super) fn closed_without_frames(
    window_closed: bool,
    adapter: &str,
    callbacks: usize,
    display_link_callbacks: usize,
) -> Result<String, String> {
    if window_closed {
        Ok(format!(
            "adapter={adapter}; presented=0; callbacks={callbacks}; display_link_callbacks={display_link_callbacks}; the window closed before any surface frame was presented{}",
            never_drawn_hint(0, display_link_callbacks)
        ))
    } else {
        Err("no surface frames were presented".into())
    }
}
