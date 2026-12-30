"""Each isolated proof owns its Cargo binary, features, case name and source inputs."""
from dataclasses import dataclass
import subprocess

from cargo_profiles import PAGE_INPUTS


@dataclass(frozen=True)
class Case:
    package: str
    features: str
    name: str
    integration: str | None = None
    inputs: tuple[str, ...] = ()

    @property
    def directory(self):
        return "tests" if self.integration else "src"

    def affected(self, changed):
        for source in self.inputs:
            if source in changed or (source.endswith("/") and any(p.startswith(source) for p in changed)):
                return True
        folder = f"crates/{self.package}/{self.directory}/"
        if folder + (self.integration or "lib") + ".rs" in changed:
            return True
        # A Rust module can live inline in any ancestor, in name.rs or in name/mod.rs.
        for part in self.name.split("::")[:-1]:
            folder += part
            if folder + ".rs" in changed or folder + "/mod.rs" in changed:
                return True
            folder += "/"
        return False

    def command(self):
        target = ["--test", self.integration] if self.integration else ["--lib"]
        args = ["./dev", "cargo", "test", "--offline", "--locked", "--color", "never",
                "--package", self.package, *target, "--no-default-features"]
        if self.features:
            args += ["--features", self.features]
        return [*args, self.name, "--", "--exact", "--format", "pretty"]


# Cargo unifies dependencies of selected packages. A --workspace pass can silently compile a case out.
PAGE_FEATURE_TEST = Case("thrum-cli", "", "engine::tests::web_sets_match_the_checked_shipping_features",
                         inputs=tuple(sorted(PAGE_INPUTS)))
LEVEL = "scenery3d::a_level_file_comes_in_and_a_save_changes_what_changed"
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
    Case("thrum-game", "play,ui,sound", "game::play::hosted::outdoors::tests::drawing_a_wood_needs_only_play"),
    Case("thrum-game", "water", "game::play::hosted::outdoors::tests::a_game_with_weather_says_which_feature_draws_it"),
    Case("thrum-game", "weather", "game::play::hosted::outdoors::tests::a_game_with_water_says_which_feature_draws_it"),
)


LIGHT_TESTS = "synthetic::preparation::light_group_binding::"
WATER_TESTS = "prepare::portable::tests::"
STAGE_BUDGETS = (
    Case("thrum-render", "", "binding::tests::the_four_webgpu_ceilings_apply_per_stage_across_groups_and_arrays"),
    Case("thrum-render", "", "abi::light::tests::the_sky_and_weather_have_disjoint_lanes_in_one_binding"),
    Case("thrum-render", "", "graph::tests::environment_reads_require_every_byte_and_only_the_producers_they_use"),
    Case("thrum-render", "", "hook::tests::the_checker_reserves_the_display_and_sprite_globals"),
    Case("thrum-render", "", "hook::tests::the_native_checker_and_the_composed_fragment_use_the_same_interface"),
    Case("thrum-render", "", LIGHT_TESTS + "view_volume_with_all_providers_stays_within_webgpu_texture_limit"),
    Case("thrum-render", "", LIGHT_TESTS + "connected_front_fits_the_same_layout_on_wet_dry_and_mirror_draws"),
    Case("thrum-render", "", LIGHT_TESTS + "layout_and_shaders_match_table"),
    Case("thrum-render", "", LIGHT_TESTS + "a_page_has_room_for_its_ground_whatever_the_weather"),
    Case("thrum-water", "", WATER_TESTS + "cloud_lit_shore_fits_the_fragment_budget_even_without_a_mirror"),
    Case("thrum-water", "", WATER_TESTS + "wet_front_surface_and_film_share_the_portable_limits"),
)


def for_changes(paths, cases=ISOLATED_TESTS):
    """Select from the same package and case names as CI, even for deleted source files."""
    changed = set(paths)
    if changed.intersection({
        "Cargo.toml", "Cargo.lock", "scripts/repo_check.py", "scripts/cargo_cases.py", "tools/dev-features/Cargo.toml",
        "crates/thrum-test-support/Cargo.toml", "crates/thrum-game/build.rs",
        "crates/thrum-game/Cargo.toml", "crates/thrum-cli/Cargo.toml",
    }):
        return cases
    return tuple(case for case in cases if case.affected(changed))


def run(root, cases=ISOLATED_TESTS):
    """The one named test must actually execute, even if the feature removes its module."""
    errors = []
    for case in cases:
        args = case.command()
        result = subprocess.run(args, cwd=root, text=True, capture_output=True)
        passed = result.stdout.splitlines().count(f"test {case.name} ... ok")
        if result.returncode or passed != 1:
            errors.append(f"{' '.join(args)}: expected one passing {case.name}, found {passed}\n"
                          f"{result.stderr}{result.stdout}")
        else:
            print(f"{case.package} ({case.features or 'no features'}): {case.name} passed once")
    return errors
