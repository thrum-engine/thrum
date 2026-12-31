"""Each isolated proof owns its Cargo binary, features, case name and source inputs."""
from dataclasses import dataclass, replace
from functools import cached_property
import subprocess

from cargo_profiles import PAGE_INPUTS


@dataclass(frozen=True)
class Case:
    package: str
    features: str | None  # None reuses the features that ./dev quick gives the package.
    name: str
    integration: str | None = None
    inputs: tuple[str, ...] = ()

    @property
    def directory(self):
        return "tests" if self.integration else "src"

    @cached_property
    def source_paths(self):
        """Every exact path belonging to this case, even if the change removed the file."""
        package = f"crates/{self.package}/"
        folder = package + self.directory + "/"
        paths = {package + "Cargo.toml", package + "build.rs", folder + (self.integration or "lib") + ".rs"}
        # A Rust module can live inline in any ancestor, in name.rs or in name/mod.rs.
        for part in self.name.split("::")[:-1]:
            folder += part
            paths.update((folder + ".rs", folder + "/mod.rs"))
            folder += "/"
        return frozenset(paths.union(self.inputs))

    def affected(self, changed):
        if not self.source_paths.isdisjoint(changed):
            return True
        return any(source.endswith("/") and any(p.startswith(source) for p in changed) for source in self.inputs)

    def command(self, additional=()):
        target = ["--test", self.integration] if self.integration else ["--lib"]
        args = ["./dev", "cargo", "test", "--offline", "--locked", "--color", "never",
                "--package", self.package, *target]
        if self.features is not None:
            args.append("--no-default-features")
        if self.features:
            args += ["--features", self.features]
        return [*args, self.name, "--", "--exact", "--format", "pretty", *additional]


# Cargo unifies dependencies of selected packages. A --workspace pass can silently compile a case out.
PAGE_FEATURE_TEST = Case("thrum-cli", "", "engine::tests::web_sets_match_the_checked_shipping_features",
                         inputs=tuple(sorted(PAGE_INPUTS)))
LEVEL = "scenery3d::a_level_file_comes_in_and_a_save_changes_what_changed"
# The missing-feature tests consume two different facts. Weather comes from the
# compiled declarations. A lake or wood can arrive in the current level image.
GAME = "crates/thrum-game/src/"
DECLARED_WEATHER = tuple(GAME + path for path in (
    "game/host/scene/definition.rs", "game/host/scene.rs", "game/host/compile.rs",
    "game/definition.rs", "game/screen/recipe.rs",
))
PUBLISHED_LEVEL = (GAME + "level3d/land.rs", GAME + "level3d/shown.rs", GAME + "level3d.rs")
WOOD_DRAWER = (GAME + "game/play/hosted/outdoors/wood.rs", "crates/thrum-asset-gpu/src/wood.rs")
ISOLATED_TESTS = (
    PAGE_FEATURE_TEST,
    Case("thrum-cli", "", "sound_catalog::a_store_cooked_with_other_layers_refuses_startup", integration="it"),
    Case("thrum-cli", "", "figures::a_person_turns_hard_and_never_skates", integration="it"),
    Case("thrum-cli", "", "cloth::the_cloak_stays_out_of_the_legs", integration="it"),
    Case("thrum-cli", "", "effect_files_cli::the_cooker_and_the_headless_loader_refuse_the_same_effect_at_the_same_field", integration="it"),
    Case("thrum-game", "default", "water3d::raising_one_lake_moves_its_shore_without_a_level_build", integration="it"),
    Case("thrum-game", "default,multiplayer", "water3d::late_join_reads_both_lake_heights_without_pouring", integration="it"),
    Case("thrum-game", "default", LEVEL, integration="it", inputs=("crates/thrum-game/test-fixtures/",)),
    Case("thrum-game", "default,multiplayer", LEVEL, integration="it",
         inputs=("crates/thrum-game/test-fixtures/main.rs", "crates/thrum-game/test-fixtures/level_file.rs")),
    Case("thrum-game", "", "game::assets::tests::a_picture_shader_name_in_a_comment_does_not_change_a_surface_file"),
    Case("thrum-game", "", "game::recording::sent::tests::a_packed_recording_names_the_missing_feature"),
    Case("thrum-game", "play,ui,sound", "game::play::hosted::outdoors::tests::drawing_a_wood_needs_only_play",
         inputs=PUBLISHED_LEVEL + WOOD_DRAWER),
    Case("thrum-game", "water", "game::play::hosted::outdoors::tests::a_game_with_weather_says_which_feature_draws_it",
         inputs=DECLARED_WEATHER),
    Case("thrum-game", "weather", "game::play::hosted::outdoors::tests::a_game_with_water_says_which_feature_draws_it",
         inputs=PUBLISHED_LEVEL),
)


