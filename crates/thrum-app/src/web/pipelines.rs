//! The pipelines of a page, compiled side by side and behind the game: [the script](pipelines.js) says how.
//!
//! A picture that lacks one is not submitted, and the page holds its last one until what it lacked is
//! compiled. A page that somebody looks at therefore shows its first picture as soon as that can be drawn. A
//! driver that counts pictures waits for [`all`] of them first.

use js_sys::Array;
use thrum_render::runtime::{PICTURE_ENCODERS, SubmissionLease};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

#[wasm_bindgen(module = "/src/web/pipelines.js")]
extern "C" {
    #[wasm_bindgen(js_name = installPipelines)]
    fn install_for(labels: Array);
    #[wasm_bindgen(js_name = beginPicture)]
    pub(super) fn begin_picture(every_pipeline_first: bool);
    /// The remaining surface and UI work cannot be thrown away.
    #[wasm_bindgen(js_name = sealPicture)]
    pub(super) fn seal_picture();
    /// Whether anything recorded since [`begin_picture`] lacks a pipeline.
    #[wasm_bindgen(js_name = pictureMisses)]
    pub(super) fn picture_misses() -> bool;
    #[wasm_bindgen(js_name = pictureLacks, catch)]
    fn lacks() -> Result<bool, JsValue>;
    /// Whether a picture that was not submitted still waits for a pipeline.
    #[wasm_bindgen(js_name = pictureWaits)]
    pub(super) fn picture_waits() -> bool;
    /// Say whether somebody plays. Until then compiling may use all the processors.
    #[wasm_bindgen(js_name = somebodyPlays)]
    pub(super) fn somebody_plays(now: bool);
    #[wasm_bindgen(js_name = pipelinesReady)]
    fn ready() -> Array;
    #[wasm_bindgen(js_name = everyPipeline, catch)]
    async fn every() -> Result<JsValue, JsValue>;
}

/// From now on this page's pipelines compile side by side.
pub(super) fn install() {
    install_for(PICTURE_ENCODERS.map(JsValue::from).into_iter().collect());
}

/// Whether what was recorded since [`begin_picture`] lacks a pipeline, which is then compiled first.
///
/// # Errors
/// Names the pipelines among them that the browser would not build.
pub(super) fn picture_lacks() -> Result<bool, String> {
    lacks().map_err(|error| {
        let error: js_sys::Error = error.into();
        error.message().into()
    })
}

/// How many of the pipelines that this page's pictures have waited for are ready, and how many there are.
pub(super) fn pipelines_ready() -> [u32; 2] {
    let counts = ready();
    [0, 1].map(|at| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a page has some hundred pipelines"
        )]
        let count = counts.get(at).as_f64().unwrap_or_default() as u32;
        count
    })
}

/// Return once every pipeline asked for so far is ready.
///
/// # Errors
/// Names those that the browser would not build.
pub(super) async fn all() -> Result<(), String> {
    let refused = Array::from(&every().await.unwrap_or_default());
    let refused: Vec<_> = refused.iter().filter_map(|line| line.as_string()).collect();
    if refused.is_empty() {
        Ok(())
    } else {
        Err(refused.join("\n"))
    }
}

/// Refuses the work of a tick that lacks a pipeline, so that it is asked for again.
pub(super) struct WholeTicks;

impl SubmissionLease for WholeTicks {
    fn permits_frame(&self) -> bool {
        // The web host decides whether to hold a picture or show a fallback.
        // Missing pipelines refuse the affected ticks separately.
        true
    }

    fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
        record(&|| !picture_misses());
    }
}
