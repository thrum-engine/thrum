//! Portable device observations carried beside an admitted input. Only the screen interprets them.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Observation {
    pub time: f64,
    /// Whose device it was, by their place at the machine. The window's own is 0.
    #[serde(default, skip_serializing_if = "is_first")]
    pub place: usize,
    pub event: ScreenEvent,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde lends the field it asks about"
)]
const fn is_first(place: &usize) -> bool {
    *place == 0
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(super) enum Contact {
    Pointer(u16),
    Touch(u64),
}

/// The layout uses whole pixels per point and point-space safe insets.
/// Keep these optional, alongside the draw that used them, so a replay
/// segment can start without the previous window's resize notification.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Layout {
    pub scale: u32,
    pub insets: [f32; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) enum ScreenEvent {
    Key(String, bool),
    Pad {
        connected: bool,
        buttons: u16,
        axes: [f32; 6],
    },
    Down(Contact, [f64; 2]),
    Move(Contact, [f64; 2]),
    Up(Contact, Option<[f64; 2]>),
    Cancel(Contact),
    Hover([f64; 2]),
    Scroll([f64; 2], [f64; 2]),
    /// Two fingers on a trackpad, with the pointer here, moved apart to so many times as far.
    Pinch([f64; 2], f64),
    Motion([f32; 2]),
    Captured(bool),
    Interrupted,
    // Older development recordings stored a host-sized control hash.
    Activate(u64),
    ClickLabel(String),
    ChooseKey(String),
    /// A control given a value by its label and the words for it.
    SetValue(String, String),
    /// Letters from a keyboard, for the field the player writes in.
    Typed(String),
    Viewport([f32; 2], [f32; 4]),
    Draw {
        dt: f32,
        alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<Layout>,
    },
    Submit,
    SubmitInterface,
    // Only the source of a frame's effects. The values themselves live
    // in the original admitted inputs and are never admitted from here.
    Queued {
        command: Option<usize>,
        replies: std::ops::Range<usize>,
        scene: bool,
        /// A switch request from `Pause`.
        pause: Option<bool>,
        /// A modal hold request.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold: Option<bool>,
    },
}

#[cfg(feature = "dev")]
pub(crate) mod hands;
