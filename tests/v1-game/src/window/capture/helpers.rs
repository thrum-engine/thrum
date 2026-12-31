//! Scenario classifiers, report writing and capture helpers.

use super::*;

pub(super) fn is_motion_capture(scenario: &str) -> bool {
    weather_motion(scenario)
        || matches!(
            scenario,
            "exit-route"
                | "forest-route"
                | "forest-day"
                | "forest-rain"
                | "rain-shower"
                | "sprites-status"
                | "sprites-menu"
                | "sprites-sheets"
                | "sun-settle"
                | "sun-cut"
                | "sun-motion"
                | "exit-drift"
                | "content-edits"
                | "atmosphere-scrub"
                | "atmosphere-ground-pan"
        )
}

pub(super) fn weather_motion(scenario: &str) -> bool {
    matches!(
        scenario,
        "clouds-inspect"
            | "clouds-wind"
            | "clouds-cycle"
            | "clouds-light-cycle"
            | "clouds-life"
            | "clouds-life-fast"
    )
}

pub(super) fn capture_game(
    output: &Path,
    scenario: &str,
    capture_output: RuntimeCaptureOutput,
    menu_state: Option<&str>,
    start: super::super::CaptureStart,
) -> Result<
    (
        HostedGame<WindowGame>,
        Option<super::super::ContentPreviewCapture>,
    ),
    String,
> {
    let mut cooked = super::super::CaptureCooked::new(output, capture_output, start);
    let preview = (scenario == "content-edits").then(super::super::ContentPreviewCapture::default);
    cooked.preview.clone_from(&preview);
    let mut game = super::super::capture_game_with_route_limit(
        matches!(
            scenario,
            "clouds-route" | "exit-route" | "forest-route" | "forest-day" | "forest-rain"
        ),
        Some(cooked),
    )?;
    if scenario == "sprites-menu" {
        game.0.menu = Some(menu::setup(menu_state)?);
        game.0.interface_text = Some(crate::InterfaceText::Menu);
    }
    Ok((game, preview))
}

