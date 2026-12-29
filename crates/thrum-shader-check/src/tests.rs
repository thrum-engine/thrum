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
fn a_picture_shader_is_checked_against_the_display_interface() {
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

#[test]
fn the_fragment_cost_limit_follows_every_expanded_call_and_saturates() {
    use std::fmt::Write as _;
    let mut body = "fn layer0(a: f32) -> f32 { return sin(a); }\n".to_owned();
    for depth in 1..=68 {
        let prev = depth - 1;
        writeln!(
            body,
            "fn layer{depth}(a: f32)-> f32 {{return layer{prev}(a) + layer{prev}(a+1.0);}}"
        )
        .unwrap();
        if matches!(depth, 3 | 16 | 68) {
            let code = format!(
                "{body}fn shade_sprite(s: SpriteSample) -> vec4f {{return s.color * layer{depth}(s.uv.x);}}"
            );
            let checked = SpriteShader::new("cost.wgsl", &code);
            if depth == 3 {
                checked.unwrap();
            } else {
                let why = checked.unwrap_err();
                assert!(why.message.contains("operations"), "{why}");
            }
        }
    }
}

#[test]
fn reserved_names_and_stage_permissions_are_checked_without_a_device() {
    for source in [
        "const SPRITE_BOX = 1u; fn shade_sprite(s: SpriteSample) -> vec4f { return s.color; }",
        "fn shade_sprite(s: SpriteSample) -> vec4f { workgroupBarrier(); return s.color; }",
        "fn shade_picture(s: PictureSample) -> vec3f { workgroupBarrier(); return s.color; }",
        "struct Inputs { value:f32 } const made_values = 0u; fn shade_picture(s: PictureSample) -> vec3f {return s.color;}",
    ] {
        assert!(checked("bad.wgsl", source).is_err(), "{source}");
    }
}

#[test]
fn the_diagnostic_follows_the_declaration_past_a_mention_in_a_comment() {
    let hook = "// fn shade_surface at the wrong line\n/* café */\n  fn shade_surface() {}";
    let at = Placed {
        name: "water.wgsl",
        hook,
        function: Function::Surface,
        prefix: 0,
    };
    let error = at.at_function("wrong signature");
    assert_eq!((error.line, error.column), (3, 6));
}
