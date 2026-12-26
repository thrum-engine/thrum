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
    shaders.replace(vec![read(PLAIN), read(PLAIN)]);
    assert_eq!(shaders.parts(Some(second)).unwrap().1[2], Part::Lit);
}
