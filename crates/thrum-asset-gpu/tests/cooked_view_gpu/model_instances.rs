//! A list of model copies replaced between pictures: each copy keeps its own place, look and
//! pose, and a thousand copies of one model take one draw for each of its materials in a pass.

use std::fs;
use std::path::Path;

use glam::{Mat4, Vec3};
use thrum_asset::animation::{ClothLevel, Skeleton, Skin};
use thrum_asset::{AssetStore, Profile};
use thrum_asset_gpu::{
    CookedConfig, InstanceClip, InstanceClips, InstanceLook, InstancePose, InstancedModel,
    ModelInstance, ModelInstances,
};
use thrum_cook::demo::{Keys, ModelWriter, Node, Part};
use thrum_cook::{CookConfig, Cooker, Durability, Quality};
use thrum_render::capabilities::HardwareRequest;
use thrum_render::synthetic::{CarriedLight, Carrier, SyntheticPointLight};
use thrum_test_support::{Opened, Scratch};

use super::model_materials::{EXPOSURE, Models, Picture, SUN_LUX};

const OWN: InstanceLook = InstanceLook::Own([1.0; 3]);
/// Where the gate's red half is at rest, and one second into `Open`.
const SHUT: [f32; 3] = [1.0, 0.0, 0.0];
const OPEN: [f32; 3] = [1.0, 3.0, 0.0];

/// A green panel on the left and a red one on the right, which `Open` raises and `Away` lowers.
fn gate() -> ModelWriter {
    let mut model = ModelWriter::default();
    let mut paint = |colour: &str| {
        model
            .material(&format!(
                r#"{{"pbrMetallicRoughness":{{"baseColorFactor":[{colour},1],"metallicFactor":0}}}}"#
            ))
            .expect("material")
    };
    let (green, red) = (paint("0.05,0.6,0.05"), paint("0.8,0.03,0.03"));
    let panel = || Part::panel([0.0; 3], [0.9, 0.0, 0.0], [0.0, 0.9, 0.0]);
    model.node(Node::new("post", None, [-1.0, 0.0, 0.0]));
    model.part(panel(), Some(green));
    let door = model.node(Node::new("door", None, SHUT));
    model.part(panel(), Some(red));
    model.animate("Open", door, &[0.0, 1.0], Keys::Move(vec![SHUT, OPEN]));
    let below = [1.0, -3.0, 0.0];
    model.animate("Away", door, &[0.0, 1.0], Keys::Move(vec![below, below]));
    model
}

fn copy(at: [f32; 3], look: InstanceLook, pose: Option<InstancePose>) -> ModelInstance {
    ModelInstance {
        model: 0,
        key: 1,
        life: 1,
        transform: Mat4::from_translation(at.into()).to_cols_array_2d(),
        look,
        pose,
        normals: None,
        casts_shadows: true,
        audience_mask: u8::MAX,
        of_carrier: false,
        stands: false,
        worn: None,
    }
}

const fn at(clip: usize, seconds: f32) -> InstanceClip {
    InstanceClip {
        clip,
        seconds,
        looping: false,
    }
}

fn hue(picture: &Picture, point: [f32; 3]) -> &'static str {
    let [r, g, b] = picture.at(point);
    let clear = |a: f32, b: f32, c: f32| a > 50.0 && a > 1.5 * b.max(c);
    if clear(r, g, b) {
        "red"
    } else if clear(g, r, b) {
        "green"
    } else if clear(b, r, g) {
        "blue"
    } else {
        "none"
    }
}

fn device(name: &str) -> Option<Opened> {
    thrum_test_support::open(
        name,
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    )
}

/// Cook the files that `write` puts in a folder.
fn cooked(scratch: &Scratch, write: impl FnOnce(&Path)) -> AssetStore {
    let source = scratch.join("source");
    fs::create_dir_all(&source).expect("source folder");
    write(&source);
    let store = AssetStore::new(scratch.join("store"));
    let mut cooker = Cooker::open(CookConfig {
        source,
        store: store.root().to_path_buf(),
        profiles: vec![Profile::Portable],
        quality: Quality::Fast,
        durability: Durability::Process,
    })
    .expect("cooker");
    assert_eq!(cooker.cook_all().expect("cook").failed, []);
    store
}

