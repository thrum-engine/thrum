//! Text shared by the display pass and the authoring-time picture shader check.

use super::text::wgsl;
use thrum_shader_check::PictureShader;

/// The text of a display pass. `$picture` says how it reads the scene and what film that lands on, and
/// `glow` that the lens's glow is added.
macro_rules! display_text {
    ($picture:expr) => {
        display_text!(@ $picture, wgsl!("synthetic/display/no_glow.wgsl"))
    };
    ($picture:expr, glow) => {
        display_text!(
            @ $picture,
            concat!(
                wgsl!("synthetic/camera_bloom/source.wgsl"),
                "\n",
                wgsl!("synthetic/display/glow.wgsl")
            )
        )
    };
    (@ $picture:expr, $glow:expr) => {
        concat!(
            wgsl!("synthetic/display/srgb.wgsl"),
            "\n",
            wgsl!("synthetic/display/neutral_highlights.wgsl"),
            "\n",
            wgsl!("synthetic/display/filmic.wgsl"),
            "\n",
            wgsl!("synthetic/display/standard.wgsl"),
            "\n",
            wgsl!("synthetic_display.wgsl"),
            "\n",
            $glow,
            "\n",
            $picture
        )
    };
}

pub(crate) const SHADER: &str = display_text!(wgsl!("synthetic/display/plain.wgsl"));
/// The same for a picture with a glow.
pub(crate) const GLOW_SHADER: &str = display_text!(wgsl!("synthetic/display/plain.wgsl"), glow);

pub(crate) const DISPLAY_REFERRED_SHADER: &str = concat!(
    wgsl!("synthetic/display/srgb.wgsl"),
    "\n",
    wgsl!("synthetic/display/display_referred.wgsl"),
);

/// How much further out the scene is read in a corner than in the middle at full `bend`.
pub(crate) const BEND: f32 = 0.25;
/// How far red and blue part from green at full `fringe`.
const FRINGE: f32 = 0.01;
/// The size of a grain in pixels, in a picture of up to 1,080 lines.
const GRAIN: f32 = 1.25;
/// How far the strongest grain lifts a colour, in the square root of its light.
const ROUGH: f32 = 0.1;

/// The text of a display through the lens, of a picture with a glow or without one.
pub(crate) fn lens(glow: bool) -> String {
    let mut text = library(glow);
    text.push_str("\nfn picture_film(colour: vec3<f32>, at: vec2<f32>, headroom: f32) -> vec3<f32> {\n    return lens_film(colour, at, headroom);\n}\n");
    text
}

/// The same film stage is also the input to a game's own picture.
fn library(glow: bool) -> String {
    let display = if glow {
        display_text!(wgsl!("synthetic/display/lens.wgsl"), glow)
    } else {
        display_text!(wgsl!("synthetic/display/lens.wgsl"))
    };
    format!(
        "const LENS_BEND: f32 = {BEND:?};\nconst LENS_FRINGE: f32 = {FRINGE:?};\nconst LENS_GRAIN: f32 = {GRAIN:?};\nconst LENS_ROUGH: f32 = {ROUGH:?};\n{display}",
    )
}

/// The text of a display that a game's file draws over, or none does.
pub(crate) fn made(shader: Option<&PictureShader>, glow: bool) -> String {
    let made = if let Some(shader) = shader {
        let values = if shader.inputs().is_empty() {
            ["", ""]
        } else {
            [
                "@group(0) @binding(12) var<uniform> made_values: Inputs;\n",
                "    inputs = made_values;\n",
            ]
        };
        format!(
            "{}const MADE_BY_THE_GAME: bool = true;\n\
             fn made_by_the_game(colour: vec3<f32>, at: vec2<f32>) -> vec3<f32> {{\n\
             \x20   thrum = ThrumClocks(made.clocks.x, made.clocks.y);\n{}\
             \x20   let size = vec2<f32>(textureDimensions(scene));\n\
             \x20   let uv = at / size;\n\
             \x20   let behind = made_behind(uv);\n\
             \x20   let metres = made_metres(made_depth_at(behind));\n\
             \x20   let place = behind / made.drawn.xy * vec2(2.0, -2.0) + vec2(-1.0, 1.0);\n\
             \x20   let ray = made.ahead.xyz + made.across.xyz * place.x + made.up.xyz * place.y;\n\
             \x20   return shade_picture(PictureSample(colour, uv, size, metres, made.eye.xyz + ray * metres, thrum_tag(uv)));\n\
             }}\n",
            values[0], values[1],
        )
    } else {
        "const MADE_BY_THE_GAME: bool = false;\n\
         fn made_by_the_game(colour: vec3<f32>, at: vec2<f32>) -> vec3<f32> { return colour; }\n"
            .to_owned()
    };
    // The game's file begins the module, so that its lines are one more than their own numbers.
    format!(
        "{}{}{}\n{made}",
        shader.map_or("", PictureShader::head),
        library(glow),
        [
            wgsl!("synthetic/display/made.wgsl"),
            wgsl!(@file "synthetic/display/edge.wgsl")
        ]
        .concat(),
    )
}
