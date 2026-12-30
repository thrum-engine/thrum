//! Only the local replay picture lives on the display. The recording owns its cursor.
use super::interface::Display;
use crate::game::assets::Assets;
use serde_json::Value;
use std::time::Duration;

/// Opening a scope can change logical focus at submission, after paint.
/// Touch can hide its highlight while the button keeps keyboard focus.
pub(in crate::game) struct Painted {
    pub(in crate::game) list: thrum_ui::PaintList,
    pub(in crate::game) highlight: Option<u32>,
}

pub(crate) struct Screen {
    pub(in crate::game) assets: std::sync::Arc<Assets>,
    pub(in crate::game) display: Display,
    pub(in crate::game) extent: [u32; 2],
    pub(in crate::game) endpoint: Option<[u32; 2]>,
    pub(in crate::game) drew: bool,
    pub(in crate::game) recorded_draws: bool,
    pub(in crate::game) draft: Option<Painted>,
    pub(in crate::game) submitted: Option<Painted>,
    pub(in crate::game) now: Duration,
    pub(in crate::game) routes: Vec<Value>,
}