#[test]
fn a_list_shows_each_copy_as_it_is_and_draws_a_thousand_at_once() {
    let Some(Opened {
        queue,
        capabilities,
        ..
    }) = device("model instances")
    else {
        return;
    };
    let scratch = Scratch::new("model-instances");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).expect("gate");
        let mut wall = ModelWriter::default();
        let blue =
            r#"{"pbrMetallicRoughness":{"baseColorFactor":[0.03,0.03,0.8,1],"metallicFactor":0}}"#;
        let blue = wall.material(blue).expect("material");
        wall.node(Node::new("wall", None, [0.0; 3]));
        wall.part(
            Part::panel([0.0; 3], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0]),
            Some(blue),
        );
        wall.write_glb(&source.join("wall.glb")).expect("wall");
    });

    let list = ModelInstances::new(vec![
        InstancedModel {
            name: "gate".into(),
            clips: vec!["Open".into(), "Away".into()],
            walks: false,
            cloths: Vec::new(),
        },
        InstancedModel {
            name: "wall".into(),
            clips: Vec::new(),
            walks: false,
            cloths: Vec::new(),
        },
    ]);
    list.keep([0]);
    let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
    config.instances = Some(list.clone());
    let mut models = Models::open(&queue, &capabilities, [EXPOSURE, SUN_LUX], config);
    let post = [-1.0, 0.0, 0.0];
    let mut seen = |copies: Vec<ModelInstance>| {
        list.show(copies);
        let picture = models.picture([0.0; 3], 14.0);
        [post, SHUT, OPEN].map(|point| hue(&picture, point))
    };
    assert_eq!(seen(Vec::new()), ["none"; 3], "an empty list shows nothing");
    let here = [0.0; 3];
    assert_eq!(
        seen(vec![copy(here, OWN, None)]),
        ["green", "red", "none"],
        "a copy wears the model's own materials"
    );
    let tint = InstanceLook::Own([1.0, 0.0, 1.0]);
    assert_eq!(
        seen(vec![copy(here, tint, None)]),
        ["none", "red", "none"],
        "a tint multiplies them"
    );
    let paint = InstanceLook::Painted {
        colour: [0.02, 0.02, 0.8],
        roughness: 0.8,
        metalness: 0.0,
        glow: [0.0; 3],
    };
    let open = InstanceClips {
        to: at(0, 1.0),
        from: None,
        blend: 1.0,
    };
    let pose = InstancePose::Clips(open);
    assert_eq!(
        seen(vec![copy(here, paint, Some(pose))]),
        ["blue", "none", "blue"],
        "paint covers a model that a clip moves"
    );
    let mut second_seat = copy(here, paint, Some(pose));
    second_seat.audience_mask = 2;
    assert_eq!(
        seen(vec![second_seat]),
        ["none"; 3],
        "a rig can hide from one eye"
    );
    let mut first_seat = copy(here, paint, Some(pose));
    first_seat.audience_mask = 1;
    assert_eq!(seen(vec![first_seat]), ["blue", "none", "blue"]);
    // Half way from the door below to the door above, it is where it rests.
    let middle = InstanceClips {
        from: Some(at(1, 0.0)),
        blend: 0.5,
        ..open
    };
    assert_eq!(
        seen(vec![copy(here, OWN, Some(InstancePose::Clips(middle)))]),
        ["green", "red", "none"]
    );
    // The skeleton is the model's origin and the door, and the caller puts the door up.
    let joints = [here, OPEN].map(|place| Mat4::from_translation(place.into()));
    let joints = joints.map(|joint| joint.to_cols_array_2d()).to_vec();
    let posed = |reach| {
        let pose = InstancePose::Joints {
            first: 0,
            reach,
            worn: false,
        };
        vec![copy(here, OWN, Some(pose))]
    };
    // One that goes further than its clips, as somebody who lies does, is posed too, though it has
    // no cloth.
    for reach in [0.0, 5.0] {
        list.show_posed(posed(reach), joints.clone());
        let picture = models.picture(here, 14.0);
        assert_eq!(
            [post, SHUT, OPEN].map(|point| hue(&picture, point)),
            ["green", "none", "red"],
            "{reach}"
        );
    }
    // Without all its joints a copy is drawn at rest.
    list.show_posed(posed(0.0), joints[..1].to_vec());
    let picture = models.picture(here, 14.0);
    assert_eq!(hue(&picture, SHUT), "red");

    // Squeezed flat towards the camera, a copy is lit as the basis it is given says: as before with
    // its own, and otherwise with one that turns its faces from the Sun.
    let mut lit = |normals: glam::Mat3| {
        let flat = Mat4::from_scale(Vec3::new(1.0, 1.0, 0.01));
        list.show(vec![ModelInstance {
            transform: flat.to_cols_array_2d(),
            normals: Some(normals.to_cols_array_2d()),
            ..copy(here, OWN, None)
        }]);
        models.picture([0.0; 3], 14.0).at(post)[1]
    };
    let own = lit(glam::Mat3::IDENTITY);
    let away = lit(glam::Mat3::from_rotation_x(1.2));
    assert!(own > 1.5 * away, "{own} and {away}");

    let crowd = (0..1000_u16).map(|index| ModelInstance {
        key: index.into(),
        pose: (index % 2 == 1).then_some(pose),
        ..copy(
            [
                f32::from(index % 40) * 0.3 - 6.0,
                f32::from(index / 40) * 0.3 - 4.0,
                0.0,
            ],
            if index % 3 == 0 { OWN } else { tint },
            None,
        )
    });
    list.show(crowd.collect());
    models.picture([0.0; 3], 30.0);
    let stats = list.stats();
    assert_eq!((stats.shown, stats.in_view), (1000, 1000), "{stats:?}");
    assert_eq!(stats.poses, 1, "copies in one pose share its sample");
    // Two materials, at rest and moving.
    assert_eq!(stats.main_draws, 4, "{stats:?}");
    assert!(
        stats.draws.is_multiple_of(4) && stats.draws >= 8,
        "each pass takes as many: {stats:?}"
    );

    // Only the gate has been loaded. The wall comes when it is asked for, beside the gate, and the
    // gate's memory is given back once it is not.
    let wall = ModelInstance {
        model: 1,
        key: 2,
        ..copy([0.0, 0.0, -0.5], OWN, None)
    };
    list.show(vec![copy(here, OWN, None), wall]);
    let kept = |models: &mut Models, wanted: &[usize]| {
        let started = std::time::Instant::now();
        while list.resident().as_deref() != Some(wanted) {
            assert!(started.elapsed().as_secs() < 30, "{:?}", list.resident());
            models.picture(here, 14.0);
        }
        let picture = models.picture(here, 14.0);
        let bytes = models.stats.lock().expect("stats").mesh_buffer_bytes;
        (hue(&picture, post), hue(&picture, [0.0, 2.0, 0.0]), bytes)
    };
    let (gate, none, one) = kept(&mut models, &[0]);
    assert_eq!((gate, none), ("green", "none"));
    list.keep([1, 0, 7]);
    let (_, wall, both) = kept(&mut models, &[0, 1]);
    assert_eq!(wall, "blue");
    list.keep([1]);
    let (gate, wall, other) = kept(&mut models, &[1]);
    assert_eq!((gate, wall), ("blue", "blue"));
    assert_eq!(one + other, both, "each gives back what it took");
}

