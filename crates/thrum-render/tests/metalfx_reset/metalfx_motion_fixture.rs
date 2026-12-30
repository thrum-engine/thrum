//! Translate a known high-contrast object diagonally on a fixed camera. The
//! reference supersamples the same current endpoint at four times the extent.
use crate::support;
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use std::time::Duration;
use thrum_core::sim::WorldAdvance;
use thrum_render::{
    capabilities::DeviceContext,
    extract::{ExtractReport, RenderExtractor, SourceTick},
    present::SurfaceProfile,
    runtime::{
        CaptureLimits, FrameConfig, FrameError, FrameWorld, RenderWorld, SceneFrame, SceneSource,
        SubmissionLease, SurfaceOutput,
    },
    synthetic::{
        CaptureSource, FrameLighting, MetalFxProbe, Reconstruction, SyntheticLight, SyntheticScene,
        SyntheticView,
    },
};
use thrum_test_support::readback;

const EDGE: usize = 64;
const FRAMES: u16 = 24;
/// Pictures of a still cube: one round of sample positions to settle in, and one to judge.
const HELD_FRAMES: u16 = 64;

struct World(u16);
impl FrameWorld for World {
    type Page = SourceTick;

    fn source(&self) -> SourceTick {
        SourceTick {
            epoch: 1,
            tick: u64::from(self.0),
            timeline: 1,
        }
    }
    fn has_current_page(&self) -> bool {
        true
    }
    fn is_threaded(&self) -> bool {
        false
    }
    fn advance(&mut self, now: Duration) -> Result<WorldAdvance, FrameError> {
        self.0 = u16::try_from(now.as_millis()).expect("bounded fixture tick");
        support::World.advance(now).map(|mut advance| {
            advance.tick = u64::from(self.0);
            advance
        })
    }
    fn publication(&mut self) -> Result<thrum_core::sim::WorldPublication<SourceTick>, FrameError> {
        let mut publication = support::World.publication()?;
        publication.id.tick = u64::from(self.0);
        publication.page = self.source();
        Ok(publication)
    }
    fn presentation_alpha_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn display_phase_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn is_interpolating(&self) -> bool {
        false
    }
    fn tick_due_time(&self) -> Option<Duration> {
        None
    }
}

struct Source {
    view: SyntheticView,
    /// Where the cube stands in every picture, or nothing for one that travels.
    held: Option<f64>,
}
impl SceneSource<SourceTick> for Source {
    fn extract(&self, into: &mut RenderExtractor, page: &SourceTick) -> ExtractReport {
        let travelled = f64::from(u16::try_from(page.tick).expect("fixture tick"));
        let phase = self.held.unwrap_or(travelled);
        into.extract(*page, [0.0; 3], |sink| {
            sink.push(
                0,
                1,
                1,
                [-0.65 + 0.054 * phase, 0.48 - 0.039 * phase, 0.5],
                0,
            );
        })
    }

    fn frame(
        &self,
        _: SourceTick,
        _: f32,
        _: [u32; 2],
        _: Option<FrameLighting>,
    ) -> Result<SceneFrame, FrameError> {
        Ok(SceneFrame {
            view: self.view,
            // A held cube is brighter than white, against the same dark sky.
            lighting: FrameLighting::Diagnostic(SyntheticLight {
                irradiance: [if self.held.is_some() { 12.0 } else { 4.0 }; 3],
                ..SyntheticLight::default()
            }),
        })
    }
}

fn arm(
    caps: &DeviceContext,
    queue: &wgpu::Queue,
    mode: Reconstruction,
    probe: MetalFxProbe,
    factor: u32,
    held: Option<f64>,
) -> Vec<Vec<u8>> {
    let mut scene = SyntheticScene::grid(1).expect("translating cube");
    if held.is_some() {
        scene.view = SyntheticView::perspective(
            [1.4, -1.1, -2.6],
            [-0.15, 0.1, 0.5],
            [0.0, 1.0, 0.0],
            0.5,
            1.0,
            0.1,
            50.0,
        )
        .expect("a camera on the cube");
    }
    scene.view = match mode {
        Reconstruction::MetalFx => scene.view.with_metalfx().with_metalfx_probe(probe),
        Reconstruction::Taau => scene.view.with_reconstruction(true),
        _ => scene.view,
    };
    let source = Source {
        view: scene.view,
        held,
    };
    let extent = [u32::try_from(EDGE).expect("fixture extent") * factor; 2];
    let frames = if held.is_some() { HELD_FRAMES } else { FRAMES };
    film(caps, queue, mode, scene, source, extent, frames)
}

