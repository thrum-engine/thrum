//! A tool asks for pixels of real pictures, over its link, and is told what the game put there.
#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_what_drew_it_in_2d() -> metal::Outcome {
    metal::flat()
}

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_what_drew_it_in_3d() -> metal::Outcome {
    metal::solid()
}

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_the_tree_of_a_wood() -> metal::Outcome {
    metal::wood()
}

#[cfg(target_os = "macos")]
#[test]
fn a_picture_that_a_save_puts_off_is_answered_with_one_of_the_new_code() -> metal::Outcome {
    metal::saves()
}

#[cfg(target_os = "macos")]
#[test]
fn an_old_pixel_reply_keeps_the_current_lookup() -> metal::Outcome {
    metal::pick_identity()
}