/// Somebody between a lamp and a wall throws a shadow on it, wherever the camera looks from, on a
/// device that traces the lamps' shadows, whose rays know nobody who moves, and on one that draws
/// them. The one who carries the lamp throws none.
#[test]
fn a_moving_copy_stops_a_lamps_light() {
    let Some(gpu) = thrum_test_support::gpu("lamps and people", Some(wgpu::Backend::Metal)) else {
        return;
    };
    let scratch = Scratch::new("lamps-and-people");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).expect("gate");
        let mut wall = ModelWriter::default();
        let white = wall
            .material(r#"{"pbrMetallicRoughness":{"metallicFactor":0}}"#)
            .expect("material");
        wall.node(Node::new("wall", None, [0.0; 3]));
        wall.part(
            Part::panel([0.0; 3], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]),
            Some(white),
        );
        wall.write_glb(&source.join("wall.glb")).expect("wall");
    });
    for hardware in ["ray-query", ""] {
        let request = HardwareRequest::parse(hardware).expect("a request");
        let restriction = thrum_test_support::Restriction::default();
        let portable = thrum_test_support::Profile::Portable;
        let Ok((_, queue, caps)) = gpu.device_with_hardware(portable, &restriction, 1, &request)
        else {
            thrum_test_support::skip("lamps and people", "Metal adapter has no ray queries");
            continue;
        };
        let caps = caps.with_recipe_override("apple-tile").expect("a recipe");
        let list = ModelInstances::new(
            [("gate", vec!["Open".into()]), ("wall", Vec::new())]
                .map(|(name, clips)| InstancedModel {
                    name: name.into(),
                    clips,
                    walks: false,
                    cloths: Vec::new(),
                })
                .into(),
        );
        let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
        config.instances = Some(list.clone());
        let lamp = |position: [f32; 3], carrier| SyntheticPointLight {
            position,
            radius: 60.0,
            candela: [100_000.0; 3],
            carried: Some(CarriedLight {
                carrier,
                ..CarriedLight::default()
            }),
            ..SyntheticPointLight::DARK
        };
        // Beside the camera, and far behind it.
        let [near, behind] = [[6.0, 0.0, 6.0], [0.0, 0.0, 30.0]];
        let mut models = Models::open_by_a_lamp(
            &queue,
            &caps,
            [EXPOSURE * 3.0, 1.0],
            config,
            Some(lamp(near, None)),
        );
        assert_eq!(caps.take_ray_failure(), None, "the rays are ready");
        let wall = ModelInstance {
            model: 1,
            key: 2,
            ..copy([0.0; 3], OWN, None)
        };
        let mut lit = |lamp: SyntheticPointLight, stands: &[ModelInstance]| {
            models.light_with(lamp);
            list.show(std::iter::once(&wall).chain(stands).copied().collect());
            models.picture([0.0; 3], 14.0).at([0.0; 3])[0]
        };
        // The gate's right half stands where the lamp looks at the middle of the wall.
        let person = |[x, y, z]: [f32; 3], of_carrier| {
            let pose = InstancePose::Clips(InstanceClips {
                to: at(0, 0.0),
                from: None,
                blend: 1.0,
            });
            ModelInstance {
                of_carrier,
                ..copy([x - SHUT[0], y, z], OWN, Some(pose))
            }
        };
        for (from, at) in [(near, [3.0, 0.0, 3.0]), (behind, [0.0, 0.0, 20.0])] {
            let clear = lit(lamp(from, None), &[]);
            let shaded = lit(lamp(from, None), &[person(at, true)]);
            let carrier = Carrier {
                foot: [at[0] - SHUT[0], at[1] - 1.0, at[2]],
                radius: 0.5,
                height: 2.0,
            };
            let own = lit(lamp(from, Some(carrier)), &[person(at, true)]);
            // Another person, and a wall that no clip moves, with their origins at the carrier's feet.
            let other = lit(lamp(from, Some(carrier)), &[person(at, false)]);
            let still = |of_carrier| ModelInstance {
                key: 3,
                of_carrier,
                transform: (Mat4::from_translation(carrier.foot.into())
                    * Mat4::from_scale(Vec3::new(1.0 / 6.0, 1.0 / 6.0, 1.0)))
                .to_cols_array_2d(),
                ..wall
            };
            let house = lit(lamp(from, Some(carrier)), &[still(false)]);
            let worn = lit(lamp(from, Some(carrier)), &[still(true)]);
            println!(
                "{hardware:?} from {from:?}: clear {clear}, shaded {shaded}, own {own}, other {other}, \
                 house {house}, worn {worn}"
            );
            assert!(clear > 15.0, "{clear}");
            for dark in [shaded, other, house] {
                assert!(dark < 0.2 * clear, "{dark} of {clear}");
            }
            for through in [own, worn] {
                assert!((through - clear).abs() < 3.0, "{through} of {clear}");
            }
        }
    }
}