SECONDARY_TESTS = "synthetic::secondary::tests::limits::"
LIGHT_TESTS = "synthetic::preparation::light_group_binding::"
FORWARD_TESTS = "synthetic::forward_observation::tests::"
WATER_TESTS = "prepare::portable::tests::"
# Include the producers a named case reads outside its own Rust module.
# Folder inputs cover assembled and removed shader fragments.
RENDER = "crates/thrum-render/src/"
WATER = "crates/thrum-water/src/"
CHECKER = "crates/thrum-shader-check/src/"
SHADER_INPUTS = (CHECKER + "check.rs", CHECKER + "source.rs", CHECKER + "preamble.rs")
WEIGHT_INPUTS = SHADER_INPUTS + (CHECKER + "weight.rs", "crates/thrum-test-support/examples/weigh_shader.rs",
                                 "scripts/shader_weights.mjs", "site/first_visit.mjs")
FORWARD_INPUTS = tuple(RENDER + source for source in (
    "graph.rs", "graph/", "resources/native.rs", "features/metalfx.rs", "features/observation.rs",
    "render_config.rs", "synthetic/scene_graph.rs", "synthetic/scene_graph/", "synthetic/forward_observation.rs",
    "synthetic/forward_observation/", "synthetic/after_opaque.rs", "synthetic/taau.rs", "synthetic/native_witness.rs",
))
STAGE_INPUTS = (RENDER + "binding.rs", RENDER + "capabilities/device.rs", RENDER + "features/surface.rs",
                RENDER + "synthetic/preparation.rs", RENDER + "synthetic/preparation/",
                RENDER + "synthetic/secondary.rs",
                RENDER + "synthetic/forward/bindings.rs", WATER + "prepare.rs", WATER + "prepare/portable.rs",
                WATER + "prepare/passes.rs", WATER + "records.rs", WATER + "caustics/shafts.rs")
LIGHT_INPUTS = STAGE_INPUTS + (RENDER + "features/programs.rs", RENDER + "shaders.rs", RENDER + "shaders/",
                               RENDER + "abi/light.rs", RENDER + "atmosphere/", RENDER + "synthetic/",
                               RENDER + "light_group.rs", RENDER + "sun_path.rs", RENDER + "wetness.rs")
LAYOUT_INPUTS = ("crates/thrum-test-support/src/no_gpu.rs", "crates/thrum-test-support/src/frame/fixture.rs")
SCENE_LAYOUT_INPUTS = LIGHT_INPUTS + LAYOUT_INPUTS + tuple(RENDER + path for path in (
    "features/", "contribution/", "render_config.rs", "device/pipeline.rs", "rain/", "rain.rs",
    "visibility/", "visibility.rs", "visibility.wgsl", "resources/presentation.rs",
))
HOOK_INPUTS = SHADER_INPUTS + (CHECKER + "reserved.rs", CHECKER + "picture.rs", CHECKER + "sprite.rs",
                               RENDER + "shaders/display.rs", RENDER + "sprite.rs", RENDER + "sprite/")
WATER_INPUTS = STAGE_INPUTS + (WATER, RENDER + "synthetic/forward/")


RECORD_INPUTS = (RENDER + "abi.rs", RENDER + "records.rs", "crates/thrum-test-support/src/records.rs")
MATERIAL_INPUTS = RECORD_INPUTS + (RENDER + "records/material.wgsl",)
ENVIRONMENT_INPUTS = RECORD_INPUTS + (RENDER + "abi/light.rs", RENDER + "environment_light.wgsl")