pub(super) fn write_runtime_report(
    output: &Path,
    mut result: Value,
    driver: &Offscreen<HostedGame<WindowGame>>,
    capabilities: &DeviceContext,
    admission: &admission::Admission,
    parity_checkpoint: bool,
) -> Result<(), String> {
    result["resolved_ambient_occlusion"] =
        ambient_selection(driver.host().ambient_occlusion_selection());
    result["resolved_global_illumination"] = crate::ambient_occlusion::global_illumination_report(
        driver.host().global_illumination_selection(),
    );
    result["resolved_reflections"] =
        crate::ambient_occlusion::reflections_report(driver.host().reflections_selection());
    result["admission_policy"] = json!(admission.policy);
    result["admission_waits"] = json!(admission.waits);
    result["admission_skipped_opportunities"] = json!(admission.skipped);
    result["admission_diagnostic"] = admission.diagnostic();
    result["max_sampled_textures_per_shader_stage"] =
        json!(capabilities.limits().max_sampled_textures_per_shader_stage);
    let setup = crate::selected_setup()?;
    result["diagnostic_clouds"] = json!(setup.diagnostic_clouds);
    if let Some(layer) = driver.host().cloud_sky_products()
        && layer.local_volumes
        && layer.submitted_frames > 0
    {
        result["far_form"] = json!(thrum_clouds::far_form());
        result["form_digest"] = json!(crate::clouds::form_digest());
        result["cloud_layer_extent"] = json!(layer.active_extent);
        result["cloud_trace_stride"] = json!(layer.trace_stride);
        result["cloud_refresh_stride"] = json!(layer.refresh_stride);
    }
    if let Some(stats) = &driver.game().0.vegetation_content
        && let Ok(stats) = stats.lock()
    {
        result["vegetation"] = crate::vegetation::report_with_extras(
            &stats,
            driver.host().scene_camera().map(crate::SceneCamera::eye),
            driver.host().camera_orientation(),
            driver.host().source().vegetation_water.as_ref(),
            driver.host().source().vegetation_wind.as_ref(),
        );
    }
    if setup.clouds != crate::CloudSelection::Off {
        if let Some(report) = driver
            .host()
            .cloud_input()
            .and_then(thrum_clouds::WeatherInput::front_report)
        {
            result["cloud_layer_extent"] = json!(report.extent);
            result["cloud_front_quality"] = json!(report.quality);
            result["cloud_front_parcels"] = json!(report.parcels);
            result["cloud_front_upload_bytes"] = json!(report.upload_bytes);
        }
        result["cloud_selection"] = json!({
            "mode": format!("{:?}", setup.clouds),
            "coverage": setup.cloud_weather.coverage,
            "kind": setup.cloud_weather.kind,
            "initial_time": setup.cloud_initial_time,
            "time_scale": setup.cloud_weather.time_scale,
            "wind": setup.cloud_weather.wind,
            "resource_bytes": driver.host().cloud_resource_bytes(),
            "heaped": driver.host().cloud_input().and_then(crate::clouds::heaped_report),
        });
    }
    if parity_checkpoint {
        let host = driver.host();
        result["renderer_signature"] = json!({
            "shader": host.scene_shader_source(),
            "graph": format!("{:?}", host.scene_graph().map_err(|err| err.to_string())?),
        });
    }
    let (scene_kind, present_target_bytes, storage) = driver.scene_storage();
    if scene_kind == thrum_render::runtime::SceneKind::TwoD {
        result["scene_kind"] = json!("TwoD");
        result["scene_pass_names"] = json!(
            driver
                .scene_pass_names()
                .map_err(|error| error.to_string())?
        );
        result["present_target_bytes"] = json!(present_target_bytes);
        result["storage"] = json!(storage);
        if let Some(stats) = driver.host().source().sprite_sheet_stats()
            && let Ok(stats) = stats.lock()
        {
            result["cooked_sheets"] = json!({
                "drawn": stats.drawn,
                "errors": stats.errors,
                "swaps": stats.swaps.iter().map(|swap| json!({
                    "generation": swap.generation,
                    "uploaded_bytes": swap.uploaded_bytes,
                    "upload_frames": swap.upload_frames,
                })).collect::<Vec<_>>(),
            });
        }
    }
    if let Some(declined) = capabilities.preferred_recipe_declined() {
        result["preferred_recipe_declined"] = json!(format!("{declined:?}"));
    }
    if !capabilities.hardware().is_empty() {
        result["hardware"] = json!(
            capabilities
                .hardware()
                .iter()
                .map(|entry| json!({
                    "name": entry.request.feature.name(), "required": entry.request.required,
                    "enabled": entry.declined.is_none(), "declined": entry.declined,
                }))
                .collect::<Vec<_>>()
        );
    }
    let reconstruction = driver.host().reconstruction();
    result["reconstruction"] = json!(format!("{reconstruction:?}"));
    if reconstruction == thrum_render::synthetic::Reconstruction::MetalFx {
        result["exposure_path"] = json!("exposure-texture");
    }
    if let Some(provider) = driver.host().native_provider_report() {
        result["native_provider"] = json!(format!("{provider:?}"));
    }
    if let Some(native) = driver.native_witness_report() {
        result["native_witness"] = json!({"selection":format!("{:?}",native.selection),"encoded":native.encoded,"submitted":native.submitted,"discarded":native.discarded,"resets":native.resets,"completed":native.completed,"resident_bytes":native.resident_bytes});
    }
    std::fs::write(
        output.join("runtime.json"),
        serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

pub(super) fn relative_ns(origin: Instant, stamp: Instant) -> i128 {
    if stamp >= origin {
        i128::try_from(stamp.duration_since(origin).as_nanos())
            .expect("bounded session time fits i128")
    } else {
        -i128::try_from(origin.duration_since(stamp).as_nanos())
            .expect("bounded warmup time fits i128")
    }
}

pub(super) fn enable_stage_capture<G: Game>(
    driver: &mut Offscreen<G>,
    session: u64,
    source: CaptureSource,
) -> Result<(), String> {
    let bytes_per_pixel = if source == CaptureSource::Sdr {
        4_u64
    } else {
        8
    };
    let image_bytes =
        u64::from(driver.output().width()) * u64::from(driver.output().height()) * bytes_per_pixel;
    let allowance = 1024 * 1024 * 1024;
    let capacity = (allowance / image_bytes).saturating_sub(7);
    let requested = if source == CaptureSource::Sdr { 96 } else { 32 };
    let cpu_buffers = usize::try_from(capacity.min(requested)).map_err(|e| e.to_string())?;
    driver
        .enable_capture_from(
            session,
            thrum_render::runtime::CaptureLimits {
                staging_slots: 6,
                cpu_buffers,
                byte_allowance: allowance,
            },
            source,
        )
        .map_err(String::from)
}

pub(super) fn reset_native_capture<G: Game>(driver: &mut Offscreen<G>) {
    // Warmup has a variable submission count. Begin the labelled diagnostic at
    // a reset-relative phase without changing the ordinary scene capture path.
    if driver.native_witness_report().is_some() {
        driver.invalidate_history();
    }
}

pub(super) async fn metal_device(
    instance: &wgpu::Instance,
    generation: u64,
    hardware: &[super::super::HardwareRequest],
    prefer_apple_tile_with: &[super::super::HardwareFeature],
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue, DeviceContext), String> {
    let OpenedDevice {
        adapter,
        device,
        queue,
        mut capabilities,
        ..
    } = DeviceRecipe {
        generation,
        hardware,
        ..Default::default()
    }
    .open(instance, None)
    .await
    .map_err(|error| error.to_string())?;
    if prefer_apple_tile_with
        .iter()
        .any(|&feature| capabilities.hardware_enabled(feature))
    {
        capabilities =
            capabilities.with_preferred_recipe(thrum_render::capabilities::Recipe::AppleTile);
    }
    Ok((adapter, device, queue, capabilities))
}

pub(super) fn metal_instance() -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::METAL;
    wgpu::Instance::new(descriptor)
}

pub(super) const SUNSET_START_HOURS: f32 = 17.45;

pub(super) fn lighting_edits(
    driver: &mut Offscreen<HostedGame<WindowGame>>,
    scenario: &str,
    scenario_time: Duration,
    view_cut: &mut bool,
    trace: &mut Trace,
    origin: Instant,
    haze_take: Option<HazeTake>,
) -> Result<(), String> {
    if scenario == "sun-cut" {
        let phase = scenario_time.as_secs_f64();
        let (yaw, cut) = if phase >= 2.5 && !*view_cut {
            *view_cut = true;
            (-50.0_f32, true)
        } else if (1.0..2.5).contains(&phase) {
            (42.0_f32, false)
        } else {
            return Ok(());
        };
        let host = driver.host_mut();
        if (host.camera_orientation()[1] - yaw.to_radians()).abs() > 1e-6 {
            host.set_camera_yaw(yaw.to_radians())?;
            if cut {
                host.invalidate_history();
            }
            trace
                .controls
                .push(json!({"kind":if cut {"sun-cut"} else {"sun-snap"},
                "scenario_ns":scenario_time.as_nanos(),"accepted_ns":origin.elapsed().as_nanos(),
                "yaw_degrees":yaw}));
        }
        return Ok(());
    }
    if scenario == "sun-set" {
        let progress = (scenario_time.as_secs_f32() / 4.0).clamp(0.0, 1.0);
        let solar = SUNSET_START_HOURS + 0.65 * progress;
        let host = driver.host_mut();
        crate::host::scrub_haze_sun(host, solar / 24.0)?;
        trace.controls.push(
            json!({"kind":"sun-set","scenario_ns":scenario_time.as_nanos(),
            "accepted_ns":origin.elapsed().as_nanos(),"solar_hours":crate::host::time_of_day(host) * 24.0}),
        );
        return Ok(());
    }
    if matches!(scenario, "atmosphere-scrub" | "atmosphere-ground-pan") {
        let t = scenario_time.as_secs_f32();
        if let Some(take) = haze_take {
            let pose = take.at(t);
            let host = driver.host_mut();
            crate::host::set_haze_eye(host, pose.eye, pose.cut)?;
            crate::host::scrub_haze_sun(host, pose.solar_hours / 24.0)?;
            host.set_camera_yaw(pose.yaw_degrees.to_radians())?;
            trace.controls.push(
                json!({"kind": "haze", "scenario_ns": scenario_time.as_nanos(), "pose": pose}),
            );
            return Ok(());
        }
        let (solar, yaw) = if scenario == "atmosphere-scrub" {
            let progress = ((t - 1.0) / 8.0).clamp(0.0, 1.0);
            (
                5.0 + 19.0 * progress,
                -45.0 + 22.5 * (std::f32::consts::TAU * progress).sin(),
            )
        } else {
            let progress = ((t - 1.0) / 5.0).clamp(0.0, 1.0);
            (17.4 + 0.4 * progress, -110.0 + 40.0 * progress)
        };
        let host = driver.host_mut();
        host.set_time_of_day(solar / 24.0)?;
        host.set_camera_yaw(yaw.to_radians())?;
        trace.controls.push(
            json!({"kind":scenario,"scenario_ns":scenario_time.as_nanos(),
            "accepted_ns":origin.elapsed().as_nanos(),"solar_hours":host.time_of_day()*24.0,
            "yaw_degrees":host.camera_orientation()[1].to_degrees()}),
        );
        return Ok(());
    }
    let t = scenario_time.as_secs_f64();
    let solar = if scenario == "clouds-dusk" && t >= 1.0 {
        let elevation = 3.0 - 21.0 * ((t - 1.0) / 12.0).clamp(0.0, 1.0);
        let hour_angle = (elevation.to_radians().sin() * std::f64::consts::SQRT_2).acos();
        Some(12.0 + hour_angle.to_degrees() / 15.0)
    } else if scenario == "reconstruction-scrub" && t >= 1.0 {
        Some(6.0 + 12.0 * ((t - 1.0) / 2.0).clamp(0.0, 1.0))
    } else {
        None
    };
    if let Some(solar) = solar {
        driver
            .parameters(&json!({"sky.solar_time":solar}).to_string())
            .map_err(|error| error.to_string())?;
        trace.controls.push(json!({"kind":"solar-scrub","scenario_ns":scenario_time.as_nanos(),"accepted_ns":origin.elapsed().as_nanos(),"solar_hours":solar}));
    }
    Ok(())
}

pub(super) fn drain_fixed<G: Game>(
    driver: &mut Offscreen<G>,
    trace: &mut Trace,
    writer: Option<&ImageWriter>,
    origin: Instant,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let expected = trace
        .opportunities
        .iter()
        .filter(|row| row["submitted"] == true)
        .count();
    while trace.images.len() < expected {
        trace.drain(driver, writer, origin, true)?;
        if Instant::now() >= deadline {
            return Err("fixed sample readback deadline".to_owned());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

pub(super) fn sprite_motion(scenario: &str) -> bool {
    matches!(
        scenario,
        "sprites-field" | "sprites-scroll" | "sprites-sheets"
    )
}

pub(super) fn held_sample(scenario: &str) -> bool {
    matches!(scenario, "clouds-still" | "checkpoint")
}

pub(super) fn scenario_bounds(
    scenario: &str,
    recovery: super::super::NativeRecovery,
) -> (f64, f64, f64) {
    if recovery != super::super::NativeRecovery::Disabled {
        return (24.0, 20.0, 3.0);
    }
    match scenario {
        "rain-shower" => (20.5, 19.0, 18.5),
        "rain-cost" => (6.5, 5.0, 4.5),
        "sprites-field-cost" => (11.5, 10.0, 10.0),
        "sprites-status" => (6.75, 5.75, 5.75),
        "sprites-menu" => (4.9, 4.4, 4.2),
        "sprites-scroll" => (5.5, 4.75, 4.25),
        "sprites-sheets" => (7.25, 6.25, 6.0),
        "clouds-drift" => (22.5, 22.0, 21.0),
        "clouds-wind" => (22.5, 22.0, 22.0),
        "clouds-cycle" | "clouds-life" => (244.0, 243.0, 243.0),
        "clouds-light-cycle" => (126.0, 125.0, 125.0),
        "clouds-life-fast" => (48.0, 47.0, 47.0),
        "clouds-dusk" => (14.5, 14.0, f64::INFINITY),
        "clouds-route" => (34.5, 0.0, f64::INFINITY),
        "exit-route" | "forest-route" => (32.0, 0.0, f64::INFINITY),
        "forest-day" | "forest-rain" => (20.0, 0.0, f64::INFINITY),
        "sun-settle" | "sun-cut" | "sun-motion" => (5.0, 4.0, 4.0),
        "exit-drift" | "sprites-field" => (25.0, 23.0, 23.0),
        "content-edits" => (13.0, 12.0, 12.0),
        "atmosphere-scrub" => (11.0, 10.0, 0.0),
        "atmosphere-ground-pan" => (8.0, 7.0, 0.0),
        "route" => (8.4, 8.0, f64::INFINITY),
        _ => (6.0, 4.0, 3.0),
    }
}

pub(super) fn capture_extent() -> Result<[u32; 2], String> {
    let Ok(value) = crate::content::launch_value("THRUM_CAPTURE_EXTENT") else {
        return Ok([1920, 1080]);
    };
    let (width, height) = value
        .split_once(',')
        .ok_or("capture extent must be width,height")?;
    let extent = [
        width.parse::<u32>().map_err(|e| e.to_string())?,
        height.parse::<u32>().map_err(|e| e.to_string())?,
    ];
    if extent.iter().any(|n| !(2..=4096).contains(n) || n % 2 != 0) {
        return Err("capture extent must be even dimensions in 2..4096".into());
    }
    Ok(extent)
}

pub(crate) fn prepare_route(
    host: &mut crate::host::Runtime,
    content: Option<std::sync::Arc<std::sync::Mutex<thrum_asset_gpu::CookedStats>>>,
    text: &str,
    render_extent: [u32; 2],
    gpu: &thrum_app::Gpu<'_>,
    cloud_capture: bool,
    report_folder: Option<&Path>,
) -> Result<Duration, String> {
    let camera = host
        .scene_camera()
        .ok_or("routed capture needs the cooked valley camera")?;
    let tick_hz = thrum_core::ClockConfig::default().tick_hz.get();
    let route = if cloud_capture
        || host.source().forest.is_some()
        || crate::selected_setup()?.content == crate::GameContent::Exit
    {
        crate::CameraRoute::parse_long_capture(text, camera, tick_hz)
            .map_err(|error| error.to_string())
    } else {
        crate::CameraRoute::parse(text, camera, tick_hz)
    }?;
    if route.render_extent != render_extent {
        return Err("runtime route extent differs from the prepared game grid".to_owned());
    }
    if cloud_capture && crate::selected_setup()?.clouds != crate::CloudSelection::Off {
        host.set_scene_camera(camera.at_route_key(route.keys[0])?)?;
    }
    let stats = content.ok_or("routed capture needs cooked content")?;
    // The native provider retains the ordinary presentation contract during
    // preparation too. Use an engine texture as the headless surface consumer;
    // never submit native work without its prepared presenter.
    let preparation_output = host.native_provider_report().map(|_| {
        gpu.device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("native route preparation virtual surface"),
                size: wgpu::Extent3d {
                    width: gpu.surface.extent[0],
                    height: gpu.surface.extent[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: gpu.surface.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    });
    host.world_mut().pause()?;
    let preload = Instant::now();
    let generation = if let Some(view) = &preparation_output {
        thrum_asset_gpu::await_drawn_on_surface(
            host,
            &stats,
            thrum_asset_gpu::Drawn::Any,
            &thrum_render::runtime::SurfaceOutput {
                view,
                extent: gpu.surface.extent,
            },
        )?
    } else {
        thrum_asset_gpu::await_drawn(host, &stats, thrum_asset_gpu::Drawn::Any)?
    };
    if generation != route.cooked_generation {
        return Err("routed capture generation mismatch".to_owned());
    }
    if let Some(detail) = host
        .source()
        .forest
        .as_ref()
        .and_then(|forest| forest.detail.clone())
    {
        use thrum_asset_gpu::{AwaitDrawnError, Drawn, Progress};
        thrum_asset_gpu::await_content(
            Drawn::Generation(generation),
            || match &preparation_output {
                Some(view) => thrum_asset_gpu::draw_surface_endpoint(
                    host,
                    &thrum_render::runtime::SurfaceOutput {
                        view,
                        extent: gpu.surface.extent,
                    },
                ),
                None => thrum_asset_gpu::draw_endpoint(host),
            },
            || match crate::forest_terrain::LoadedForest::detail_ready(&detail) {
                Ok(true) => Ok(Progress::Drawn(generation)),
                Ok(false) => Ok(Progress::Waiting {
                    staged: Some(generation),
                    drawn: None,
                }),
                Err(error) => Err(AwaitDrawnError::Content(vec![error])),
            },
        )?;
    }
    if let Some(folder) = report_folder
        && let Some(forest) = &host.source().forest
    {
        let mut record = forest
            .draw()
            .ok_or("forest preload did not submit the pinned set")?;
        record["elapsed_ns"] = json!(preload.elapsed().as_nanos());
        std::fs::write(folder.join("terrain-preload.json"), record.to_string())
            .map_err(|error| error.to_string())?;
    }
    if let Some(output) = report_folder {
        let stats = stats
            .lock()
            .map_err(|_| "routed capture content observations poisoned")?;
        let report = json!({
            "generation": generation,
            "recipe": format!("{:?}", stats.recipe),
            "requested_path": format!("{:?}", stats.requested_draw_path),
            "resolved_path": format!("{:?}", stats.draw_path),
            "fallback": stats.draw_fallback,
            "mesh_stage_draws": stats.mesh_stage_draws,
            "indexed_indirect_draws": stats.indexed_indirect_draws,
            "mesh_stage_exclusions": stats.mesh_stage_exclusions,
        });
        std::fs::write(output.join("cooked-path.json"), report.to_string())
            .map_err(|error| error.to_string())?;
    }
    host.world_mut().resume(Duration::ZERO)?;
    let mut elapsed = Duration::ZERO;
    while host.world().tick() < route.origin_tick - 1 {
        elapsed = Duration::from_secs_f64(host.route_step_ms(0.5) / 1000.0);
        host.drive(elapsed, None)
            .map_err(|error| error.to_string())?;
    }
    host.world_mut().pause()?;
    host.set_camera_route(route)?;
    Ok(elapsed)
}

pub(super) fn apply_ray_tier<W, V>(
    host: &mut thrum_render::runtime::RenderWorld<W, V>,
    tier: usize,
) -> Result<(), String>
where
    W: FrameWorld,
    V: thrum_render::runtime::SceneSource<W::Page>,
{
    let governed_ray_knobs = [
        "Ambient occlusion extent",
        "Sun penumbra",
        "Sun penumbra rim rays",
    ];
    for knob in host.quality_knobs() {
        if governed_ray_knobs.contains(&knob.name.as_str())
            && let Some(steps) = knob.governor_steps
        {
            host.set_quality_knob(&knob.name, steps[tier])
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub(super) fn parse_ray_tier_schedule(governed: bool) -> Result<Vec<(usize, usize)>, String> {
    let Ok(raw) = crate::content::launch_value("THRUM_CAPTURE_RAY_TIER_SCHEDULE") else {
        return Ok(Vec::new());
    };
    if governed {
        return Err("THRUM_CAPTURE_RAY_TIER_SCHEDULE requires the governor off".into());
    }
    let mut schedule = Vec::new();
    for entry in raw.split(',').filter(|s| !s.trim().is_empty()) {
        let (frame, tier) = entry
            .trim()
            .split_once(':')
            .ok_or("THRUM_CAPTURE_RAY_TIER_SCHEDULE entries must be frame:tier")?;
        let frame = frame
            .parse::<usize>()
            .map_err(|_| "THRUM_CAPTURE_RAY_TIER_SCHEDULE frame must be an integer")?;
        let tier = tier
            .parse::<usize>()
            .ok()
            .filter(|tier| *tier <= 2)
            .ok_or("THRUM_CAPTURE_RAY_TIER_SCHEDULE tier must be 0, 1, or 2")?;
        schedule.push((frame, tier));
    }
    schedule.sort_by_key(|&(frame, _)| frame);
    Ok(schedule)
}

pub(super) fn read_u32_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    staging: &wgpu::Buffer,
) -> Result<u32, String> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cloud rejected count copy"),
    });
    encoder.copy_buffer_to_buffer(source, 0, staging, 0, 4);
    queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    receiver
        .recv()
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    let bytes = slice
        .get_mapped_range()
        .map_err(|error| error.to_string())?;
    let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    drop(bytes);
    staging.unmap();
    Ok(value)
}