/// A clip holds its model forty metres from where the list puts it, and the model has more corners
/// than sixteen bits count.
#[test]
fn a_large_skin_far_from_its_rest_is_whole_in_the_first_picture_of_it() {
    let Some(Opened {
        queue,
        capabilities,
        ..
    }) = device("large skin")
    else {
        return;
    };
    let far = [1.0, 40.0, 0.0];
    let scratch = Scratch::new("large-skin");
    let store = cooked(&scratch, |source| {
        let mut model = ModelWriter::default();
        let red =
            r#"{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.03,0.03,1],"metallicFactor":0}}"#;
        let red = model.material(red).expect("material");
        let door = model.node(Node::new("door", None, SHUT));
        let fine = Part::tiles([0.0; 3], [0.9, 0.0, 0.0], [0.0, 0.9, 0.0], [200, 180]);
        model.part(fine, Some(red));
        model.animate("Far", door, &[0.0, 1.0], Keys::Move(vec![far, far]));
        model.write_glb(&source.join("door.glb")).expect("door");
    });
    let head = store.read_head().expect("a head").expect("a cook");
    let manifest = store.load_manifest(&head).expect("a manifest");
    let skin = manifest.resolve("door#skin", &[Profile::Portable]);
    let skin = store.map(&skin.expect("a skin").product).expect("a skin");
    let skin = Skin::open(skin).expect("corners");
    assert!(skin.vertices().len() > usize::from(u16::MAX));

    let list = ModelInstances::new(vec![InstancedModel {
        name: "door".into(),
        clips: vec!["Far".into()],
        walks: false,
        cloths: Vec::new(),
    }]);
    let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
    config.instances = Some(list.clone());
    let mut models = Models::open(&queue, &capabilities, [EXPOSURE, SUN_LUX], config);
    models.picture(far, 14.0);
    let pose = InstancePose::Clips(InstanceClips {
        to: at(0, 0.0),
        from: None,
        blend: 1.0,
    });
    list.show(vec![copy([0.0; 3], OWN, Some(pose))]);
    let picture = models.first_picture(far, 14.0);
    for [aside, up] in [[0.0; 2], [-0.8, -0.8], [0.8, -0.8], [-0.8, 0.8], [0.8, 0.8]] {
        let point = [far[0] + aside, far[1] + up, 0.0];
        assert_eq!(hue(&picture, point), "red", "at {point:?}");
    }
    let stats = list.stats();
    assert_eq!((stats.in_view, stats.main_draws), (1, 1), "{stats:?}");
    assert!(stats.draws > 1, "the Sun's maps have it too: {stats:?}");
}