/// So many pictures of a scene, drawn at the size they are shown, one tick apart.
pub(super) fn film(
    caps: &DeviceContext,
    queue: &wgpu::Queue,
    mode: Reconstruction,
    scene: SyntheticScene,
    source: impl SceneSource<SourceTick>,
    extent: [u32; 2],
    frames: u16,
) -> Vec<Vec<u8>> {
    let device = caps.site();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = support::drawable(device, format, extent);
    let surface = SurfaceOutput {
        view: &texture,
        extent,
    };
    let mut host = pollster::block_on(Box::pin(RenderWorld::new(
        caps,
        queue,
        FrameConfig {
            render_extent: extent,
            surface: Some(SurfaceProfile { format, extent }),
        },
        World(0),
        source,
        scene,
        1.0,
    )))
    .expect("prepared fixture");
    assert_eq!(host.reconstruction(), mode);
    host.enable_submitted_capture_from(0, CaptureLimits::default(), CaptureSource::Sdr)
        .expect("submitted SDR tap");
    (1..=frames)
        .map(|tick| {
            let report = host
                .drive(Duration::from_millis(u64::from(tick)), Some(&surface))
                .expect("fixture frame");
            assert!(report.surface_presented);
            thrum_test_support::wait::until("fixture image", Duration::from_secs(10), || {
                device.poll(wgpu::PollType::Poll).expect("poll fixture");
                drop(host.poll_completed().expect("completed fixture"));
                let image = host.try_submitted_image().expect("submitted image")?;
                let pixels = image.rgba.clone();
                host.recycle_submitted_image(image);
                Some(pixels)
            })
        })
        .collect()
}

/// The light the display gives off for a stored step, and the step that gives off that light.
pub(super) fn light(step: u8) -> f64 {
    let value = f64::from(step) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a mean of display light encodes to 0 to 255"
)]
fn step(light: f64) -> u8 {
    let value = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0).round() as u8
}

/// Each block of sixteen samples as one pixel giving off their mean light.
fn box_reference(image: &[u8]) -> Vec<u8> {
    const STRIDE: usize = 4;
    (0..EDGE * EDGE)
        .flat_map(|index| {
            let x = (index % EDGE) * STRIDE;
            let y = (index / EDGE) * STRIDE;
            (0..4).map(move |channel| {
                let total: f64 = (y..y + STRIDE)
                    .flat_map(|yy| {
                        (x..x + STRIDE)
                            .map(move |xx| light(image[(yy * EDGE * STRIDE + xx) * 4 + channel]))
                    })
                    .sum();
                step(total / 16.0)
            })
        })
        .collect()
}

/// The pixels, less the border, where the reference changes by more than the eye would miss.
fn on_edge(reference: &[u8], index: usize) -> bool {
    [index - 4, index + 4, index - EDGE * 4, index + EDGE * 4]
        .into_iter()
        .any(|at| {
            (0..3).any(|channel| reference[index + channel].abs_diff(reference[at + channel]) >= 8)
        })
}

/// The mean difference of two pictures on the reference's edges, in steps of the display.
fn mean_on_edges(a: &[u8], b: &[u8], reference: &[u8]) -> f64 {
    let (mut total, mut count) = (0_u32, 0_u32);
    for y in 1..EDGE - 1 {
        for x in 1..EDGE - 1 {
            let index = (y * EDGE + x) * 4;
            if on_edge(reference, index) {
                total += (0..3)
                    .map(|channel| u32::from(a[index + channel].abs_diff(b[index + channel])))
                    .sum::<u32>();
                count += 3;
            }
        }
    }
    f64::from(total) / f64::from(count)
}

