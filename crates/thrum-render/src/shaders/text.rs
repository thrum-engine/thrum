//! Stable WGSL fragments with source markers for the ABI checks.

/// A source marker gives reflected declarations a file identity across compositions.
macro_rules! wgsl {
    (@lighting_constants) => {
        include_str!(concat!(env!("OUT_DIR"), "/lighting_constants.wgsl"))
    };
    ("records/shadow_cascades.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/sun_cascade_layout.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/shadow_cascades.wgsl"),
        )
    };
    ("present.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/srgb.wgsl")),
            $crate::shaders::text::wgsl!(@file "present.wgsl"),
        )
    };
    ("synthetic/display/srgb.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/srgb.wgsl")),
            $crate::shaders::text::wgsl!(@file "synthetic/display/srgb.wgsl"),
        )
    };
    ("atmosphere/common.wgsl") => {
        $crate::shaders::text::wgsl!(@atmosphere_common $crate::shaders::text::wgsl!(@bytes "atmosphere/sky_azimuth.wgsl"))
    };
    (@atmosphere_common $azimuth:expr) => {
        concat!("const ENVIRONMENT_GROUP: u32 = 0u;\n", $crate::shaders::text::wgsl!(@common_body $azimuth))
    };
    (@common_body $azimuth:expr) => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/atmosphere_luts.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/observer.wgsl"),
            "\n// thrum-wgsl-source: atmosphere/common.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "atmosphere/common.wgsl"),
            $azimuth,
            $crate::shaders::text::wgsl!(@bytes "atmosphere/sky_projection.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    ("atmosphere/geometry.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/atmosphere_geometry.wgsl")),
            $crate::shaders::text::wgsl!(@file "atmosphere/geometry.wgsl"),
        )
    };
    ("atmosphere/products_aerial_far.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/sun.wgsl")),
            $crate::shaders::text::wgsl!(@file "atmosphere/products_aerial_far.wgsl"),
        )
    };
    ("atmosphere/sky.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/sun.wgsl")),
            "\n// thrum-wgsl-source: atmosphere/sky.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "atmosphere/sky.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/sky_draw.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    ("atmosphere/volume_sky.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/sun.wgsl")),
            $crate::shaders::text::wgsl!(@file "atmosphere/sky.wgsl"),
            $crate::shaders::text::wgsl!(@file "atmosphere/volume_sky.wgsl"),
        )
    };
    ("atmosphere/transport.wgsl") => {
        concat!(
            "\n// thrum-wgsl-source: atmosphere/transport.wgsl\n",
            $crate::shaders::text::wgsl!(@transport "atmosphere/transport_extinction.wgsl", "atmosphere/transport_scattering.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    (@transport $extinction:literal, $scattering:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@transport_core $extinction, $scattering),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/transport_lit.wgsl"),
        )
    };
    (@transport_core $extinction:literal, $scattering:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@bytes "atmosphere/transport.wgsl"),
            $crate::shaders::text::wgsl!(@bytes $extinction),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/transport_segments.wgsl"),
            $crate::shaders::text::wgsl!(@bytes $scattering),
        )
    };
    ("atmosphere/lut.wgsl") => {
        concat!(
            "\n// thrum-wgsl-source: atmosphere/lut.wgsl\n",
            $crate::shaders::text::wgsl!(@lut "atmosphere/lut_multiple.wgsl", "atmosphere/lut_sky_view.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    (@lut $multiple:literal, $sky_view:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@bytes "atmosphere/lut.wgsl"),
            $crate::shaders::text::wgsl!(@bytes $multiple),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/lut_sky_transport.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/lut_open_sky.wgsl"),
            $crate::shaders::text::wgsl!(@bytes $sky_view),
        )
    };
    ("atmosphere/aerial.wgsl") => {
        concat!(
            "\n// thrum-wgsl-source: atmosphere/aerial.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "atmosphere/aerial.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/aerial_main.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    ("atmosphere/storage.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/atmosphere_storage.wgsl")),
            $crate::shaders::text::wgsl!(@file "atmosphere/storage.wgsl"),
        )
    };
    (@drawn $plane:literal) => {
        concat!(
            "\n// thrum-wgsl-source: synthetic/drawn.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic/drawn.wgsl"),
            $plane,
            "}\n// thrum-wgsl-end\n"
        )
    };
    ("synthetic.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@raw_surface),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/gather_mapped_sun.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/local_mapped_sun.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/flat_aperture.wgsl")
        )
    };
    (@no_reflections) => {
        concat!(
            $crate::shaders::text::wgsl!(@file "synthetic/forward/no_motion.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/no_reflection.wgsl")
        )
    };
    (@solid_light) => {
        concat!(
            $crate::shaders::text::wgsl!(@file "synthetic/forward/solid.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/no_back_light.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/front_sun.wgsl")
        )
    };
    (@local_light) => {
        concat!(
            $crate::shaders::text::wgsl!(@file "synthetic/forward/sky_light.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/unmapped_lamps.wgsl"),
            $crate::shaders::text::wgsl!(@no_reflections)
        )
    };
    (@raw_surface) => {
        concat!(
            $crate::shaders::text::wgsl!(@local_light),
            $crate::shaders::text::wgsl!(@solid_light),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/table.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/no_sheet.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/quad.wgsl"),
            $crate::shaders::text::wgsl!(@drawn ""),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/mapped.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/clear_sky.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/height.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/no_field.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/dry_surface.wgsl"),
            $crate::shaders::text::wgsl!(@opaque_forward dry, $crate::shaders::text::wgsl!(@bytes "synthetic/forward/default_sun.wgsl"), colour)
        )
    };
    (@opaque_indirect colour) => { $crate::shaders::text::wgsl!(@indirect colour, "") };
    (@opaque_indirect ambient) => { $crate::shaders::text::wgsl!(@indirect ambient, "") };
    (@opaque_indirect lit) => { $crate::shaders::text::wgsl!(@indirect colour, " + (1.0 - clamp(transmission.w, 0.0, 1.0)) * screen_bounce_light(input, surface_base, metalness, surface_ao)") };
    (@opaque_indirect contact) => { $crate::shaders::text::wgsl!(@indirect ambient, " + (1.0 - clamp(transmission.w, 0.0, 1.0)) * screen_bounce_light(input, surface_base, metalness, surface_ao)") };
    (@opaque_output lit) => { $crate::shaders::text::wgsl!(@opaque_output colour) };
    (@opaque_output contact) => { $crate::shaders::text::wgsl!(@opaque_output ambient) };
    (@indirect colour, $extra:literal) => {
        concat!(
        "    let indirect = surface_indirect(surface_base,metalness,roughness,n,v,surface_ao,input.world_position,input.position,transmission)", $extra, ";\n")
    };
    (@indirect ambient, $extra:literal) => {
        concat!(
        "    let contact = ambient_contact(input);
    let response = ambient_indirect(surface_base,metalness,roughness,n,v,surface_ao,input.world_position,input.position,contact,transmission);
    let indirect = response.indirect", $extra, ";\n")
    };
    (@opaque_output colour) => {
        "    return vec4(clamp(aerial*scene_storage_scale(),vec3(0.0),vec3(MAX_FINITE_HALF)),1.0);\n"
    };
    (@opaque_output ambient) => {
        "    if contact == 1.0 {
        return vec4(clamp(aerial*scene_storage_scale(),vec3(0.0),vec3(MAX_FINITE_HALF)),1.0);
    }
    return ambient_output(aerial, response.loss, input.world_position, input.position);
"
    };
    (@opaque_air dry) => {
        "    let aerial = aerial_colour(bounded, input.world_position, input.position);\n"
    };
    (@opaque_air wet) => {
        "    let aerial = sun_path_aerial(bounded, input.world_position, input.position, submerged);\n"
    };
    // One opaque surface body with a Sun path and an optional occlusion loss.
    (@opaque_forward $path:ident, $sun:expr, $store:ident) => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/cluster.wgsl")),
            include_str!(concat!(env!("OUT_DIR"), "/scene_shadows.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/view.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/view_aux.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/presented_instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/mesh_vertex.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/history.wgsl"),
            $crate::shaders::text::wgsl!("records/shadow_cascades.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/cluster_head.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/plant_dissolve.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/material.wgsl"),
            "\n// thrum-wgsl-source: synthetic.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/material_surface.wgsl"),
            $sun,
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/material_lighting.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/opaque_input.wgsl"),
            $crate::shaders::text::wgsl!(@opaque_indirect $store),
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/opaque_store.wgsl"),
            $crate::shaders::text::wgsl!(@opaque_air $path),
            $crate::shaders::text::wgsl!(@opaque_output $store),
            "}\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/opaque_output.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    (@diffuse_producer $body:expr) => {
        concat!(
                concat!(
                    $crate::shaders::text::wgsl!("atmosphere/storage.wgsl"),
                    "\n",
                    concat!(
                        $crate::shaders::text::wgsl!("atmosphere/geometry.wgsl"),
                        "\n",
                        $crate::shaders::text::wgsl!("atmosphere/common.wgsl")
                    )
                ),
                "\n",
                $crate::shaders::text::wgsl!("atmosphere/irradiance.wgsl"),
                "\n",
                $crate::shaders::text::wgsl!("environment_light.wgsl"),
                "\n",
                $body
            )
    };
    (@reflection_product $decode:literal) => {
        concat!(
            "\n// thrum-wgsl-source: atmosphere/products_reflection.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "atmosphere/products_reflection.wgsl"),
            $decode,
            $crate::shaders::text::wgsl!(@bytes "atmosphere/products_reflection_result.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    (@environment_terms $decode:literal, $backface:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/environment_terms.wgsl"),
            $backface,
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/environment_reflection.wgsl"),
            $decode,
            $crate::shaders::text::wgsl!(@bytes "synthetic/forward/environment_surface.wgsl"),
        )
    };
    ("synthetic_environment.wgsl") => {
        $crate::shaders::text::wgsl!(@environment_surface "    let environment=decode_sky_light(encoded,aerial_frame.sun_lux.w*aerial_frame.colour_brightness.rgb*seen_brightness(aerial_frame,encoded.rgb/SKY_LUT_GAIN));\n")
    };
    (@environment_surface $decode:literal) => {
        concat!(
            "\n// thrum-wgsl-source: synthetic_environment.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic_environment.wgsl"),
            $crate::shaders::text::wgsl!(@environment_terms $decode, "    if nov<=0.0 || far_field.x>1e30 { return vec3(0.0); }\n"),
            "    return ",
            $crate::shaders::text::wgsl!(@unoccluded_environment),
            ";\n}\n",
            "\n// thrum-wgsl-end\n",
        )
    };
    (@unoccluded_environment) => { "diffuse+ao*(env_share+hit_share)*ess" };
    (@ambient_environment) => {
        $crate::shaders::text::wgsl!(@ambient_environment_terms "    let environment=decode_sky_light(encoded,aerial_frame.sun_lux.w*aerial_frame.colour_brightness.rgb*seen_brightness(aerial_frame,encoded.rgb/SKY_LUT_GAIN));\n")
    };
    (@ambient_environment_terms $decode:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@bytes "synthetic/raytrace/ambient_environment_entry.wgsl"),
            $crate::shaders::text::wgsl!(@environment_terms $decode, "    if nov<=0.0 || far_field.x>1e30 { return AmbientResponse(vec3(0.0), vec3(0.0)); }\n"),
            "\n    let unoccluded = ",
            $crate::shaders::text::wgsl!(@unoccluded_environment),
            ";\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic/raytrace/ambient_environment_result.wgsl"),
        )
    };
    ("synthetic/air_shadow.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/air_shadow.wgsl")),
            $crate::shaders::text::wgsl!("records/shadow_cascades.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/air_shadow.wgsl"),
        )
    };
    ("synthetic/cluster.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/cluster.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/cluster_head.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/cluster.wgsl"),
        )
    };
    ("synthetic/exposure.wgsl") => {
        $crate::shaders::text::wgsl!(@exposure_body "                ev = clamp(raw_ev, parameters.z, parameters.w);\n                inverse = CAMERA_EXPOSURE_NORMALIZATION * exp2(ev);\n                flags = 0u;\n")
    };
    (@exposure_body $resolve:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/exposure_modes.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/exposure.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/exposure_light.wgsl"),
            "\n// thrum-wgsl-source: synthetic/exposure.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic/exposure.wgsl"),
            $resolve,
            $crate::shaders::text::wgsl!(@bytes "synthetic/exposure_result.wgsl"),
            "\n// thrum-wgsl-end\n",
        )
    };
    ("synthetic/history_gpu.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/history.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/history.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/presented_instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/history_gpu.wgsl"),
        )
    };
    ("synthetic/raytrace/view.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@file "synthetic/raytrace/view.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/view_aux.wgsl"),
        )
    };
    ("synthetic/reference.wgsl") => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/reconstruction.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/reconstruction.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/reference.wgsl"),
        )
    };
    ("synthetic/shadow.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@file "records/shadow_view.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/presented_instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/mesh_vertex.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/shadow.wgsl"),
        )
    };
    ("synthetic/lamp_shadows/casters.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@file "records/shadow_view.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/presented_instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/mesh_vertex.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/lamp_shadows/casters.wgsl"),
        )
    };
    ("synthetic/stars.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            $crate::shaders::text::wgsl!(@file "records/observer.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/exposure.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/stars.wgsl"),
        )
    };
    ("synthetic/taau.wgsl") => {
        $crate::shaders::text::wgsl!(@reconstruction "false")
    };
    (@reconstruction $volume:literal) => {
        concat!(
            "const VOLUME_RECONSTRUCTION: bool = ", $volume, ";\n",
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/reconstruction.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/reconstruction.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/exposure.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/taau/skyline.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/taau.wgsl"),
        )
    };
    ("synthetic/temporal.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@file "records/exposure.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/temporal.wgsl"),
        )
    };
    ("synthetic_aerial.wgsl") => {
        $crate::shaders::text::wgsl!(@aerial_sample_and_decode "synthetic_aerial_decode.wgsl")
    };
    (@aerial_sample_and_decode $decode:literal) => {
        concat!(
            $crate::shaders::text::wgsl!(@file "records/observer.wgsl"),
            "\n// thrum-wgsl-source: synthetic_aerial.wgsl\n",
            $crate::shaders::text::wgsl!(@bytes "synthetic_aerial.wgsl"),
            $crate::shaders::text::wgsl!(@file "atmosphere/aerial_record.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic/forward/aerial_uv.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "synthetic_aerial_sample.wgsl"),
            $crate::shaders::text::wgsl!(@bytes "atmosphere/aerial_beyond.wgsl"),
            $crate::shaders::text::wgsl!(@bytes $decode),
            "\n// thrum-wgsl-end\n",
        )
    };
    ("synthetic_display.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@lighting_constants),
            include_str!(concat!(env!("OUT_DIR"), "/display_selectors.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/exposure.wgsl"),
            $crate::shaders::text::wgsl!(@file "synthetic_display.wgsl"),
        )
    };
    ("visibility.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@visibility_body),
            "\nfn secondary_in_view(bounds: Bounds) -> bool { return true; }\n",
        )
    };
    (@visibility_body) => {
        concat!(
            include_str!(concat!(env!("OUT_DIR"), "/visibility.wgsl")),
            $crate::shaders::text::wgsl!(@file "records/view.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/serials.wgsl"),
            $crate::shaders::text::wgsl!(@file "records/presented_instance.wgsl"),
            $crate::shaders::text::wgsl!(@file "visibility.wgsl"),
        )
    };
    ("visibility/casters.wgsl") => {
        concat!(
            $crate::shaders::text::wgsl!(@file "records/shadow_view.wgsl"),
            $crate::shaders::text::wgsl!(@file "visibility/casters.wgsl"),
        )
    };
    ($path:literal) => {
        $crate::shaders::text::wgsl!(@file $path)
    };
    (@file $path:literal) => {
        concat!("\n// thrum-wgsl-source: ", $path, "\n", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/", $path)), "\n// thrum-wgsl-end\n")
    };
    (@bytes $path:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/", $path))
    };
}
pub(crate) use wgsl;