/// The skin follows the joints and its cloak follows the points that come after them.
#[test]
fn a_cloak_is_drawn_where_its_points_are() {
    let Some(Opened {
        queue,
        capabilities,
        ..
    }) = device("a worn cloak")
    else {
        return;
    };
    let scratch = Scratch::new("worn-instances");
    let store = cooked(&scratch, |source| {
        let person = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../thrum-cli/templates/3d/assets/person.glb");
        fs::copy(person, source.join("person.glb")).expect("the template's person");
    });
    let head = store.read_head().expect("a head").expect("a cook");
    let manifest = store.load_manifest(&head).expect("a manifest");
    let skeleton = manifest.resolve("person#skeleton", &[Profile::Portable]);
    let skeleton = store.map(&skeleton.expect("a skeleton").product);
    let skeleton = Skeleton::open(skeleton.expect("a skeleton")).expect("joints");

    let list = ModelInstances::new(vec![InstancedModel {
        name: "person".into(),
        clips: vec!["Idle".into()],
        walks: true,
        cloths: vec!["Cloak".into()],
    }]);
    let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
    config.instances = Some(list.clone());
    let mut models = Models::open(&queue, &capabilities, [EXPOSURE, SUN_LUX], config);
    models.picture([0.0; 3], 14.0);
    let garments = list.garments(0);
    let points = garments[0].rig().points(ClothLevel::Full);
    assert_eq!(garments[0].rig().name(), "Cloak");

    // As the file has them, seen from behind.
    let bones = skeleton.joints().iter();
    let bound = bones.map(|joint| Mat4::from_cols_array_2d(&joint.inverse_bind).inverse());
    let bound: Vec<_> = bound.map(|joint| joint.to_cols_array_2d()).collect();
    let mut seen = |aside: f32, count: usize| {
        let moved = Mat4::from_translation(Vec3::X * aside).to_cols_array_2d();
        let mut joints = bound.clone();
        joints.extend(std::iter::repeat_n(moved, count));
        let pose = InstancePose::Joints {
            first: 0,
            reach: 2.0 + aside,
            worn: true,
        };
        let worn = ModelInstance {
            transform: Mat4::from_rotation_y(std::f32::consts::PI).to_cols_array_2d(),
            ..copy([0.0; 3], OWN, Some(pose))
        };
        list.show_posed(vec![worn], joints);
        let picture = models.picture([0.0, 1.0, 0.0], 14.0);
        // Whoever points at it finds the cloak inside its box, and nothing far beside it.
        let filled = models.copy_box(1).expect("a copy in view");
        let holds = |point| {
            let [x, y] = picture.pixel(point);
            (filled[0]..filled[2]).contains(&x) && (filled[1]..filled[3]).contains(&y)
        };
        assert!(holds([0.0, 1.1, 0.2]), "{filled:?}");
        let flies = aside > 0.0 && count == points;
        assert_eq!(holds([-1.5, 1.1, 0.2]), flies, "{filled:?}");
        assert!(!holds([1.5, 1.1, 0.2]), "{filled:?}");
        // The cloak is teal and the tunic under it cream, and beside them there is nothing.
        [[0.0, 1.1, 0.2], [-1.5, 1.1, 0.2]].map(|point| match picture.at(point) {
            [r, _, b] if b > r + 5.0 => "cloak",
            [r, _, b] if r > b + 5.0 => "tunic",
            _ => "none",
        })
    };
    assert_eq!(seen(0.0, points), ["cloak", "none"]);
    assert_eq!(seen(1.5, points), ["tunic", "cloak"]);
    // Without a frame for every point it is drawn at rest.
    assert_eq!(seen(1.5, points - 1), ["cloak", "none"]);
}

