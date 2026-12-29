//! The atmosphere's transport kernels and the aerosol record they optionally sample.
use super::spectrum::EARTH;
use crate::shaders::wgsl;

pub(super) const AEROSOL_BINDING: u32 = 8;
pub(super) const LUT_SHADER: &str = concat!(
    concat!(
        wgsl!("atmosphere/storage.wgsl"),
        "\n",
        concat!(
            wgsl!("atmosphere/geometry.wgsl"),
            "\n",
            wgsl!("atmosphere/common.wgsl")
        )
    ),
    "\n",
    wgsl!("atmosphere/transport.wgsl"),
    "\n",
    wgsl!("atmosphere/night.wgsl"),
    "\n",
    wgsl!("atmosphere/lut.wgsl"),
    "\n",
    wgsl!("atmosphere/ground.wgsl")
);
pub(crate) fn lut_source() -> String {
    EARTH.shader(LUT_SHADER)
}

pub(crate) fn aerosol_lut_source() -> String {
    assemble(concat!(
        wgsl!(@lut "atmosphere/aerosol_multiple.wgsl", "atmosphere/aerosol_sky_view.wgsl"),
        wgsl!("atmosphere/ground.wgsl")
    ))
}

pub(crate) fn aerial_chart_source() -> String {
    aerial_source(wgsl!("atmosphere/aerosol_aerial.wgsl"))
}

pub(super) fn aerial_source(entry: &str) -> String {
    assemble(&format!(
        "{}\n{entry}",
        wgsl!(@bytes "atmosphere/aerial.wgsl")
    ))
}

fn assemble(entry: &str) -> String {
    let body = format!(
        "{}{}{}{}{}{}{}\n{entry}",
        wgsl!("atmosphere/storage.wgsl"),
        wgsl!("atmosphere/geometry.wgsl"),
        wgsl!("atmosphere/common.wgsl"),
        wgsl!(@transport_core "atmosphere/aerosol_extinction.wgsl", "atmosphere/aerosol_scattering.wgsl"),
        wgsl!("atmosphere/aerosol_lit.wgsl"),
        wgsl!("atmosphere/night.wgsl"),
        wgsl!("atmosphere/night_aerosol.wgsl"),
    );
    let transport = EARTH.shader(&body);
    format!(
        "{}\n@group(0) @binding({AEROSOL_BINDING}) var<uniform> aerosol: AerosolUniform;\n{transport}",
        wgsl!("records/aerosol.wgsl")
    )
}
