//! Comprehensive weather test battery built on the public Thrum SDK.
//!
//! Select a scenario with `--thrum-scene 'Battery(mode: 6, view: 0, phase: 1)'`, a quality preset
//! with `THRUM_LOOK_PRESET=standard|balanced|performance|ultra`, and an optional weather detail
//! override with `THRUM_WEATHER_DETAIL=low|medium|high|ultra`.

#[cfg(feature = "play")]
fn main() -> thrum::Result {
    let preset = std::env::var("THRUM_LOOK_PRESET").unwrap_or_default();
    let explicit_detail = std::env::var("THRUM_WEATHER_DETAIL").ok().and_then(|raw| {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" => Some(thrum::WeatherDetail::Low),
            "medium" => Some(thrum::WeatherDetail::Medium),
            "high" => Some(thrum::WeatherDetail::High),
            "ultra" => Some(thrum::WeatherDetail::Ultra),
            _ => None,
        }
    });
    let mut look = weather_battery::look_for_preset(
        &preset,
        explicit_detail.unwrap_or(thrum::WeatherDetail::High),
    );
    if let Some(detail) = explicit_detail {
        look = look.weather(detail);
    }
    weather_battery::game_with_look(look).run()
}

#[cfg(not(feature = "play"))]
fn main() {}