#[test]
fn replacing_a_device_retires_borrowed_models_with_their_resident_set() {
    let Some(Opened {
        gpu,
        device,
        queue,
        capabilities,
    }) = device("retire borrowed models")
    else {
        return;
    };
    let scratch = Scratch::new("retire-borrowed-models");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).expect("gate");
    });
    let models = ModelInstances::new(vec![InstancedModel {
        name: "gate".into(),
        clips: vec!["Open".into(), "Away".into()],
        walks: false,
        cloths: Vec::new(),
    }]);
    let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
    config.instances = Some(models.clone());
    let mut scene = Models::open(&queue, &capabilities, [EXPOSURE, SUN_LUX], config);
    let (_replacement, queue, caps) = gpu
        .fresh_adapter()
        .device_with_hardware(
            thrum_test_support::Profile::Portable,
            &thrum_test_support::Restriction::default(),
            2,
            &[],
        )
        .expect("replacement device");
    scene.replace_device(&device, &queue, &caps, |ready| {
        assert_eq!(models.resident().is_some(), ready);
        assert_eq!(
            models.clips(0).len(),
            if ready { 2 } else { 0 },
            "the clips and file-tree meshes belong to the same publication"
        );
    });
}

/// A scene can learn a different finish long after the first set drew.
/// Observe both borrowing a late discovery and discovering it late again.
pub(super) fn late_cutout(queue: &wgpu::Queue, caps: &thrum_render::capabilities::DeviceContext) {
    caps.pool().trim(0);
    let scratch = Scratch::new("late-cutout");
    let store = cooked(&scratch, |source| {
        let mut panel = ModelWriter::default();
        let paint = panel
            .material(r#"{"pbrMetallicRoughness":{"metallicFactor":0}}"#)
            .expect("paint");
        panel.part(
            Part::panel([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Some(paint),
        );
        panel.write_glb(&source.join("panel.glb")).expect("panel");
        super::model_materials::stand()
            .write_glb(&source.join("stand.glb"))
            .expect("stand");
    });
    let visit = |late| {
        let list = ModelInstances::new(
            ["panel", "stand"]
                .map(|name| InstancedModel {
                    name: name.into(),
                    clips: Vec::new(),
                    walks: false,
                    cloths: Vec::new(),
                })
                .into(),
        );
        if late {
            list.keep([0]);
        }
        let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
        config.instances = Some(list.clone());
        list.show(vec![copy([0.0; 3], OWN, None)]);
        let mut scene = Models::open(queue, caps, [EXPOSURE, SUN_LUX], config);
        let before = scene.pipeline_creations();
        if late {
            assert_eq!(list.resident().as_deref(), Some([0].as_slice()));
            list.keep([0, 1]);
            let started = std::time::Instant::now();
            while list.resident().as_deref() != Some([0, 1].as_slice()) {
                assert!(started.elapsed().as_secs() < 30, "{:?}", list.resident());
                scene.first_picture([0.0; 3], 4.0);
            }
        }
        list.show(vec![ModelInstance {
            model: 1,
            key: 2,
            ..copy([0.0; 3], OWN, None)
        }]);
        let card = scene.picture([0.0; 3], 4.0);
        let leaf = card.at([-0.5, 0.0, 0.0]);
        let hole = card.at([0.5, 0.6, 0.0]);
        assert!(leaf[1] > leaf[0] * 1.5, "green card: {leaf:?}");
        assert!(
            (hole[0] - hole[1]).abs() < 8.0 && hole[0] > 60.0,
            "wall behind card: {hole:?}"
        );
        (before, scene.pipeline_creations())
    };
    let cold = visit(true);
    let early = visit(false);
    let late = visit(true);
    if cfg!(feature = "draw-probe") {
        assert!(
            cold.0.zip(cold.1).is_some_and(|(first, last)| last > first),
            "cold cutout should build a new finish: {cold:?}"
        );
        assert_eq!(early.1, Some(0), "the first late finish was published");
        assert_eq!(late.1, Some(0), "a later bind can borrow that finish");
    }
}

#[test]
fn returning_to_a_scene_reuses_only_submitted_models_on_this_device() {
    let Some(Opened {
        gpu,
        queue,
        capabilities,
        ..
    }) = device("hot scenes")
    else {
        return;
    };
    let scratch = Scratch::new("hot-scenes");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).expect("gate");
    });
    let visit = |queue: &wgpu::Queue, caps: &thrum_render::capabilities::DeviceContext| {
        let models = ModelInstances::new(vec![InstancedModel {
            name: "gate".into(),
            clips: vec!["Open".into(), "Away".into()],
            walks: false,
            cloths: Vec::new(),
        }]);
        let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
        config.instances = Some(models.clone());
        let mut scene = Models::open(queue, caps, [EXPOSURE, SUN_LUX], config);
        models.show(vec![copy([0.0; 3], OWN, None)]);
        let picture = scene.picture([0.0; 3], 14.0);
        assert_eq!(hue(&picture, SHUT), "red");
        assert_eq!(models.clips(0).len(), 2);
        let bytes = scene
            .stats
            .lock()
            .expect("stats")
            .swaps
            .last()
            .expect("swap")
            .uploaded_bytes;
        (bytes, scene.pipeline_creations())
    };
    let (cold, built) = visit(&queue, &capabilities);
    let (warm, reused) = visit(&queue, &capabilities);
    let (_device, other, next) = gpu
        .fresh_adapter()
        .device_with_hardware(
            thrum_test_support::Profile::Portable,
            &thrum_test_support::Restriction::default(),
            capabilities.generation(),
            &[],
        )
        .expect("independent device");
    let (replaced, rebuilt) = visit(&other, &next);
    eprintln!("scene uploads in bytes: cold {cold}, warm {warm}, new device {replaced}");
    eprintln!("scene pipelines on cold, warm, new device {built:?}, {reused:?}, {rebuilt:?}");
    if cfg!(feature = "draw-probe") {
        assert!(built.is_some_and(|count| count > 0));
        assert_eq!(reused, Some(0));
        assert_eq!(rebuilt, built);
    }
    assert!(cold > 0);
    assert_eq!(warm, 0);
    assert_eq!(replaced, cold);
}

