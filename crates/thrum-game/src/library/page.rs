//! Values the development and validation pages supply to a browser build.
//! Read on demand. A content edit can replace the files without replacing the page.

fn text(key: &str) -> Option<String> {
    js_sys::Reflect::get(web_sys::window()?.as_ref(), &key.into())
        .ok()?
        .as_string()
}

pub(crate) fn content() -> Option<String> {
    text("thrumContent")
}

pub(crate) fn rules_pass() -> Option<String> {
    text("thrumRulesPass")
}

pub(crate) fn shaders() -> Option<String> {
    text("thrumShaders")
}

pub(crate) fn effects() -> Option<String> {
    text("thrumEffects")
}

pub(crate) fn navigation() -> Option<serde_json::Value> {
    serde_json::from_str(&text("thrumNavigation")?).ok()
}