STAGE_BUDGETS = (
    Case("thrum-clouds", "", "portable_limits_gpu::ground_fog_and_placed_shapes_share_a_portable_sky_with_woods",
         integration="it", inputs=SCENE_LAYOUT_INPUTS + ("crates/thrum-clouds/src/", "crates/thrum-clouds/tests/placed_fixture.rs",
                                                       "crates/thrum-asset-gpu/src/wood/", "crates/thrum-asset-gpu/src/wood.rs",
                                                       "crates/thrum-asset-gpu/src/draw/model.rs", "crates/thrum-asset-gpu/src/draw/model/")),
    Case("thrum-asset-gpu", "", "draw::foliage::impostor::tests::foliage_materials_fit_the_forward_reservation",
         inputs=LIGHT_INPUTS + ("crates/thrum-asset-gpu/src/draw/foliage/", "crates/thrum-asset-gpu/src/draw/foliage.rs")),
    Case("thrum-clouds", "", "layer::tests::each_cloud_program_is_valid_and_has_one_entry_point",
         inputs=("crates/thrum-clouds/src/",)),
    Case("thrum-shader-check", "", "weight::tests::a_function_counts_once_for_every_place_it_is_called_from",
         inputs=WEIGHT_INPUTS),
    Case("thrum-shader-check", "", "tests::the_fragment_cost_limit_follows_every_expanded_call_and_saturates",
         inputs=WEIGHT_INPUTS),
    Case("thrum-render", "", "visibility::tests::visibility_layouts_fit_the_portable_stage_limits",
         inputs=tuple(RENDER + path for path in (
             "binding.rs", "visibility.wgsl", "visibility/", "shaders.rs", "shaders/text.rs",
             "features/programs.rs", "shader_constants.rs", "records/view.wgsl", "records/instance.wgsl",
             "records/serials.wgsl", "records/presented_instance.wgsl", "records/shadow_view.wgsl",
             "contribution/views/record.wgsl"))),
    Case("thrum-render", "", "binding::tests::portable_layout_validation_rejects_one_more_binding_in_a_second_group",
         inputs=STAGE_INPUTS + LAYOUT_INPUTS),
    Case("thrum-land-gpu", "", "beside::grass_and_ground_layouts_fit_the_main_and_secondary_views",
         integration="it", inputs=SCENE_LAYOUT_INPUTS + ("crates/thrum-land-gpu/src/",)),
    Case("thrum-render", "", "binding::tests::the_four_webgpu_ceilings_apply_per_stage_across_groups_and_arrays",
         inputs=STAGE_INPUTS),
    Case("thrum-render", "", "abi::light::tests::the_sky_and_weather_have_disjoint_lanes_in_one_binding",
         inputs=ENVIRONMENT_INPUTS + (RENDER + "abi/light/",)),
    Case("thrum-render", "", "synthetic::view::temporal_tests::continuous_halton_values_and_exact_record_layout",
         inputs=RECORD_INPUTS + (RENDER + "records/view.wgsl", RENDER + "records/view_aux.wgsl")),
    Case("thrum-render", "", "synthetic::shadow::tests::rained::"
         "the_fitted_weather_reaches_each_shader_field_without_changing_the_sky",
         inputs=ENVIRONMENT_INPUTS + (RENDER + "synthetic/shadow/rained.rs", RENDER + "synthetic/rain.rs")),
    Case("thrum-render", "", "contracts::abi_encodes_semantic_offsets_and_rejects_wrong_references",
         integration="it", inputs=MATERIAL_INPUTS + (RENDER + "records/instance.wgsl",)),
    Case("thrum-asset-gpu", "", "cooked_view_gpu::tier_dissolve::cooked_models_skins_and_plants_fit_both_portable_views",
         integration="it", inputs=SCENE_LAYOUT_INPUTS + ("crates/thrum-asset-gpu/src/",
                                                       "crates/thrum-asset-gpu/tests/cooked_view_gpu/support.rs")),
    Case("thrum-asset-gpu", "", "draw::model::tests::"
         "cooked_materials_fill_the_shader_fields_for_placements_and_model_copies",
         inputs=MATERIAL_INPUTS + ("crates/thrum-asset-gpu/src/records.rs", "crates/thrum-asset-gpu/src/placement.rs",
                                   "crates/thrum-asset/src/material.rs")),
    Case("thrum-render", "", "graph::tests::environment_reads_require_every_byte_and_only_the_producers_they_use",
         inputs=(RENDER + "graph/", RENDER + "graph_record.rs", RENDER + "graph_record/")),
    Case("thrum-render", "", "sprite::graph::tests::sprite_hooks_fit_the_lit_and_unlit_portable_passes",
         inputs=HOOK_INPUTS + LAYOUT_INPUTS + (RENDER + "shaders/", RENDER + "binding.rs", RENDER + "device/pipeline.rs")),
    Case("thrum-render", "", "hook::tests::the_checker_reserves_the_display_and_sprite_globals",
         inputs=HOOK_INPUTS),
    Case("thrum-render", "", "hook::tests::the_native_checker_and_the_composed_fragment_use_the_same_interface",
         inputs=HOOK_INPUTS),
    Case("thrum-render", "", FORWARD_TESTS + "forward_observation_graph_identity_with_after_opaque_early_stars_simulate_and_taau",
         inputs=FORWARD_INPUTS),
    Case("thrum-render", "", FORWARD_TESTS + "forward_observation_graph_none_and_colour_only_preserve_original_passes_and_usages",
         inputs=FORWARD_INPUTS),
    Case("thrum-render", "", "synthetic::scene_source::ambient_occlusion_selection::"
         "webgpu_directives_precede_chart_declarations_on_primary_and_mirror_draws",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", SECONDARY_TESTS + "secondary_shader_layout_is_bounded_by_the_admission_counts",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", SECONDARY_TESTS + "the_view_sheet_and_each_fragment_limit_participate_in_admission",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "view_volume_with_all_providers_stays_within_webgpu_texture_limit",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "the_look_gives_way_where_a_device_reads_no_more_images",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "cooked_draws_fit_the_selected_sky_for_every_camera_layout",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "connected_front_fits_the_same_layout_on_wet_dry_and_mirror_draws",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "layout_and_shaders_match_table",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "a_texture_bound_traced_sky_can_retry_once_with_mapped_shadows",
         inputs=LIGHT_INPUTS + (RENDER + "capabilities.rs", RENDER + "capabilities/hardware.rs")),
    Case("thrum-render", "", LIGHT_TESTS + "the_light_plan_owns_both_the_last_slot_and_the_last_sampler",
         inputs=LIGHT_INPUTS),
    Case("thrum-render", "", LIGHT_TESTS + "a_page_has_room_for_its_ground_whatever_the_weather",
         inputs=LIGHT_INPUTS),
    Case("thrum-water", "", "prepare::budget_tests::the_assembled_river_stays_under_the_first_picture_limit",
         inputs=WATER_INPUTS + LIGHT_INPUTS + WEIGHT_INPUTS + ("crates/thrum-test-support/src/frame/fixture.rs",)),
    Case("thrum-water", "", "underwater::lens_admission::rain_flow_and_wind_share_portable_wave_layouts",
         inputs=LAYOUT_INPUTS + ("crates/thrum-sea/src/", "crates/thrum-sea/Cargo.toml",
                                 RENDER + "device/pipeline.rs", RENDER + "binding.rs")),
    Case("thrum-water", "", "prepared_in_place_gpu::liquid_navigation_and_drawn_effects_fit_the_portable_late_passes",
         integration="it", inputs=SCENE_LAYOUT_INPUTS + (WATER + "liquid.rs", WATER + "liquid/",
                                                       "crates/thrum-nav-overlay/src/", "crates/thrum-nav-overlay/Cargo.toml",
                                                       RENDER + "drawn3d.rs", RENDER + "drawn3d/",
                                                       RENDER + "cloud_sea.rs", RENDER + "cloud_sea/")),
    Case("thrum-water", "", WATER_TESTS + "cloud_lit_shore_fits_the_fragment_budget_even_without_a_mirror",
         inputs=WATER_INPUTS),
    Case("thrum-water", "", WATER_TESTS + "wet_front_surface_and_film_share_the_portable_limits",
         inputs=WATER_INPUTS),
    Case("thrum-water", "", WATER_TESTS + "only_falling_films_need_opacity_during_a_water_trace",
         inputs=(WATER + "optics/", WATER + "falls/reflect.wgsl", WATER + "prepare/portable/reflectors.wgsl",
                 WATER + "prepare/surface.rs")),
)