#[test]
fn two_players_draw_opposite_rigged_copies_from_one_cooked_product() {
    let Some(Opened {
        queue,
        capabilities,
        ..
    }) = device("two model cameras")
    else {
        return;
    };
    let scratch = Scratch::new("two-model-cameras");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).expect("gate");
    });
    let list = ModelInstances::new(vec![InstancedModel {
        name: "gate".into(),
        clips: vec!["Open".into(), "Away".into()],
        walks: false,
        cloths: Vec::new(),
    }]);
    list.keep([0]);
    let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
    config.instances = Some(list.clone());
    let mut models = Models::open(&queue, &capabilities, [EXPOSURE, SUN_LUX], config);
    let initial = models.stats.lock().expect("models").swaps.len();
    let blue = InstanceLook::Painted {
        colour: [0.02, 0.02, 0.8],
        roughness: 0.8,
        metalness: 0.,
        glow: [0.; 3],
    };
    for seat in [1, 2, 2, 1] {
        let pose = Some(InstancePose::Clips(InstanceClips {
            to: at(0, 1.0),
            from: None,
            blend: 1.0,
        }));
        let red = ModelInstance {
            audience_mask: seat,
            ..copy([0.; 3], OWN, pose)
        };
        let other = ModelInstance {
            audience_mask: 3 - seat,
            key: 2,
            ..copy([0.; 3], blue, pose)
        };
        list.show(vec![red, other]);
        let mut pixels = models.split_at(OPEN);
        if seat == 2 {
            pixels.swap(0, 1);
        }
        let [[r, _, b], [x, _, z]] = pixels;
        assert!(r > 50 && r > b && z > 50 && z > x, "{pixels:?}");
    }
    models.solo();
    assert_eq!(hue(&models.first_picture(OPEN, 14.), OPEN), "red");
    assert_eq!(list.clips(0).len(), 2);
    assert_eq!(models.stats.lock().expect("product").swaps.len(), initial);
}

