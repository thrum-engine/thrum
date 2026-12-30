//! Observe an actual SDK surface before tone mapping, in the main view and a displaced mirror.
use super::support::{self, Fixture, Witness};
use std::sync::{Arc, Mutex};
use thrum_asset_gpu::shaded::ShadedShapes;
use thrum_render::{
    abi::{LogicalPartId, MaterialRecord},
    contribution::{FeatureTable, SecondaryViewRequest, ViewAir, ViewClipPlane},
    extract::{ExtractReport, RenderExtractor, RenderRow, SourceTick},
    hook::{SurfacePicture, SurfaceShader, SurfaceShaders, Worn},
    runtime::{FrameConfig, FrameError, RenderWorld, SceneFrame, SceneSource},
    synthetic::{
        CullMode, FrameLighting, PictureRows, SyntheticScene, SyntheticView, mesh_rows::MeshRows,
    },
};

const SIZE: u32 = 64;
const FILE: &str = r"
fn shade_surface(sample: SurfaceSample) -> Surface {
    var paint = sample.surface;
    paint.color = select(vec3(1., 0., 0.), vec3(0., 1., 0.), sample.eye.y > 0.);
    paint.glow = 4. * paint.color;
    return paint;
}";

const CUT: &str = r"
fn shade_surface(sample: SurfaceSample) -> Surface {
    var paint = sample.surface;
    paint.there = sample.world.x >= 0.0;
    return paint;
}";

struct Shape {
    main: SyntheticView,
    audience: u8,
    body_x: f64,
    player_x: Option<f64>,
}

impl SceneSource<SourceTick> for Shape {
    fn extract(&self, into: &mut RenderExtractor, page: &SourceTick) -> ExtractReport {
        into.extract(*page, [0.; 3], |sink| {
            sink.push(0, 1, 7, [self.body_x, 0., 0.], 0);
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
            view: self.main,
            lighting: support::LIGHT,
        })
    }

    fn sample_rows(&self, _: SourceTick, _: f32, rows: &mut PictureRows<'_>) {
        // Override 7 compacts to physical row 4, with rows 1..4 unused.
        let player = self
            .player_x
            .map(|x| (1, RenderRow::new(7, 1, 7, [x, 0., 0.], 0)));
        assert!(rows.dress(LogicalPartId::new(0), self.audience, player.as_slice()));
    }
}

pub(super) fn program() -> SurfaceShaders {
    let shaders = SurfaceShaders::new(vec![
        SurfaceShader::new("assets/coat.wgsl", FILE).expect("eye shader"),
        SurfaceShader::new("assets/cut.wgsl", CUT).expect("hole shader"),
    ]);
    shaders.show(SurfacePicture {
        glow: [1.; 2],
        ..Default::default()
    });
    shaders
}

pub(super) fn plane_mirror(eye: &SyntheticView) -> SecondaryViewRequest {
    let water = ViewClipPlane::new([0., 1., 0., 1.]).expect("water surface");
    SecondaryViewRequest::new(eye, [SIZE; 2], Some(water), ViewAir::Plane)
        .expect("water mirror")
        .for_mirror()
}

fn pictures<const N: usize>(
    fixture: &Fixture<'_>,
    main: &SyntheticView,
    witnesses: [Witness; N],
    audience: u8,
    worn: Option<Worn>,
) -> [Vec<[f32; 8]>; N] {
    camera_pictures(fixture, main, witnesses, audience, worn, CullMode::Direct)
}

fn camera_pictures<const N: usize>(
    fixture: &Fixture<'_>,
    main: &SyntheticView,
    witnesses: [Witness; N],
    audience: u8,
    worn: Option<Worn>,
    culling: CullMode,
) -> [Vec<[f32; 8]>; N] {
    draw_shape(
        fixture,
        Shape {
            main: *main,
            audience,
            body_x: 0.,
            player_x: None,
        },
        witnesses,
        worn,
        culling,
    )
}

