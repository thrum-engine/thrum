//! Public macOS window shell entrypoints.

use super::{
    ActivationPolicy, App, Config, Duration, EventLoop, EventLoopBuilderExtMacOS, ExtentWindow,
    RunMode, TimingPolicy, TransitionArm, UserEvent, WindowDisplayOptions, WindowExtentCapture,
    WindowGame, WindowQualification, WindowTransitionProof, background, frame_limit, prints_report,
    qualification, rate_check,
};

/// Run `game` in one window until it closes, then print the frames report.
/// Setting `config.frames_variable` ends the run after that many frames present.
/// Setup, GPU and world failures are reported on standard error and exit with a nonzero status.
/// Open the frame profiler or set [`REPORT_VARIABLE`] to `1` to collect GPU timestamps.
///
/// # Panics
/// If the platform refuses to create the event loop, as on a second call in one process.
pub fn run<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with(config, RunMode::Ordinary, None, None, None, None, game);
}

/// Run the ordinary window with a caller-supplied control qualification observer.
/// # Panics
/// If the platform refuses to create the event loop.
pub fn run_with_qualification<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    observer: WindowQualification,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with_qualification_and_display(config, observer, None, game);
}

/// Run the control qualification observer with an optional display override.
/// # Panics
/// If the platform refuses to create the event loop.
pub fn run_with_qualification_and_display<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    observer: WindowQualification,
    display: Option<WindowDisplayOptions>,
    game: impl FnOnce() -> Result<G, E>,
) {
    let mode = if observer.refresh_measurement.is_some() {
        RunMode::Ordinary
    } else {
        RunMode::Bounded
    };
    run_with(config, mode, None, None, Some(observer), display, game);
}

/// Run the ordinary window and retain submitted images with their extent witnesses.
/// With a scripted capture, take a still on request until the window closes.
/// # Panics
/// If the platform refuses to create the event loop, as on a second call in one process.
pub fn run_with_extent_capture<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    capture: WindowExtentCapture,
    game: impl FnOnce() -> Result<G, E>,
) {
    let mode = if capture.scripted {
        RunMode::Ordinary
    } else {
        RunMode::Bounded
    };
    run_with(config, mode, Some(capture), None, None, None, game);
}

/// Run the ordinary window with a scripted resize and retain the frame records.
/// # Panics
/// If the platform refuses to create the event loop.
pub fn run_with_transition_proof<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    proof: WindowTransitionProof,
    display: Option<WindowDisplayOptions>,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with(
        config,
        RunMode::Bounded,
        None,
        Some(proof),
        None,
        display,
        game,
    );
}

/// Run `game` in one window until the person closes it. Closing the window is success. Setting
/// `config.frames_variable` bounds the run exactly as [`run`] does, for scripted checks, and
/// setting [`REPORT_VARIABLE`] to `1` prints the frames report over a bounded window of
/// recent samples at the end. Failures are reported on standard error and exit the process
/// with a nonzero status.
///
/// # Panics
/// If the platform refuses to create the event loop, as on a second call in one process.
pub fn run_until_closed<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with(
        config,
        RunMode::QuietUntilClosed,
        None,
        None,
        None,
        None,
        game,
    );
}

/// Cover the screen, draw for `length` once the game has settled, print every refresh that went
/// without a new picture, and close. The run fails when there was one. It takes the keyboard, so
/// somebody has to be there.
///
/// # Panics
/// If the platform refuses to create the event loop, as on a second call in one process.
pub fn run_full_screen_check<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    length: Duration,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with(
        config,
        RunMode::FullScreen(length),
        None,
        None,
        None,
        None,
        game,
    );
}

/// Run the window with a typed display override and optional qualification.
///
/// # Panics
/// If the platform refuses to create the event loop.
pub fn run_with_display<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    options: WindowDisplayOptions,
    game: impl FnOnce() -> Result<G, E>,
) {
    run_with(
        config,
        RunMode::Bounded,
        None,
        None,
        None,
        Some(options),
        game,
    );
}