#[test]
fn the_mirror_keeps_the_shader_on_a_mesh_and_a_posed_skin() {
    use super::{
        shaded_surfaces,
        support::{self, Fixture, Witness},
    };
    use std::sync::{Arc, Mutex};
    use thrum_asset_gpu::{CookedAssets, Drawn, await_drawn};
    use thrum_render::{
        contribution::{FeatureTable, SecondaryViewRequest, ViewAir},
        hook::Worn,
        runtime::{FrameConfig, RenderWorld},
        synthetic::SyntheticScene,
    };

    let Some((device, queue, caps)) = super::open() else {
        return;
    };
    let fixture = Fixture {
        caps: &caps,
        device: &device,
        queue: &queue,
    };
    let scratch = Scratch::new("mirror-material");
    let store = cooked(&scratch, |source| {
        gate().write_glb(&source.join("gate.glb")).unwrap();
        let mut wall = ModelWriter::default();
        let blue = wall.material(r#"{"pbrMetallicRoughness":{"baseColorFactor":[0.03,0.03,0.8,1],"metallicFactor":0}}"#).unwrap();
        wall.node(Node::new("wall", None, [0.; 3]));
        wall.part(Part::panel([0.; 3], [1., 0., 0.], [0., 1., 0.]), Some(blue));
        wall.write_glb(&source.join("wall.glb")).unwrap();
    });
    // A monitor adds its own binding to the scene. The same models on the
    // same device still supply six entries in their own material groups.
    for sheet in [false, true] {
        let list = ModelInstances::new(vec![
            InstancedModel {
                name: "gate".into(),
                clips: vec!["Open".into(), "Away".into()],
                walks: false,
                cloths: Vec::new(),
            },
            InstancedModel {
                name: "wall".into(),
                clips: Vec::new(),
                walks: false,
                cloths: Vec::new(),
            },
        ]);
        list.keep([0, 1]);
        let mut config = CookedConfig::new(store.root().to_path_buf(), Vec::new());
        config.instances = Some(list.clone());

        let main = support::camera([0., 3., 6.], [0., 3., 8.]).with_view_sheet(sheet);
        let mirror = support::camera([0., -3., 6.], [0.; 3]);
        let mut scene = SyntheticScene::grid(1).unwrap();
        scene.instances[0].deactivate();
        scene.view = main;
        scene.sun_shadows = true;
        scene.surfaces = Some(shaded_surfaces::program());
        let request = SecondaryViewRequest::new(&mirror, [64; 2], None, ViewAir::Camera)
            .unwrap()
            .with_shadows(1, 128.)
            .unwrap();
        let mut host = pollster::block_on(RenderWorld::new(
            &caps,
            &queue,
            FrameConfig::offscreen([64; 2]),
            support::World,
            support::Source(main, support::LIGHT),
            scene,
            1.,
        ))
        .unwrap();
        let output = Arc::new(Mutex::new(None));
        let probe = Witness::View(Box::new(request)).probe(64, Arc::clone(&output));
        let reflection = Arc::new(Mutex::new(None));
        let water = Witness::View(Box::new(shaded_surfaces::plane_mirror(&mirror)))
            .probe(64, Arc::clone(&reflection));
        let assets = CookedAssets::new(config).unwrap();
        let stats = assets.stats();
        host.set_scene_contribution(Box::new(FeatureTable::new(vec![
            Box::new(assets),
            probe,
            water,
        ])))
        .unwrap();
        await_drawn(&mut host, &stats, Drawn::Any).unwrap();
        let mut picture = |copies| {
            list.show(copies);
            host.capture_pixels().unwrap();
            fixture.read(output.lock().unwrap().as_ref().unwrap())
        };
        let pose = InstancePose::Clips(InstanceClips {
            to: at(0, 0.5),
            from: None,
            blend: 1.,
        });
        let gate = copy([0.; 3], OWN, Some(pose));
        let wall = ModelInstance {
            model: 1,
            key: 2,
            ..copy([0.; 3], OWN, None)
        };
        for model in [wall, gate] {
            let plain = picture(vec![model]);
            let visible = ModelInstance {
                worn: Some(Worn::default()),
                ..model
            };
            let painted = picture(vec![visible]);
            let opaque = plain.iter().filter(|pixel| pixel[4] > 0.).count();
            let red = painted
                .iter()
                .filter(|pixel| pixel[4] > 0. && pixel[0] > 2. * (pixel[1] + pixel[2]))
                .count();
            eprintln!("model {} plain {opaque} red {red}", model.model);
            assert!(opaque > 64);
            assert!(
                red * 10 >= opaque * 9,
                "model {} lost its surface",
                model.model
            );
            let cut = picture(vec![ModelInstance {
                worn: Some(Worn {
                    shader: 1,
                    ..Worn::default()
                }),
                ..model
            }]);
            let remaining = cut.iter().filter(|pixel| pixel[4] > 0.).count();
            eprintln!("model {} cut {remaining}", model.model);
            assert!(remaining > 0 && remaining < opaque);
            for (i, pixel) in cut.iter().enumerate() {
                assert_eq!(pixel[4] > 0., i % 64 >= 32 && plain[i][4] > 0.);
            }
            let hidden = picture(vec![ModelInstance {
                audience_mask: 2,
                ..visible
            }]);
            assert!(hidden.iter().all(|pixel| pixel[4] == 0.));

            // Keep the eye on this seat and a water reflection active together.
            let coverage =
                |pixels: &[[f32; 8]]| pixels.iter().filter(|pixel| pixel[4] > 0.).count();
            let reflected = || fixture.read(reflection.lock().unwrap().as_ref().unwrap());
            for body in [model, visible] {
                picture(vec![body]);
                let first = reflected();
                let owner = picture(vec![ModelInstance {
                    audience_mask: !1,
                    ..body
                }]);
                let water = reflected();
                let private = picture(vec![ModelInstance {
                    audience_mask: 1,
                    ..body
                }]);
                let hits = [
                    coverage(&first),
                    coverage(&owner),
                    coverage(&water),
                    coverage(&reflected()),
                ];
                eprintln!(
                    "first person, model {} custom {}: {hits:?}",
                    body.model,
                    body.worn.is_some()
                );
                assert!(hits[0] > 64 && coverage(&private) > 64);
                assert_eq!(hits, [hits[0], 0, hits[0], 0]);
                assert!(first == water, "the world body changed in the mirror");
            }
        }
    }
}
