use super::*;

const PLAIN: &str = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";

fn refused(file: &str) -> HookError {
    SurfaceShader::new("assets/a.wgsl", file).unwrap_err()
}

#[test]
fn a_surface_that_changes_nothing_is_a_whole_file() {
    let shader = SurfaceShader::new("assets/a.wgsl", PLAIN).unwrap();
    assert!(!shader.cuts() && shader.reach().is_none() && !shader.keeps_changing());
    assert!(!shader.casts_its_own());
}

#[test]
fn a_file_says_by_itself_what_it_does_to_a_shape() {
    let dissolve = "struct Inputs { gone: f32 }
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.there = thrum_noise(sample.place * 6.0) > inputs.gone;
    return surface;
}";
    let shader = SurfaceShader::new("assets/a.wgsl", dissolve).unwrap();
    assert!(shader.cuts() && shader.casts_its_own() && !shader.keeps_changing());
    let flag = "const REACH = 0.4;
fn move_surface(sample: PointSample) -> vec3<f32> {
    return vec3(0.0, 0.0, REACH * sin(thrum.scene_time + sample.place.x));
}
fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
    let shader = SurfaceShader::new("assets/a.wgsl", flag).unwrap();
    assert_eq!(shader.reach(), Some(0.4));
    assert!(shader.keeps_changing() && !shader.cuts());
}

#[test]
fn a_refusal_names_the_line_of_the_file() {
    let wrong = "// Lava.
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.glow = 1.0;
    return surface;
}";
    assert_eq!(refused(wrong).line, 4);
    let signature = refused("fn shade_surface(at: vec3<f32>) -> vec3<f32> { return at; }");
    assert!(
        signature.message.contains(Function::Surface.signature()),
        "{signature}"
    );
    let global = refused(&format!("{PLAIN}\nvar<private> held: f32;"));
    assert_eq!(global.line, 2);
    assert!(
        global.message.starts_with("a surface shader declares no"),
        "{global}"
    );
    let far = refused(&format!(
        "{PLAIN}\n\nfn move_surface(sample: PointSample) -> vec3<f32> {{ return sample.normal; }}"
    ));
    assert_eq!(far.line, 3);
    assert!(far.message.contains("const REACH: f32 = 0.5;"), "{far}");
    let taken = refused(&format!(
        "{PLAIN}\nfn laid_brick() -> f32 {{ return 1.0; }}"
    ));
    assert_eq!(taken.line, 2);
    assert!(taken.message.contains("another name"), "{taken}");
}

#[test]
fn a_thing_reads_its_own_value_over_everybodys() {
    let file = "struct Inputs { gone: f32, tint: vec3<f32> }
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.color = inputs.tint * inputs.gone;
    return surface;
}";
    let shaders = SurfaceShaders::new(vec![SurfaceShader::new("assets/a.wgsl", file).unwrap()]);
    shaders.give(
        0,
        &[
            HookValue {
                name: "gone",
                components: 1,
                value: [0.25, 0.0, 0.0, 0.0],
            },
            HookValue {
                name: "tint",
                components: 3,
                value: [1.0, 2.0, 3.0, 0.0],
            },
        ],
    );
    let floats = |worn: &Worn| -> [f32; 8] {
        let block = shaders.block(worn);
        std::array::from_fn(|at| f32::from_le_bytes(block[at * 4..at * 4 + 4].try_into().unwrap()))
    };
    let mut worn = Worn::default();
    assert_eq!(floats(&worn), [0.25, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 0.0]);
    worn.own[1] = (field_key("gone"), 0.75);
    // A vector and a field that the file has not are nobody's own.
    worn.own[2] = (field_key("tint"), 9.0);
    worn.own[3] = (field_key("level"), 9.0);
    assert_eq!(floats(&worn), [0.75, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 0.0]);
}

#[test]
fn a_row_changes_its_part_with_what_it_wears() {
    let cut = "fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.there = sample.uv.x > 0.5;
    return surface;
}";
    let read = |file| SurfaceShader::new("assets/a.wgsl", file).unwrap();
    let shaders = SurfaceShaders::new(vec![read(PLAIN), read(cut)]);
    let (first, parts) = shaders.parts(None).unwrap();
    assert!(parts.is_empty() && shaders.parts(Some(first)).is_none());
    let worn = |shader| {
        Some(Worn {
            shader,
            ..Worn::default()
        })
    };
    shaders.wear(1, worn(0));
    shaders.wear(2, worn(1));
    let (second, parts) = shaders.parts(Some(first)).unwrap();
    assert_eq!(parts, [Part::Plain, Part::Lit, Part::Shaped]);
    // Its own values change nothing of where it is drawn.
    let mut own = worn(1).unwrap();
    own.own[0] = (field_key("gone"), 0.5);
    shaders.wear(2, Some(own));
    assert!(shaders.parts(Some(second)).is_none());
    shaders.install(vec![read(PLAIN), read(PLAIN)]);
    assert_eq!(shaders.parts(Some(second)).unwrap().1[2], Part::Lit);
}

#[test]
fn a_picture_shader_is_checked_in_the_display_that_draws_it() {
    let file = "struct Inputs { steps: f32, ink: vec3<f32> }
fn shade_picture(sample: PictureSample) -> vec3<f32> {
    let flat = floor(sample.color * inputs.steps) / inputs.steps;
    let far = thrum_depth(sample.uv + 1.0 / sample.size) - sample.depth;
    let line = max(thrum_edge(sample.uv, 2.0), step(0.5, far));
    let beside = thrum_picture(sample.uv) * thrum.time * sample.world.x;
    return mix(flat + beside, inputs.ink, line * f32(thrum_tag(sample.uv) + sample.tag));
}";
    let shader = PictureShader::new("assets/toon.wgsl", file).unwrap();
    assert_eq!(shader.inputs()[1].offset, 16);
    let refused = |file: &str| PictureShader::new("assets/toon.wgsl", file).unwrap_err();
    let wrong = refused(&file.replace("sample.depth;", "sample.deep;"));
    assert_eq!((wrong.line, wrong.file.as_str()), (4, "assets/toon.wgsl"));
    let taken = refused(&format!(
        "{file}\nfn filmic(at: f32) -> f32 {{ return at; }}"
    ));
    assert_eq!(taken.line, 9);
    assert!(taken.message.contains("a `filmic` here already"), "{taken}");
    let signature =
        refused("fn shade_picture(at: vec2<f32>) -> vec4<f32> { return vec4(at, at); }");
    assert!(
        signature.message.contains(Function::Picture.signature()),
        "{signature}"
    );
}

#[test]
fn a_file_that_draws_nothing_is_told_of_each_function() {
    let nothing = checked("assets/a.wgsl", "fn shade(at: f32) -> f32 { return at; }").unwrap_err();
    for function in Function::ALL {
        assert!(nothing.message.contains(function.signature()), "{nothing}");
    }
    assert_eq!(
        checked("assets/a.wgsl", PLAIN).unwrap().0,
        Function::Surface
    );
}

#[test]
fn a_vertex_hook_cannot_take_a_fragment_derivative() {
    let bad = format!(
        "{PLAIN}\nconst REACH = 0.25;\nfn move_surface(s: PointSample) -> vec3<f32> {{ return dpdx(s.place); }}"
    );
    let error = refused(&bad);
    assert_eq!(error.file, "assets/a.wgsl");
    assert!(
        error.message.contains("stage") || error.message.contains("vertex"),
        "{error}"
    );
}