#[expect(
    clippy::print_stdout,
    reason = "the bounded diagnostic reports its measured surface frame"
)]
#[expect(
    clippy::print_stderr,
    reason = "the diagnostic reports setup or GPU faults"
)]
fn run_with<G: WindowGame + 'static, E: std::error::Error>(
    config: Config,
    mode: RunMode,
    extent_capture: Option<WindowExtentCapture>,
    transition_proof: Option<WindowTransitionProof>,
    qualification: Option<WindowQualification>,
    display_options: Option<WindowDisplayOptions>,
    game: impl FnOnce() -> Result<G, E>,
) {
    crate::arguments::admit(&config, &[]);
    #[cfg(live_shaders)]
    let shaders = crate::engine_shaders::read();
    // This is the native shell process boundary. Read settings once before
    // starting AppKit, rather than reading the environment in the event/render paths.
    let mut leased = false;
    let inputs = std::env::vars_os().inspect(|(key, value)| {
        leased |= key == "THRUM_VIRTUAL_DISPLAY_ID" && !value.is_empty();
    });
    let options = background::LaunchOptions::from_vars(config.frames_variable, inputs);
    #[cfg(feature = "dev-link")]
    if options.tools.is_some() {
        eprintln!(
            "{}: the tools asked for this program off-screen, and it only opens a window. A scene \
             with a development link answers them.",
            config.name
        );
        std::process::exit(1);
    }
    let target_frames = match frame_limit(
        config.frames_variable,
        options.frames.as_deref(),
        !matches!(mode, RunMode::Bounded),
    ) {
        Ok(frames) => frames,
        Err(error) => {
            eprintln!("{}: {error}", config.name);
            std::process::exit(2);
        }
    };
    let unattended = options.unattended;
    if unattended
        && (matches!(mode, RunMode::FullScreen(_))
            || extent_capture
                .as_ref()
                .is_some_and(|capture| matches!(capture.window, ExtentWindow::Fullscreen))
            || transition_proof.as_ref().is_some_and(|proof| {
                matches!(
                    proof.arm,
                    TransitionArm::Fullscreen
                        | TransitionArm::OutputScaleFullscreen
                        | TransitionArm::OutputScaleMode
                )
            })
            || qualification
                .as_ref()
                .is_some_and(|proof| proof.refresh_measurement.is_some()))
    {
        eprintln!(
            "{}: fullscreen and physical-panel qualification require an attended launch (THRUM_BACKGROUND=0)",
            config.name
        );
        std::process::exit(2);
    }
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    if unattended {
        builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false)
            .with_default_menu(false);
    }
    let event_loop = builder.build().expect("macOS event loop");
    let placement = match background::Placement::resolve(&options) {
        Ok(placement) => placement,
        Err(error) => {
            eprintln!("{}: {error}", config.name);
            std::process::exit(2);
        }
    };
    let mut app = match game() {
        Ok(game) => App::new(
            config,
            event_loop.create_proxy(),
            target_frames,
            game,
            #[cfg(live_shaders)]
            shaders,
        ),
        Err(error) => {
            eprintln!("{}: {error}", config.name);
            std::process::exit(2);
        }
    };
    app.placement = placement;
    if let RunMode::FullScreen(length) = mode {
        let check = rate_check::RateCheck::new(length);
        app.run_deadline = Some(check.deadline());
        app.rate_check = Some(check);
    }
    if unattended && leased {
        app.schedule.wait_for_visibility();
    }
    app.extent_capture = extent_capture;
    app.transition_proof = transition_proof;
    app.qualification = qualification.map(qualification::Pan::new);
    app.display_options = display_options;
    app.params_path = options.params;
    let requested_report = options.report;
    app.timing_policy = if requested_report.as_deref() == Some("1") {
        TimingPolicy::Report
    } else {
        TimingPolicy::Profiler
    };
    if let Err(error) = event_loop.run_app(&mut app) {
        app.error = Some(format!("event loop: {error}"));
    }
    if app.closed_by_user && app.rate_check.is_some() {
        app.error = Some("the window was closed before the full-screen check ended".to_owned());
    }
    if app.closed_by_user && app.error.is_none() {
        app.error = Some(format!(
            "presentation cancelled after {}/{} requested frames",
            app.presented, app.target_frames
        ));
    }
    if let Some(pan) = &app.qualification
        && let Err(error) = pan.finish()
    {
        app.error = Some(error);
    }
    let mut result = app.error.take().map_or_else(
        || {
            app.qualification_report
                .take()
                .unwrap_or_else(|| app.finish())
        },
        Err,
    );
    if result.is_ok() {
        let mut account = app.refresh_account.lock().expect("refresh account lock");
        account.finish();
        if prints_report(mode, requested_report.as_deref()) {
            println!("{}", account.counts());
        }
        let account_output = app
            .qualification
            .as_ref()
            .map(|observer| &observer.options.output)
            .or_else(|| {
                app.transition_proof
                    .as_ref()
                    .filter(|proof| {
                        matches!(proof.arm, TransitionArm::Fullscreen | TransitionArm::Route)
                    })
                    .map(|proof| &proof.output)
            });
        if let Some(output) = account_output {
            if let Err(error) = account.write(output) {
                result = Err(format!("refresh account: {error}"));
            }
            if let Some(rate) = app.schedule.requested() {
                let record = serde_json::json!({
                    "preferred_hz": rate.preferred, "fixed": rate.fixed, "forced": rate.forced,
                });
                if let Err(error) =
                    std::fs::write(output.join("requested-frame-rate.json"), record.to_string())
                {
                    result = Err(format!("frame rate receipt: {error}"));
                }
            }
        }
    }
    if result.is_ok()
        && let Some(check) = &app.rate_check
    {
        let account = app.refresh_account.lock().expect("refresh account lock");
        result = check.report(&account, app.schedule.panel_hz(), app.surface_extent);
        if let Ok(report) = &result {
            println!("{report}");
        }
    }
    if let Some(observer) = &app.qualification
        && let Err(error) = qualification::record_samples(
            &observer.options,
            app.config.name,
            app.thermal_states,
            app.window_visibility.occlusions(),
            app.occluded,
            &app.samples,
        )
        && result.is_ok()
    {
        result = Err(error);
    }
    match result {
        Ok(report) => {
            if prints_report(mode, requested_report.as_deref()) {
                println!("{report}");
            }
        }
        Err(error) => {
            eprintln!("{}: {error}", app.config.name);
            drop(app);
            std::process::exit(1);
        }
    }
}
