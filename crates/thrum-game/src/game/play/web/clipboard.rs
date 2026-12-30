//! The clipboard request outlives the frame that made it. Only a
//! completion cell, private to that source, crosses the browser promise.

use js_sys::Reflect;
use std::rc::Rc;
use wasm_bindgen::JsValue;

/// Write text to the browser's clipboard through `navigator.clipboard.writeText`.
pub(in crate::game::play) fn copy_text(text: &str, result: Rc<std::cell::Cell<Option<bool>>>) {
    use wasm_bindgen::JsCast as _;
    let write = || -> Option<js_sys::Promise> {
        let window = web_sys::window()?;
        let clipboard = Reflect::get(
            &Reflect::get(&window, &"navigator".into()).ok()?,
            &"clipboard".into(),
        )
        .ok()?;
        let write = Reflect::get(&clipboard, &"writeText".into())
            .ok()?
            .dyn_into::<js_sys::Function>()
            .ok()?;
        write
            .call1(&clipboard, &JsValue::from_str(text))
            .ok()?
            .dyn_into::<js_sys::Promise>()
            .ok()
    };
    let Some(promise) = write() else {
        result.set(Some(false));
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let written = wasm_bindgen_futures::JsFuture::from(promise).await.is_ok();
        result.set(Some(written));
    });
}