fn draw_shape<const N: usize>(
    fixture: &Fixture<'_>,
    source: Shape,
    witnesses: [Witness; N],
    worn: Option<Worn>,
    culling: CullMode,
) -> [Vec<[f32; 8]>; N] {
    let split = source.player_x.is_some();
    let mut scene = SyntheticScene::for_rows(
        if split { 8 } else { 1 },
        vec![MaterialRecord::default()],
        &MeshRows::new(Vec::new()),
    )
    .expect("one shape");
    scene.view = source.main;
    scene.override_base = split.then_some(4);
    scene.camera_culling = culling;
    let shaders = program();
    shaders.wear(0, worn);
    scene.sun_shadows = worn.is_some_and(|coat| coat.shader == 1);
    scene.surfaces = Some(shaders);
    let mut host = pollster::block_on(RenderWorld::new(
        fixture.caps,
        fixture.queue,
        FrameConfig::offscreen([SIZE; 2]),
        support::World,
        source,
        scene,
        1.,
    ))
    .expect("offscreen scene");
    let mut features: Vec<Box<dyn thrum_render::contribution::FeatureEntry>> =
        vec![Box::<ShadedShapes>::default()];
    let outputs = witnesses.map(|witness| {
        let output = Arc::new(Mutex::new(None));
        features.push(witness.probe(SIZE, Arc::clone(&output)));
        output
    });
    host.set_scene_contribution(Box::new(FeatureTable::new(features)))
        .expect("install the camera probes");
    assert_eq!(host.camera_culling(), culling);
    host.capture_pixels().expect("draw the shapes");
    outputs.map(|output| {
        fixture.read(
            output
                .lock()
                .expect("probe")
                .as_ref()
                .expect("recorded camera"),
        )
    })
}

#[test]
fn the_mirror_sees_the_material_from_its_own_eye() {
    let Some((device, queue, caps)) = super::open() else {
        return;
    };
    let fixture = Fixture {
        caps: &caps,
        device: &device,
        queue: &queue,
    };
    let camera = support::camera([0., -2., 4.], [0.; 3]);
    let away = support::camera([0., 2., 4.], [0., 2., 6.]);
    let mirrored = |eye: &SyntheticView, clip| {
        Witness::View(Box::new(
            SecondaryViewRequest::new(eye, [SIZE; 2], clip, ViewAir::Camera).unwrap(),
        ))
    };
    let paint = Some(Worn::default());
    let [expected] = pictures(&fixture, &camera, [Witness::Main], 1, paint);
    let above = support::camera([0., 2., 4.], [0.; 3]);
    let plane = ViewClipPlane::new([1., 0., 0., 0.]).unwrap();
    let [plain, reference, reference_clipped] = pictures(
        &fixture,
        &camera,
        [
            Witness::Main,
            mirrored(&camera, None),
            mirrored(&camera, Some(plane)),
        ],
        1,
        None,
    );

    // Leave the first slot idle. Every following slot needs its own camera
    // and clip even though the same geometry serves all three.
    let [main, actual, clipped, green] = pictures(
        &fixture,
        &away,
        [
            Witness::Idle,
            mirrored(&camera, None),
            mirrored(&camera, Some(plane)),
            mirrored(&above, None),
        ],
        1,
        paint,
    );
    let centre = |pixels: &[[f32; 8]]| pixels[u32::midpoint(SIZE * SIZE, SIZE) as usize];
    let coverage = |pixels: &[[f32; 8]]| pixels.iter().filter(|pixel| pixel[4] > 0.).count();
    let red = |pixel: [f32; 8]| pixel[4] > 0. && pixel[0] > 2. * (pixel[1] + pixel[2]);
    eprintln!(
        "plain {:?}, primary {:?}, mirror {:?}, upper {:?}, coverage {} clipped {}",
        centre(&plain),
        centre(&expected),
        centre(&actual),
        centre(&green),
        coverage(&actual),
        coverage(&clipped)
    );
    assert!(centre(&plain)[4] > 0.);
    assert!(
        red(centre(&expected)),
        "the custom primary surface vanished"
    );
    assert!(
        red(centre(&actual)),
        "the reflected camera did not see its own material"
    );
    assert_eq!(coverage(&main), 0);
    assert!(centre(&green)[1] > 2. * centre(&green)[0] && centre(&green)[4] > 0.);
    // A view whose eye sits on its clipping plane moves that plane five
    // centimetres ahead. Use the same view of the unpainted cube as a reference.
    assert!(coverage(&clipped) > 0 && coverage(&clipped) < coverage(&actual));
    for (custom, ordinary) in [(&actual, &reference), (&clipped, &reference_clipped)] {
        for (i, (a, b)) in custom.iter().zip(ordinary).enumerate() {
            assert_eq!(a[4], b[4], "depth at pixel {i}");
        }
    }
    let cut = Some(Worn {
        shader: 1,
        ..Worn::default()
    });
    let sun = SecondaryViewRequest::new(&camera, [SIZE; 2], None, ViewAir::Camera)
        .unwrap()
        .with_shadows(1, 128.)
        .unwrap();
    let [shaped] = pictures(&fixture, &away, [Witness::View(Box::new(sun))], 1, cut);
    // The material's own cut lies exactly on x = 0. No plain cube may fill
    // its holes, even with a Sun cascade and the main camera looking away.
    assert_eq!(2 * coverage(&shaped), coverage(&actual));
    for (i, (cut, whole)) in shaped.iter().zip(&actual).enumerate() {
        let kept = i % SIZE as usize >= SIZE as usize / 2;
        assert_eq!(cut[4], if kept { whole[4] } else { 0. }, "cut at pixel {i}");
    }
    let [hidden, unseen] = pictures(
        &fixture,
        &camera,
        [Witness::Main, mirrored(&camera, None)],
        2,
        paint,
    );
    assert_eq!((coverage(&hidden), coverage(&unseen)), (0, 0));

    first_person(&fixture, &camera);
}

