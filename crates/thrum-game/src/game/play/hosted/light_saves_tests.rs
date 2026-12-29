//! Every light that a game may name at the start, brought into the running game by a save, changed by
//! one and taken back by one. After each the picture is the one that the saved game starts with.
#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
#[test]
fn a_save_changes_the_sky_of_a_running_game_on_metal() -> metal::Outcome {
    metal::sky()
}

#[cfg(target_os = "macos")]
#[test]
fn a_save_brings_and_changes_and_clears_the_weather_of_a_running_game_on_metal() -> metal::Outcome {
    metal::weather()
}

#[cfg(target_os = "macos")]
#[test]
fn a_save_moves_and_clears_the_sea_of_cloud_below_a_running_game_on_metal() -> metal::Outcome {
    metal::sea_of_cloud()
}

#[cfg(target_os = "macos")]
#[test]
fn a_save_changes_what_the_ground_of_a_running_game_is_made_of_on_metal() -> metal::Outcome {
    metal::ground()
}

#[cfg(target_os = "macos")]
#[test]
fn a_save_changes_the_look_of_a_running_game_on_metal() -> metal::Outcome {
    metal::look()
}

#[cfg(target_os = "macos")]
#[test]
fn a_save_changes_the_lighting_of_a_running_2d_game_on_metal() -> metal::Outcome {
    metal::flat()
}

#[cfg(target_os = "macos")]
#[test]
fn two_players_see_their_own_half_of_a_2d_and_a_3d_window() -> metal::Outcome {
    metal::split()
}

#[cfg(target_os = "macos")]
#[test]
fn a_paused_view_sleeps_until_screen_time_input_or_pipelines_need_a_picture_on_metal()
-> metal::Outcome {
    metal::idle()
}

#[cfg(target_os = "macos")]
#[test]
fn a_shader_save_cannot_claim_an_unused_slot_before_a_code_save_on_metal() -> metal::Outcome {
    metal::shader_slots()
}

#[cfg(target_os = "macos")]
#[test]
fn a_refused_candidate_keeps_the_session_recording_and_pixels_then_retries_on_metal()
-> metal::Outcome {
    metal::rejected_assembly()
}

#[cfg(target_os = "macos")]
#[test]
fn a_rules_trip_leaves_the_previous_page_live_until_a_whole_tick_arrives_on_metal() -> metal::Outcome
{
    metal::working()
}

#[cfg(target_os = "macos")]
#[test]
fn an_in_world_camera_only_renders_while_its_screen_is_visible_on_metal() -> metal::Outcome {
    metal::monitor()
}
