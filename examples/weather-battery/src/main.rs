//! Comprehensive weather test battery built on the public Thrum SDK.
//!
//! Select a scenario with `--thrum-scene 'Battery(mode: 6, view: 0, phase: 1)'` and a quality tier
//! with `THRUM_WEATHER_DETAIL=low|medium|high|ultra`.

#[cfg(feature = "play")]
fn main() -> thrum::Result {
    let detail = match std::env::var("THRUM_WEATHER_DETAIL")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "low" => thrum::WeatherDetail::Low,
        "medium" => thrum::WeatherDetail::Medium,
        "ultra" => thrum::WeatherDetail::Ultra,
        _ => thrum::WeatherDetail::High,
    };
    weather_battery::game_with_detail(detail).run()
}

#[cfg(not(feature = "play"))]
fn main() {}