# Pin the observer as well as the result. A test compiled out by a feature or a renamed
# module should fail even if another crate still exercises the same public operation.
WORK_BUDGETS = (
    Case("thrum-core", "", "sim::column_store::tests::live_words_scanned_after_spike_exclude_the_vacated_tail"),
    Case("thrum-core", "", "sim::publication::page_tests::live_words_scanned_after_spike_follow_each_page_even_while_an_old_page_is_held"),
    Case("thrum-core", "", "sim::publication::page_tests::one_high_slot_scans_only_its_column_and_temporal_override"),
    Case("thrum-core", "", "sim::snapshot_ring::tests::dirty_union_words_cleared_after_spike_belong_to_one_union"),
    Case("thrum-core", "", "sim::snapshot_ring::tests::one_high_slot_touches_one_word_in_each_union"),
    Case("thrum-game", "dev", "game::event_tests::frame_columns_resolved_depend_on_the_signature_not_the_population"),
    Case("thrum-game", "dev", "game::host::playtest::worker::tests::trial_without_a_reader_retains_no_unread_event_bytes"),
    Case("thrum-game", "dev", "game::host::playtest::worker::tests::a_thousand_seeds_share_one_program_and_schedule_across_workers"),
    Case("thrum-game", "dev", "game::session_tests::scaling_unattached_pictures_only_settles_the_body"),
    Case("thrum-game", "dev", "save::kept::rows::tests::saved_materials_fit_before_and_after_the_row_gains_shader_fields"),
    Case("thrum-game", "dev", "save::kept::rows::tests::surface_rows_keep_the_old_element_stride_and_the_largest_variant"),
    Case("thrum-game", "dev", "save::kept::tests::only_a_respawnable_family_can_replace_an_openable_slot"),
    Case("thrum-game", "dev", "save::tests::record_ids::nested_record_ids_keep_the_save_layout_and_retain_distinct_runtime_schemas"),
    Case("thrum-game", "dev", "save::tests::record_ids::a_content_id_reads_an_older_slot_then_moves_without_losing_the_record"),
    Case("thrum-game", "default", "save_compat::old_checkpoint_respawns_the_same_kept_entity", integration="it"),
    Case("thrum-game", "default", "water3d::fifty_leaves_ride_from_the_source_to_the_lake", integration="it"),
    Case("thrum-water", "", "map_gpu::moving_either_lake_writes_no_survey_texels", integration="it"),
)