pub(super) fn still_edges_are_smooth_and_stay_still() {
    let Some(opened) = thrum_test_support::open(
        "still edges",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Native,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let caps = opened
        .capabilities
        .with_recipe_override("apple-tile")
        .expect("Apple tile recipe");
    let held = |mode, factor| {
        arm(
            &caps,
            &opened.queue,
            mode,
            MetalFxProbe::None,
            factor,
            Some(9.3),
        )
    };
    let reference = box_reference(held(Reconstruction::Off, 4).last().expect("reference"));
    let rough = held(Reconstruction::Off, 1);
    let stepped = mean_on_edges(rough.last().expect("one sample"), &reference, &reference);
    for mode in [Reconstruction::Taau, Reconstruction::MetalFx] {
        let settled = &held(mode, 1)[usize::from(HELD_FRAMES / 2)..];
        let off = settled
            .iter()
            .map(|image| mean_on_edges(image, &reference, &reference))
            .sum::<f64>()
            / settled.len() as f64;
        let change = settled
            .windows(2)
            .map(|pair| mean_on_edges(&pair[0], &pair[1], &reference))
            .sum::<f64>()
            / (settled.len() - 1) as f64;
        writeln!(
            std::io::stdout().lock(),
            "{mode:?}: {off:.2} from the reference where one sample is {stepped:.2}, {change:.2} between pictures"
        )
        .expect("write target proof");
        assert!(
            off < 0.5 * stepped,
            "{mode:?} leaves edges stepped: {off:.2} of {stepped:.2}"
        );
        assert!(
            change < 1.5,
            "{mode:?} lets still edges shimmer: {change:.2}"
        );
    }
}

fn edge_error(output: &[Vec<u8>], reference: &[Vec<u8>], mask: &[Vec<u8>]) -> u64 {
    let mut total = 0;
    for ((actual, expected), edges) in output.iter().zip(reference).zip(mask).skip(4) {
        for y in 1..EDGE - 1 {
            for x in 1..EDGE - 1 {
                let index = (y * EDGE + x) * 4;
                if !on_edge(edges, index) {
                    continue;
                }
                total += (0..3)
                    .map(|channel| {
                        u64::from(actual[index + channel].abs_diff(expected[index + channel]))
                    })
                    .sum::<u64>();
            }
        }
    }
    total
}

pub(super) fn metalfx_motion_and_jitter_signs_match_translating_edges() {
    let Some(opened) = thrum_test_support::open(
        "MetalFX motion and jitter",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Native,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let caps = opened
        .capabilities
        .with_recipe_override("apple-tile")
        .expect("Apple tile recipe");
    let reference: Vec<_> = arm(
        &caps,
        &opened.queue,
        Reconstruction::Off,
        MetalFxProbe::None,
        4,
        None,
    )
    .iter()
    .map(|image| box_reference(image))
    .collect();
    let twin = arm(
        &caps,
        &opened.queue,
        Reconstruction::Taau,
        MetalFxProbe::None,
        1,
        None,
    );
    let errors = [
        MetalFxProbe::None,
        MetalFxProbe::ReverseMotion,
        MetalFxProbe::ReverseJitterY,
        MetalFxProbe::ReverseJitterX,
    ]
    .map(|probe| {
        let frames = arm(
            &caps,
            &opened.queue,
            Reconstruction::MetalFx,
            probe,
            1,
            None,
        );
        let errors = [
            edge_error(&frames, &reference, &reference),
            edge_error(&frames, &twin, &reference),
        ];
        writeln!(
            std::io::stdout().lock(),
            "{probe:?}: edge errors against supersampled reference and TAAU {errors:?}"
        )
        .expect("write target proof");
        errors
    });
    assert!(
        errors[0][0] > 0 && errors[0][1] > 0,
        "object edge must be observed"
    );
    for control in &errors[1..] {
        assert!(
            errors[0][0] < control[0],
            "the translating reference must reject the sign control: {errors:?}"
        );
        assert!(
            errors[0][1] < control[1],
            "TAAU must reject the sign control: {errors:?}"
        );
    }
}

/// Where the light of a picture lies on average, in pixels, and how much of it there is.
fn centre_of_light(gpu: &wgpu::Device, queue: &wgpu::Queue, picture: &wgpu::Texture) -> [f64; 3] {
    let [width, height] = [picture.width(), picture.height()];
    let bytes = readback::texture(gpu, queue, picture, readback::Mip::default(), ..);
    let green = |x: u32, y: u32| {
        let at = ((y * width + x) * 8 + 2) as usize;
        f64::from(half::f16::from_le_bytes([bytes[at], bytes[at + 1]]).to_f32())
    };
    let dark = green(0, 0);
    let mut sum = [0.0; 3];
    for y in 0..height {
        for x in 0..width {
            let light = (green(x, y) - dark).max(0.0);
            sum[0] += light * f64::from(x);
            sum[1] += light * f64::from(y);
            sum[2] += light;
        }
    }
    [sum[0] / sum[2], sum[1] / sum[2], sum[2]]
}

/// A cube that travels stands halfway in each picture that is made up between two, which is shown first.
pub(super) fn a_made_up_picture_lies_between_two_that_are_drawn() {
    const EXTENT: [u32; 2] = [320, 200];
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
    let Some(opened) = thrum_test_support::open(
        "made-up pictures",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Native,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let caps = opened
        .capabilities
        .with_recipe_override("apple-tile")
        .expect("Apple tile recipe");
    let mut scene = SyntheticScene::grid(1).expect("translating cube");
    scene.view = SyntheticView::perspective(
        [0.0, 0.0, -4.0],
        [0.0, 0.0, 0.5],
        [0.0, 1.0, 0.0],
        0.6,
        1.6,
        0.1,
        50.0,
    )
    .expect("a camera on the cube")
    .with_reconstruction(true);
    let shown = [(); 2].map(|()| {
        opened.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("a drawable"),
            size: wgpu::Extent3d {
                width: EXTENT[0],
                height: EXTENT[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    });
    let views =
        [0, 1].map(|at: usize| shown[at].create_view(&wgpu::TextureViewDescriptor::default()));
    let surface = |at: usize| SurfaceOutput {
        view: &views[at],
        extent: EXTENT,
    };
    let source = Source {
        view: scene.view,
        held: None,
    };
    let mut host = pollster::block_on(Box::pin(RenderWorld::new(
        &caps,
        &opened.queue,
        FrameConfig {
            render_extent: EXTENT,
            surface: Some(SurfaceProfile {
                format: FORMAT,
                extent: EXTENT,
            }),
        },
        World(0),
        source,
        scene,
        1.0,
    )))
    .expect("prepared fixture");
    assert!(host.can_make_up(), "this chip has a frame interpolator");
    host.make_up(true);
    let mut last: Option<[f64; 3]> = None;
    for tick in 1..=12_u16 {
        let report = host
            .drive(Duration::from_millis(u64::from(tick)), Some(&surface(0)))
            .expect("translating frame");
        assert!(report.surface_presented);
        assert_eq!(report.made_up, tick > 1, "nothing comes before the first");
        let first = centre_of_light(&opened.device, &opened.queue, &shown[0]);
        let drawn = if report.made_up {
            host.show_drawn(&surface(1))
                .expect("the drawn picture waits");
            centre_of_light(&opened.device, &opened.queue, &shown[1])
        } else {
            first
        };
        assert!(host.show_drawn(&surface(1)).is_err(), "it is shown once");
        thrum_test_support::wait::until("a finished frame", Duration::from_secs(10), || {
            host.poll_completed().expect("completed fixture")
        });
        if let Some(last) = last {
            let moved = drawn[0] - last[0];
            let halfway = (first[0] - last[0]) / moved;
            writeln!(
                std::io::stdout().lock(),
                "picture {tick}: moved {moved:.2} pixels, made up at {halfway:.2} of the way with {:.2} of the light",
                first[2] / drawn[2]
            )
            .expect("write target proof");
            assert!(moved.abs() > 3.0, "the cube travels");
            if tick > 3 {
                assert!(
                    (0.35..0.65).contains(&halfway),
                    "made up at {halfway:.2} of the way"
                );
                assert!(
                    (0.9..1.1).contains(&(first[2] / drawn[2])),
                    "it keeps its light"
                );
            }
        }
        last = Some(drawn);
    }
    assert!(holds_pictures(&host), "memory says what they take");
    let last = host
        .drive(Duration::from_millis(13), Some(&surface(0)))
        .expect("one more picture");
    assert!(last.made_up, "the drawn picture still waits");
    recover_at_the_same_size(
        &mut host,
        &opened.gpu,
        SurfaceProfile {
            format: FORMAT,
            extent: EXTENT,
        },
    );
    host.make_up(false);
    assert!(
        !holds_pictures(&host),
        "nothing stays once the player turns them off"
    );
}

fn holds_pictures(host: &RenderWorld<World, Source>) -> bool {
    let accounts = host.memory();
    let mut parts = accounts.iter().flat_map(|account| &account.parts);
    parts.any(|(part, _)| part == "made-up pictures")
}

fn recover_at_the_same_size(
    host: &mut RenderWorld<World, Source>,
    gpu: &thrum_test_support::Gpu,
    profile: SurfaceProfile,
) {
    let (device, queue, caps) = gpu
        .fresh_adapter()
        .device_with_hardware(
            thrum_test_support::Profile::Native,
            &thrum_test_support::Restriction::default(),
            2,
            &[],
        )
        .expect("replacement device");
    let caps = caps
        .with_recipe_override("apple-tile")
        .expect("replacement recipe");
    let inputs = host.device_prepare_inputs().expect("current scene");
    let mut next = pollster::block_on(Box::pin(inputs.prepare(&caps, &queue, Some(profile))))
        .expect("same-size replacement");
    assert!(
        holds_pictures(host),
        "preparation leaves the old device alone"
    );
    host.publish_device(&mut next).expect("publish replacement");
    assert!(
        !holds_pictures(host),
        "the previous device's images have retired"
    );
    let target = support::drawable(&device, profile.format, profile.extent);
    let surface = SurfaceOutput {
        view: &target,
        extent: profile.extent,
    };
    assert!(host.show_drawn(&surface).is_err(), "no old picture waits");
    for tick in 14..=15 {
        let report = host
            .drive(Duration::from_millis(tick), Some(&surface))
            .expect("replacement picture");
        assert!(report.surface_presented);
        assert!(
            holds_pictures(host),
            "the player still requested interpolation"
        );
        assert_eq!(report.made_up, tick == 15);
        if report.made_up {
            host.show_drawn(&surface)
                .expect("the replacement's drawn picture");
        }
        finish_picture(host);
    }
    interrupt_interpolation(host, &surface);
}

fn finish_picture(host: &mut RenderWorld<World, Source>) {
    thrum_test_support::wait::until(
        "a finished replacement frame",
        Duration::from_secs(10),
        || host.poll_completed().expect("completed replacement"),
    );
}

/// Grant entry to EncodedFrame::submit, then veto its final queue submission.
struct Revoke(Arc<AtomicUsize>);

impl SubmissionLease for Revoke {
    fn permits_frame(&self) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed) != 1
    }
    fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
        record(&|| self.permits_frame());
    }
}

fn interrupt_interpolation(host: &mut RenderWorld<World, Source>, surface: &SurfaceOutput<'_>) {
    let absent = host
        .advance(Duration::from_millis(16))
        .expect("advance without a drawable")
        .encode_scene()
        .expect("encode before acquisition")
        .submit(None)
        .expect("no drawable");
    assert!(absent.dropped_view && !absent.surface_presented && !absent.made_up);
    if absent.submitted {
        finish_picture(host);
    }
    let retry = host
        .drive(Duration::from_millis(17), Some(surface))
        .expect("drawable returns");
    assert!(retry.surface_presented && !retry.made_up);
    finish_picture(host);

    let checks = Arc::new(AtomicUsize::new(2));
    host.set_submission_lease(Box::new(Revoke(Arc::clone(&checks))));
    let recorded = host
        .advance(Duration::from_millis(18))
        .expect("advance before refusal")
        .encode_scene()
        .expect("record before refusal");
    checks.store(0, Ordering::Relaxed);
    let refused = recorded
        .submit(Some(surface))
        .expect("permission revoked at submission");
    assert_eq!(checks.load(Ordering::Relaxed), 2);
    assert!(refused.dropped_view && !refused.submitted && !refused.made_up);
    assert!(
        host.show_drawn(surface).is_err(),
        "no unsubmitted picture waits"
    );
    let retry = host
        .drive(Duration::from_millis(19), Some(surface))
        .expect("permission restored");
    assert!(retry.surface_presented && !retry.made_up);
    finish_picture(host);
    second_refresh(host, surface, &checks);
}

fn second_refresh(
    host: &mut RenderWorld<World, Source>,
    surface: &SurfaceOutput<'_>,
    checks: &AtomicUsize,
) {
    let pair = host
        .drive(Duration::from_millis(20), Some(surface))
        .expect("accepted pair");
    assert!(pair.made_up);
    let resized = SurfaceOutput {
        view: surface.view,
        extent: [surface.extent[0] + 1, surface.extent[1]],
    };
    assert!(host.show_drawn(&resized).is_err());
    checks.store(1, Ordering::Relaxed);
    assert!(host.show_drawn(surface).is_err(), "lease denied");
    assert_eq!(
        checks.load(Ordering::Relaxed),
        2,
        "the copy reached the queue check"
    );
    host.show_drawn(surface)
        .expect("retry the accepted picture");
    assert!(host.show_drawn(surface).is_err(), "shown only once");
    finish_picture(host);

    for tick in 21..=23 {
        let report = host
            .drive(Duration::from_millis(tick), Some(surface))
            .expect("interrupted pair");
        assert!(report.surface_presented);
        assert_eq!(report.made_up, tick != 22);
        if tick == 21 {
            host.skip_drawn();
            assert!(
                host.show_drawn(surface).is_err(),
                "the skipped picture is gone"
            );
        } else if report.made_up {
            host.show_drawn(surface).expect("interpolation resumed");
        }
        finish_picture(host);
    }
}