// First person hides the body in the owner's eye. A water mirror sees its
// world appearance. A camera for this seat still shows only the player's rows.
fn first_person(fixture: &Fixture<'_>, eye: &SyntheticView) {
    let coverage = |pixels: &[[f32; 8]]| pixels.iter().filter(|pixel| pixel[4] > 0.).count();
    let owner =
        SecondaryViewRequest::new(eye, [SIZE; 2], None, ViewAir::Camera).expect("player camera");
    let water = plane_mirror(eye);
    for (culling, worn) in [
        (CullMode::Direct, None),
        (CullMode::Frustum, None),
        (CullMode::Direct, Some(Worn::default())),
    ] {
        let draw = |audience| {
            camera_pictures(
                fixture,
                eye,
                [
                    Witness::Main,
                    Witness::View(Box::new(owner)),
                    Witness::View(Box::new(water)),
                ],
                audience,
                worn,
                culling,
            )
        };
        let [main, camera, mirror] = draw(u8::MAX);
        let [hidden, unseen, body] = draw(!1);
        let [hands, local, private] = draw(1);
        let hits = [&mirror, &hidden, &unseen, &body, &private].map(|image| coverage(image));
        assert!(hits[0] > 0);
        assert_eq!(
            hits,
            [hits[0], 0, 0, hits[0], 0],
            "first person {culling:?}, custom {}",
            worn.is_some()
        );
        assert!(mirror == body, "the world body changed in the mirror");
        assert!(
            main == hands && camera == local,
            "a player-only row was lost"
        );
    }
}

#[test]
fn the_player_wears_a_moved_surface_while_the_mirror_keeps_the_body() {
    let Some((device, queue, caps)) = super::open() else {
        return;
    };
    let fixture = Fixture {
        caps: &caps,
        device: &device,
        queue: &queue,
    };
    let main = support::camera([0., -2., 4.], [0.; 3]);
    let owner = SecondaryViewRequest::new(&main, [SIZE; 2], None, ViewAir::Camera).unwrap();
    let water = plane_mirror(&main);
    for culling in [CullMode::Direct, CullMode::Frustum] {
        let draw = |body_x, player_x: Option<f64>| {
            draw_shape(
                &fixture,
                Shape {
                    main,
                    audience: u8::MAX,
                    body_x,
                    player_x,
                },
                [
                    if player_x.is_some() {
                        Witness::CheckRows(|rows| {
                            let placements: Vec<_> = rows
                                .iter()
                                .map(|row| (row.slot, row.audience, row.casts_shadow))
                                .collect();
                            assert_eq!(placements, [(0, !1_u8, true), (7, 1, false)]);
                        })
                    } else {
                        Witness::Main
                    },
                    Witness::View(Box::new(owner)),
                    Witness::View(Box::new(water)),
                ],
                Some(Worn::default()),
                culling,
            )
        };
        let [body, normal, reflection] = draw(0., None);
        let [moved, local, shifted] = draw(1., None);
        let [held, camera, mirror] = draw(0., Some(1.));
        let coverage = |pixels: &[[f32; 8]]| pixels.iter().filter(|pixel| pixel[4] > 0.).count();
        let hits = [&held, &camera, &mirror].map(|image| coverage(image));
        assert!(body != moved && normal != local && reflection != shifted);
        assert!(
            hits.iter().all(|count| *count > 0),
            "{culling:?} coverage {hits:?}"
        );
        assert!(
            held == moved && camera == local,
            "the owner lost its dressed surface, {culling:?} {hits:?}"
        );
        assert!(
            mirror == reflection,
            "the override leaked into the mirror, {culling:?}"
        );
    }
}
