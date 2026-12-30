use crate::atmosphere::spectrum::EARTH;
use crate::{
    atmosphere::aerosol::Aerosol, binding, lighting::programs::Shader, records::AerosolUniform,
};

use crate::atmosphere::transport::AEROSOL_BINDING as BINDING;

pub(in crate::atmosphere) const BYTES: u64 = size_of::<AerosolUniform>() as u64;

impl AerosolUniform {
    fn new(aerosol: Aerosol) -> Self {
        let extinction = aerosol.band_extinction();
        let scattering = if aerosol == Aerosol::default() {
            [EARTH.mie_scattering; 8]
        } else {
            extinction.map(|sigma| sigma * aerosol.scattered())
        };
        Self {
            extinction: bytemuck::cast(extinction),
            scattering: bytemuck::cast(scattering),
            surface_extinction: [680.0, 550.0, 440.0, 550.0]
                .map(|wavelength| aerosol.extinction_at(wavelength)),
            asymmetry: [aerosol.asymmetry(); 4],
        }
    }
}

pub(super) fn write(queue: &wgpu::Queue, buffer: &wgpu::Buffer, aerosol: Aerosol) {
    queue.write_buffer(buffer, 0, bytemuck::bytes_of(&AerosolUniform::new(aerosol)));
}

pub(super) fn layout() -> wgpu::BindGroupLayoutEntry {
    binding::uniform(BINDING, wgpu::ShaderStages::COMPUTE, BYTES)
}

pub(super) fn entry(buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: BINDING,
        resource: buffer.as_entire_binding(),
    }
}

pub(super) fn compile(
    device: &crate::device::PipelineDevice,
    shader: Shader,
    label: &str,
    aerosol: Option<&wgpu::Buffer>,
) -> crate::device::PipelineInput<wgpu::ShaderModule> {
    if aerosol.is_none() {
        return shader.compile(device, label);
    }
    match shader {
        Shader::AtmosphereLuts => Shader::AtmosphereAerosolLuts,
        Shader::AtmosphereAerial => Shader::AtmosphereAerosolAerial,
        _ => unreachable!("aerosol is a variant of the atmosphere compute stages"),
    }
    .compile(device, label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_aerosol_record_matches_the_compiled_shaders() {
        for shader in [
            Shader::AtmosphereAerosolLuts,
            Shader::AtmosphereAerosolAerial,
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&shader.source()).expect("WGSL");
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .expect("portable module");
            let ty = module
                .types
                .iter()
                .find_map(|(_, ty)| (ty.name.as_deref() == Some("AerosolUniform")).then_some(ty))
                .expect("aerosol record");
            let wgpu::naga::TypeInner::Struct { members, span } = &ty.inner else {
                panic!("aerosol struct");
            };
            assert_eq!(u64::from(*span), BYTES);
            assert_eq!(
                members
                    .iter()
                    .map(|member| member.offset as usize)
                    .collect::<Vec<_>>(),
                [
                    std::mem::offset_of!(AerosolUniform, extinction),
                    std::mem::offset_of!(AerosolUniform, scattering),
                    std::mem::offset_of!(AerosolUniform, surface_extinction),
                    std::mem::offset_of!(AerosolUniform, asymmetry),
                ]
            );
        }
    }
}