CHECK_INPUTS = {"Cargo.toml", "Cargo.lock", "scripts/repo_check.py", "scripts/cargo_cases.py"}
FEATURE_INPUTS = CHECK_INPUTS | {
    "tools/dev-features/Cargo.toml", "crates/thrum-test-support/Cargo.toml", "crates/thrum-game/build.rs",
    "crates/thrum-game/Cargo.toml", "crates/thrum-cli/Cargo.toml",
}


def for_quick(paths):
    """Feature cases stay isolated. Shader checks share the following package build."""
    changed = set(paths)
    stages = for_changes(changed, STAGE_BUDGETS, CHECK_INPUTS)
    return for_changes(changed) + tuple(replace(case, features=None) if case.features == "" else case
                                        for case in stages)


def for_changes(paths, cases=ISOLATED_TESTS, shared=FEATURE_INPUTS):
    """Select from the same package and case names as CI, even for deleted source files."""
    changed = set(paths)
    if changed.intersection(shared):
        return cases
    return tuple(case for case in cases if case.affected(changed))


def run(root, cases=ISOLATED_TESTS):
    """Run each feature set and binary in isolation, requiring every named case exactly once."""
    errors, groups = [], {}
    for case in cases:
        key = case.package, case.features, case.integration
        groups.setdefault(key, []).append(case)
    for first, *others in groups.values():
        args = first.command(other.name for other in others)
        result = subprocess.run(args, cwd=root, text=True, capture_output=True)
        lines = result.stdout.splitlines()
        failures = []
        for case in [first, *others]:
            passed = lines.count(f"test {case.name} ... ok")
            if passed != 1:
                failures.append(f"expected one passing {case.name}, found {passed}")
        if result.returncode or failures:
            reason = ", ".join(failures) or f"exit {result.returncode}"
            errors.append(f"{' '.join(args)}: {reason}\n{result.stderr}{result.stdout}")
        else:
            for case in [first, *others]:
                features = "quick" if case.features is None else case.features or "no features"
                print(f"{case.package} ({features}): {case.name} passed once")
    return errors
