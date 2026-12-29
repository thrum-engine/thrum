use std::{
    io::{self, Read as _, Write as _},
    time::{Duration, Instant},
};

use thrum_app::offscreen::{Offscreen, open_device};
use thrum_render::capabilities::{DeviceContext, OpenedDevice};

use super::{LaunchOptions, LiveHost};
use crate::game::crew::Side;

/// Frames in which a still picture settles.
const REFINED: u32 = 96;
/// The wait between two frames of a paused game that has just been asked for something.
const BETWEEN: Duration = Duration::from_millis(12);
/// And of one that has long been left alone. A saved asset or shader shows within this time.
const RESTING: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) enum Comparison {
    #[default]
    Solo,
    First,
    Second(Box<SharedDevice>),
}

/// One device, submission queue, product pool and timestamp admission domain.
/// A second offscreen game owns its own renderer and history on these handles.
#[derive(Clone)]
pub(super) struct SharedDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
    capabilities: DeviceContext,
}

fn companion(shared: SharedDevice, input: impl io::Read) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    input.take(4 * 1024 * 1024).read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        // The other executable needs a different engine ABI and ran separately.
        return Ok(());
    }
    let peer: thrum_link::BesideLaunch = serde_json::from_slice(&bytes)?;
    let given = super::arguments::read(
        "beside",
        super::ARGUMENTS,
        &[super::TOOL],
        peer.arguments.into_iter().map(Into::into),
    )
    .map_err(|why| why.to_string())?;
    let mut options = LaunchOptions::of(given)?;
    if !matches!(options.crew_side, Some(Side::Second))
        || !options.dev_offscreen
        || options.dev_link.is_none()
        || options.check_candidate.is_some()
    {
        return Err("a comparison requires a second offscreen development session".into());
    }
    let game = super::host_dylib::load_game_library(&peer.library)?.game;
    game.check_beside(&peer.checked_host)?;
    options.try_shader_edits()?;
    options.comparison = Comparison::Second(Box::new(shared));
    super::launch_with_options(game, options)?;
    Ok(())
}

pub(super) fn run(
    game: LiveHost,
    options: &mut LaunchOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let extent = options.offscreen_extent();
    let density = options.shot_density;
    let first = matches!(options.comparison, Comparison::First);
    let shared = if let Comparison::Second(device) = std::mem::take(&mut options.comparison) {
        *device
    } else {
        let OpenedDevice {
            device,
            queue,
            capabilities,
            ..
        } = pollster::block_on(open_device(&game))?;
        SharedDevice {
            device,
            queue,
            capabilities,
        }
    };
    if matches!(options.crew_side, Some(Side::First)) && first {
        let peer = shared.clone();
        let _side = std::thread::Builder::new()
            .name("thrum-beside".into())
            .spawn(move || {
                if let Err(why) = companion(peer, io::stdin()) {
                    let _reported = writeln!(io::stderr().lock(), "second game: {why}");
                }
            })?;
    }
    let SharedDevice {
        device,
        queue,
        capabilities,
    } = shared;
    let rate = u64::from(game.rate());
    let mut output = Offscreen::new(game.still(), &device, &capabilities, &queue, extent)?;
    super::at_density(&mut output, extent, density)?;
    let step = Duration::from_nanos(1_000_000_000_u64.div_ceil(rate));
    let mut elapsed = Duration::ZERO;
    // Frames drawn since a tool last asked for something.
    let mut refined = 0;
    while output.host().world().dev_attached() {
        #[cfg(feature = "multiplayer")]
        let begun = Instant::now();
        let wished = output.host().world().wished_extent();
        if let Some(extent) = wished.filter(|wished| *wished != output.extent()) {
            output.resize(extent)?;
            super::at_density(&mut output, extent, density)?;
        }
        output.step_at(elapsed)?;
        if output.host().world().builds_up() {
            output.wait_for_slot()?;
            elapsed += step;
            continue;
        }
        output.finish_frames()?;
        output.host().world().send_picture();
        let asked = output.host().world().asked_pixel();
        if let Some(asked) = asked {
            asked.answer(&mut output, elapsed)?;
        }
        let world = output.host().world();
        if world.paused() && !world.tool_waits() {
            // A still picture grows better while nobody asks for it. Then it stays as it is, and
            // the graphics chip is free for the builds and games beside this one.
            let quiet = if refined > REFINED && !world.tool_works() {
                RESTING
            } else {
                BETWEEN
            };
            refined += 1;
            let waited = Instant::now();
            while world.hear_tools(quiet.saturating_sub(waited.elapsed()))? {
                refined = 0;
                // Requests that need no frame follow one another without one, but not for ever: a
                // tool can wait for something that only a frame changes.
                if world.tool_waits() || !world.paused() || waited.elapsed() >= BETWEEN {
                    break;
                }
            }
            // Keep host observations monotonic. Solo screen time comes only
            // from game ticks, independently of these input waits.
            elapsed += waited.elapsed();
        } else {
            if world.waits() {
                std::thread::sleep(Duration::from_millis(2));
            }
            // The others in a match go by the clock on the wall, and one that is slower falls behind them.
            #[cfg(feature = "multiplayer")]
            if output.host().world().in_match() {
                std::thread::sleep(step.saturating_sub(begun.elapsed()));
                elapsed += begun.elapsed();
                continue;
            }
            // Fixed virtual opportunities, independent of how fast the GPU retires.
            elapsed += step;
        }
    }
    Ok(())
}
