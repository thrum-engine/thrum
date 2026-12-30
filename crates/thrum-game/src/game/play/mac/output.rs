//! Offscreen frame delivery shared by measurements, pictures, films,
//! and development sessions.

use super::super::hosted::live::LiveHost;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use thrum_app::offscreen::Offscreen;

/// Lay the interface out as a window on a display of this density does.
#[cfg_attr(
    not(thrum_ui),
    expect(
        unused_variables,
        clippy::unnecessary_wraps,
        reason = "a game without an interface looks the same at any density"
    )
)]
pub(super) fn at_density(
    offscreen: &mut Offscreen<LiveHost>,
    extent: [u32; 2],
    density: Option<f64>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(thrum_ui)]
    if let Some(density) = density {
        offscreen.interface_output(thrum_app::OutputMetrics {
            extent,
            density,
            insets: [0.0; 4],
        })?;
    }
    Ok(())
}

/// Write a shot's picture at its path, read from the folder the game runs in, making the folders
/// it needs. A path that cannot be written is named whole, with the system's reason.
pub(super) fn write_picture(file: &Path, png: &[u8]) -> Result<(), String> {
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let refused =
        |error: std::io::Error| format!("thrum shot could not write {}: {error}", file.display());
    // The write's own error names what is wrong with the path, such as a file where a folder
    // should be, so a folder that cannot be made is left for it to report.
    if let Some(folder) = file.parent() {
        let _made = std::fs::create_dir_all(folder);
    }
    std::fs::write(&file, png).map_err(refused)
}

/// Draw the same moment again until what it should show has loaded.
pub(in crate::game::play) fn settle(
    offscreen: &mut Offscreen<LiveHost>,
    now: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    while offscreen.host().world().waits() {
        offscreen.step_at(now)?;
        wait_frames(offscreen)?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

pub(in crate::game::play) fn wait_frames<G: thrum_app::Game>(
    offscreen: &mut Offscreen<G>,
) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    while offscreen.pending_frames() != 0 {
        offscreen.completed()?;
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the frame's GPU slot did not retire".into());
        }
        if offscreen.pending_frames() != 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}
