"""Check-catalog tests for Metal window files, owner-only groups and scale groups."""

import re
import sys
import unittest
from pathlib import Path

from catalog_fix import (
    ALL_FEATURES,
    REPO,
    TARGETS,
    group_units,
    need_of,
    presenter_case_names,
    presenter_modules,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class MetalWindowFiles(unittest.TestCase):
    """CK-111: only the Metal crate's real-window inputs select its window group."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_window_files_and_nested_directory_files_select_both_metal_groups(self) -> None:
        paths = list(check.METAL_WINDOW_FILES)
        paths.extend(
            (
                "crates/gpu-metal/tests/presenter_quad/cases.rs",
                "crates/gpu-metal/tests/native/testing.m",
            )
        )
        for path in paths:
            chosen = self.selected(path)
            self.assertTrue(
                {
                    "metal.window-core",
                    "metal.window-scene",
                    "metal.window-compat",
                    "metal.window-instanced",
                    "metal.gpu",
                }
                <= chosen,
                path,
            )
            self.assertNotIn("native.window", chosen)

    def test_02_shared_gpu_and_offscreen_files_do_not_select_the_window_group(self) -> None:
        for path in (
            "crates/gpu-metal/src/lib.rs",
            "crates/gpu-metal/Cargo.toml",
            "crates/gpu-metal/native/bridge.h",
            "crates/gpu-metal/native/bridge.m",
            "crates/gpu-metal/shaders/probe.metal",
            "crates/gpu-metal/tests/gpu_probe.rs",
            "crates/gpu-metal/tests/shader_debug.rs",
            "crates/gpu-metal/tests/hook_isolation.rs",
            "crates/gpu-metal/src/textures.rs",
            "crates/gpu-metal/native/textures.m",
            "crates/gpu-metal/tests/textures.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("metal.gpu", chosen, path)
            self.assertNotIn("native.window", chosen, path)

    def test_02a_the_presenter_build_script_is_a_window_input(self) -> None:
        chosen = self.selected("crates/gpu-metal/build.rs")
        self.assertIn("metal.gpu", chosen)
        for group in (
            "metal.window-core",
            "metal.window-scene",
            "metal.window-compat",
            "metal.window-instanced",
        ):
            self.assertIn(group, chosen)

    def test_03_the_window_groups_keep_the_presenter_window_cases_and_only_those(self) -> None:
        """CK-142: `native.window` no longer runs the presenter; each `metal.window-*` group runs exactly its own set."""
        window = next(step for step in check.STEPS if step.name == "app.native-window")
        metal = next(step for step in check.STEPS if step.name == "metal.gpu")
        presenter = {
            case: ("ck-gpu-metal", "test", "presenter", ALL_FEATURES, case)
            for case in ("gpu", "window-core", "window-scene", "window-compat", "window-instanced")
        }
        textures_gpu = ("ck-gpu-metal", "test", "textures", ALL_FEATURES, "*")
        self.assertEqual(
            group_units(window, TARGETS),
            {("codekarl", "test", "windowed", ALL_FEATURES, "*")},
        )
        for case in ("window-core", "window-scene", "window-compat", "window-instanced"):
            step = next(step for step in check.STEPS if step.name == f"metal.{case}")
            self.assertEqual(group_units(step, TARGETS), {presenter[case]}, step.name)
            self.assertNotIn(presenter[case], group_units(window, TARGETS))
            self.assertNotIn(presenter[case], group_units(metal, TARGETS))
        self.assertIn(presenter["gpu"], group_units(metal, TARGETS))
        self.assertIn(textures_gpu, group_units(metal, TARGETS))
        self.assertNotIn(textures_gpu, group_units(window, TARGETS))

    def test_04_a_presenter_scene_only_change_selects_every_group_that_runs_its_cases(
        self,
    ) -> None:
        presenter_window_groups = {
            step.name
            for step in check.STEPS
            if any(
                unit[:4] == ("ck-gpu-metal", "test", "presenter", ALL_FEATURES)
                and need_of(unit) == "window"
                for unit in group_units(step, TARGETS)
            )
        }
        self.assertTrue(presenter_window_groups, "the presenter catalog has no window case group")
        for path in (
            "crates/gpu-metal/tests/presenter_scene/cases.rs",
            "crates/gpu-metal/tests/presenter_scene/compat.rs",
            "crates/gpu-metal/tests/presenter_scene/instanced.rs",
            "crates/gpu-metal/tests/presenter_metrics/cases.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("metal.gpu", chosen, path)
            self.assertTrue(
                presenter_window_groups <= chosen,
                f"{path}: missing presenter window groups {sorted(presenter_window_groups - chosen)}",
            )
            self.assertNotIn("app.native-window", chosen, path)

    def test_05_every_presenter_module_directory_is_classified(self) -> None:
        modules = presenter_modules()
        expected_nested_modules = {
            "crates/gpu-metal/tests/presenter_quad/cases.rs",
            "crates/gpu-metal/tests/presenter_map/cases.rs",
            "crates/gpu-metal/tests/presenter_instanced/cases.rs",
            "crates/gpu-metal/tests/presenter_bindless/cases.rs",
            "crates/gpu-metal/tests/presenter_scene/cases.rs",
            "crates/gpu-metal/tests/presenter_scene/compat.rs",
            "crates/gpu-metal/tests/presenter_scene/instanced.rs",
            "crates/gpu-metal/tests/presenter_metrics/cases.rs",
        }
        self.assertGreaterEqual(len(modules), 7, f"presenter modules found: {sorted(modules)}")
        self.assertTrue(
            expected_nested_modules <= modules,
            f"missing nested modules: {expected_nested_modules - modules}",
        )

        def contains(entry: str, path: str) -> bool:
            return path.startswith(entry) if entry.endswith("/") else path == entry

        for path in sorted(modules):
            # This shared window-test helper is deliberately selected only by its own crate; the Metal
            # presenter compiles it as support, but that cross-crate read is not a selection edge.
            if path == "crates/window/tests/support/activation_watch.rs":
                chosen = self.selected(path)
                self.assertNotIn("metal.gpu", chosen, path)
                self.assertNotIn("metal.window-core", chosen, path)
                continue
            self.assertTrue(path.startswith("crates/gpu-metal/"), path)
            chosen = self.selected(path)
            self.assertIn("metal.gpu", chosen, path)
            self.assertTrue(
                {
                    "metal.window-core",
                    "metal.window-scene",
                    "metal.window-compat",
                    "metal.window-instanced",
                }
                <= chosen,
                path,
            )

        for directory in check.METAL_PRESENTER_GPU_ONLY:
            module_paths = [path for path in modules if contains(directory, path)]
            self.assertTrue(module_paths, f"{directory} contains no presenter module")
            for path in module_paths:
                names = presenter_case_names((REPO / path).read_text())
                self.assertTrue(names, f"{path} contains no typed presenter case array")
                for name in names:
                    self.assertTrue(
                        name.startswith("readback"),
                        f"{path}: GPU-only presenter case {name!r} is not a readback case",
                    )


class CrateOwnedWindowGroups(unittest.TestCase):
    """CK-186: each window group is selected only by its owning crate."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_paths_stay_with_the_crate_that_owns_each_window_target(self) -> None:
        owners = {
            "crates/window-cocoa/src/lib.rs": {"native.window"},
            "apps/codekarl/tests/windowed.rs": {"app.native-window"},
            "crates/render-2d/tests/metal_window.rs": {"render2d.metal-window"},
            "crates/gpu-metal/tests/presenter_scene/cases.rs": {
                "metal.window-core",
                "metal.window-scene",
                "metal.window-compat",
                "metal.window-instanced",
            },
            # CK-238: the Vulkan window groups are optional (owner decision 2026-11-09), so no change selects them.
            "crates/gpu-vulkan/tests/window.rs": set(),
            "apps/codekarl/tests/vulkan_app.rs": set(),
        }
        all_window_groups = {step.name for step in check.STEPS if step.needs == "window"}
        for path, expected in owners.items():
            chosen = self.selected(path)
            self.assertTrue(expected <= chosen, (path, sorted(chosen)))
            allowed = expected | (
                {
                    "metal.window-core",
                    "metal.window-scene",
                    "metal.window-compat",
                    "metal.window-instanced",
                }
                if path.startswith("crates/gpu-metal/")
                else set()
            )
            if path.startswith("crates/render-2d/"):
                allowed |= {"render2d.metal-window"}
            self.assertFalse((all_window_groups - allowed) & chosen, (path, sorted(chosen)))

    def test_02_gpu_crate_paths_do_not_select_the_other_backend(self) -> None:
        metal = self.selected("crates/gpu-metal/src/lib.rs")
        vulkan = self.selected("crates/gpu-vulkan/src/lib.rs")
        self.assertTrue({"metal.gpu", "metal.window-core", "metal.window-scene"} <= metal)
        self.assertFalse({"vulkan.gpu", "vulkan.window", "vulkan.app"} & metal)
        # CK-238: Vulkan's GPU and window groups are optional; the crate's change selects only its windowless guard.
        self.assertIn("vulkan.isolation", vulkan)
        self.assertFalse({"vulkan.gpu", "vulkan.window", "vulkan.app"} & vulkan)
        self.assertFalse({"metal.gpu", "native.window", "app.native-window"} & vulkan)

    def test_03_window_groups_keep_their_classification(self) -> None:
        for step in check.STEPS:
            if (
                step.needs == "window"
                and step.category != "optional"
                and step.name != "app.ui-witness"
            ):
                self.assertEqual(step.levels, check.FAST, step.name)
        witness = next(step for step in check.STEPS if step.name == "app.ui-witness")
        self.assertEqual((witness.category, witness.levels), ("affected", ()))


class OwnerOnlyGroups(unittest.TestCase):
    """CK-513: `methods.year` and `travel.scale` run only when the owner asks for them by name."""

    def test_the_full_level_excludes_both_owner_only_groups_and_keeps_the_ordinary_scale_fixtures(
        self,
    ) -> None:
        full = check.select("full")
        for name in ("methods.year", "travel.scale"):
            self.assertNotIn(name, full)
            self.assertNotIn(name, check.select("fast"))
        # `render2d.core` holds the headless `scale_pure` fixtures: ordinary tests, not owner-only.
        self.assertIn("render2d.core", full)


class MethodsYearGroup(unittest.TestCase):
    """CK-408, CK-513: the long shipped-year look is owner-only: named, in no level."""

    def test_year_witness_is_owner_only_named_but_not_changed_or_in_a_level(self) -> None:
        step = next(item for item in check.STEPS if item.name == "methods.year")
        self.assertEqual((step.category, step.needs, step.levels), ("optional", "plain", ()))
        self.assertNotIn(step.name, check.select("full"))
        self.assertNotIn(step.name, check.select("fast"))
        self.assertNotIn(
            step.name,
            {
                c.step.name
                for c in check.plan(check.STEPS, ["apps/codekarl/src/game/setup.rs"]).choices
                if c.selected
            },
        )
        self.assertIn(
            step.name,
            {
                c.step.name
                for c in check.plan(check.STEPS, [], requested=[step.name]).choices
                if c.selected
            },
        )
        command = step.commands()[0]
        self.assertIn("shipped_yearly_monthly_looks_report_passing_moves", command)
        self.assertIn("the_shipped_game_runs_ten_years_without_an_error", command)
        self.assertNotIn("fifty_year_island_soak_keeps_monks_alive_and_labourers_fed", command)
        self.assertIn("--ignored", command)
        self.assertIn("--nocapture", command)
        soak = (REPO / "apps/codekarl/src/economy_soak.rs").read_text()
        self.assertNotIn("fn fifty_year_island_soak_keeps_monks_alive_and_labourers_fed", soak)

    # CK-509: the year-scale tests, each stepping 365 or more simulated days of the shipped game, a shipped scenario or the
    # economy soak. This list is the test's own copy of `check.YEAR_SCALE_TESTS`, so a name cannot leave the group unseen.
    YEAR_SCALE = frozenset(
        {
            "shipped_yearly_monthly_looks_report_passing_moves",
            "the_shipped_game_runs_ten_years_without_an_error",
            "a_year_of_the_shipped_scenario_follows_its_seeded_opening",
            "fixed_seed_and_horizon_produce_byte_identical_csv",
            "ten_year_soak_reports_the_surviving_herds",
            "ten_year_authored_islands_record_death_causes",
            "five_years_of_switching_saved_at_the_named_points_follow_the_unbroken_game_by_both_load_paths",
            "adding_daily_weather_keeps_a_year_of_economy_identical",
            "fixture_stretches_remain_unchanged_through_the_real_daily_and_monthly_systems",
            "the_shipped_scenario_runs_a_year_from_its_seeded_opening",
            "a_year_of_the_shipped_game_with_seeded_herds_and_levels_that_switch",
            "the_shipped_economy_runs_ten_years_with_levels_that_switch_without_an_error",
        }
    )

    # CK-668, CK-676: the economy crates' year tests, likewise the test's copy of `check.ECONOMY_YEAR_SCALE_TESTS` and, for the one that
    # stands above the opening (CK-914), of `check.ECONOMY_WORLD_YEAR_SCALE_TESTS`.
    ECONOMY_WORLD_YEAR_SCALE = frozenset({"two_years_of_the_real_start_follow_seeded_opening"})
    ECONOMY_WORLD_DAY_LIB_A_YEAR_SCALE = frozenset(
        {
            "shipped_herd_daily_pause_witness",
            "shipped_herd_starvation_pause_witness",
            "category_labels_do_not_change_production",
        }
    )

    # CK-915: the planner's two, which run whole days and so stand with the crate of the daily step.
    SWITCHING_YEAR_SCALE = frozenset(
        {
            "where_no_move_passes_two_years_are_day_for_day_the_build_without_switching",
            "a_five_year_daily_replay_has_deterministic_first_of_month_moves",
        }
    )
    ECONOMY_YEAR_SCALE: frozenset[str] = frozenset()

    @staticmethod
    def library_sources(library: str = "apps/codekarl/src") -> dict[str, str]:
        """Every Rust source of a library, by path."""
        return {
            str(path.relative_to(REPO)): path.read_text()
            for path in sorted((REPO / library).rglob("*.rs"))
        }

    @staticmethod
    def ignored_for_methods_year(sources: dict[str, str]) -> set[str]:
        return {
            match.group(1)
            for source in sources.values()
            for match in re.finditer(
                r'#\[ignore = "[^"\n]*methods\.year[^"\n]*"\](?:\s*#\[(?:[^\]]|\n)*?\])*\s*(?:pub\(super\) )?fn (\w+)',
                source,
            )
        }

    @staticmethod
    def year_ignore_state(sources: dict[str, str], name: str) -> list[bool]:
        """For each `#[test] fn name` in the sources, whether its attributes hold an `#[ignore = "..."]` naming `methods.year`."""
        found: list[bool] = []
        for source in sources.values():
            for match in re.finditer(
                rf"^[ \t]*(?:pub\(super\) )?fn {re.escape(name)}\b", source, re.M
            ):
                start = source.rfind("#[test]", 0, match.start())
                span = source[start : match.start()] if start >= 0 else ""
                found.append(
                    bool(
                        start >= 0
                        and re.search(r'#\[ignore = "[^"\n]*methods\.year[^"\n]*"\]', span)
                    )
                    and span.count("fn ") == 0
                )
        return found

    def test_the_group_runs_exactly_the_year_scale_tests_by_name(self) -> None:
        step = next(item for item in check.STEPS if item.name == "methods.year")
        command = step.commands()[0]
        named = command[command.index("--nocapture") + 1 :]
        self.assertEqual(sorted(named), sorted(self.YEAR_SCALE))
        self.assertEqual(len(named), len(set(named)))
        self.assertEqual(sorted(check.YEAR_SCALE_TESTS), sorted(self.YEAR_SCALE))

    def test_every_year_scale_test_exists_once_and_is_ignored_for_methods_year(self) -> None:
        sources = self.library_sources()
        for name in sorted(self.YEAR_SCALE):
            self.assertEqual(
                self.year_ignore_state(sources, name),
                [True],
                f'{name} must exist once, as a #[test] with #[ignore = "... methods.year ..."]',
            )

    def test_a_test_ignored_for_methods_year_is_one_the_group_runs(self) -> None:
        names = self.ignored_for_methods_year(self.library_sources())
        self.assertEqual(names, set(self.YEAR_SCALE))

    def test_the_economy_crates_year_scale_tests_are_ignored_and_run_only_in_the_group(
        self,
    ) -> None:
        step = next(item for item in check.STEPS if item.name == "methods.year")
        app, world, day_lib_a, switching = step.commands()
        self.assertEqual(app[app.index("-p") + 1], "codekarl")
        for command, start, library, expected in (
            (
                switching,
                "-p ck-economy-world --test switching_daily",
                "crates/economy-world/tests/switching_daily",
                self.SWITCHING_YEAR_SCALE,
            ),
            (
                world,
                "-p ck-economy-world --test whole_day",
                "crates/economy-world/tests/whole_day",
                self.ECONOMY_WORLD_YEAR_SCALE,
            ),
            (
                day_lib_a,
                "-p ck-economy-world --test day_lib_a",
                "crates/economy-world/tests/day_lib_a",
                self.ECONOMY_WORLD_DAY_LIB_A_YEAR_SCALE,
            ),
        ):
            filters = command.index("--nocapture") + 1
            self.assertEqual(
                " ".join(command[:filters]),
                f"cargo test {start} --locked -- --ignored --nocapture",
            )
            self.assertEqual(sorted(command[filters:]), sorted(expected))
            sources = self.library_sources(library)
            for name in sorted(expected):
                self.assertEqual(self.year_ignore_state(sources, name), [True], name)
            self.assertEqual(self.ignored_for_methods_year(sources), set(expected))
        # The other tests of the day have none, and neither have the libraries below the economy.
        self.assertEqual(
            self.ignored_for_methods_year(self.library_sources("crates/economy-world")),
            set(
                self.ECONOMY_WORLD_YEAR_SCALE
                | self.ECONOMY_WORLD_DAY_LIB_A_YEAR_SCALE
                | self.SWITCHING_YEAR_SCALE
            ),
        )
        for library in (
            "crates/economy/src",
            "crates/economy-opening/src",
            "crates/economy-switching/src",
            "crates/economy-trade/src",
        ):
            self.assertEqual(self.ignored_for_methods_year(self.library_sources(library)), set())

    def test_the_ordinary_groups_never_run_an_ignored_test(self) -> None:
        # An ordinary group runs without `--ignored`, so it never runs an ignored test.
        for name in ("rust.app", "economy.core"):
            step = next(item for item in check.STEPS if item.name == name)
            for command in step.commands():
                self.assertNotIn("--ignored", command, name)
                self.assertNotIn("--include-ignored", command, name)


class OptionalScaleGroup(unittest.TestCase):
    """CK-130: the milestone 5 scale acceptance is an optional group. It opens a 1920 x 1080 window and holds the GPU for minutes, so
    it runs only when named, at no level, with its two harnesses told to run (`CK_SCALE_RUN=1`) and in release."""

    NAME = "metal.scale"
    HARNESS_FILES = (
        "crates/render-2d/tests/scale.rs",
        "crates/render-2d/tests/scale/rig.rs",
        "crates/render-2d/tests/scale/layout.rs",
        "apps/codekarl/tests/scale_lua.rs",
        "config/scale-lua.toml",
        "scripts/scale/lua_moving.lua",
    )

    def step(self) -> check.Step:
        return {step.name: step for step in check.STEPS}[self.NAME]

    def test_01_the_group_is_optional_window_needing_and_in_no_level(self) -> None:
        step = self.step()
        self.assertEqual((step.category, step.needs, step.levels), ("optional", "window", ()))
        for level in ("quick", "fast", "full"):
            self.assertNotIn(self.NAME, check.select(level), level)
        self.assertIn(
            self.NAME, check.select("planned", [step])
        )  # a planned check runs what the plan chose

    def test_02_it_runs_the_two_harnesses_in_release_told_to_run(self) -> None:
        step = self.step()
        self.assertEqual(dict(step.env), {"CK_SCALE_RUN": "1"})
        flags = ["--locked", "--features", "metal"]
        self.assertEqual(check.SCALE_CARGO_FLAGS, flags)
        self.assertEqual(
            step.commands(),
            [["cargo", "test", "--release", "-p", "ck-render-2d", "--test", "scale", *flags]],
        )

    def test_02b_it_builds_the_recipe_not_all_features(self) -> None:
        # The recipe fixes release with `--features metal`; `--all-features` (the catalog's usual flag) is a different build.
        for command in self.step().commands():
            self.assertNotIn("--all-features", command)
            self.assertIn("--release", command)
            self.assertIn("--locked", command)
            self.assertEqual(command.count("--features"), 1)
            self.assertEqual(command[command.index("--features") + 1], "metal")

    def test_03_no_other_group_sets_the_run_variable(self) -> None:
        for other in check.STEPS:
            if other.name not in (
                self.NAME,
                "app.metal-scale",
                "vulkan.scale",
                "app.vulkan-scale",
            ):  # CK-162: the Vulkan scale group sets it too
                self.assertNotIn("CK_SCALE_RUN", dict(other.env), other.name)

    def test_04_a_plan_never_selects_it_unless_it_is_named(self) -> None:
        for path in self.HARNESS_FILES:
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertNotIn(self.NAME, chosen, path)
            named = check.plan(check.STEPS, [path], requested=[self.NAME])
            self.assertIn(self.NAME, {c.step.name for c in named.choices if c.selected}, path)
        by_name = {
            c.step.name: c for c in check.plan(check.STEPS, ["config/scale-lua.toml"]).choices
        }
        self.assertEqual(by_name[self.NAME].why, "optional: runs only when requested by name")

    def test_05_the_harness_files_select_plain_groups_and_never_a_window_or_gpu_group(self) -> None:
        for path in self.HARNESS_FILES:
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertFalse(
                {"metal.gpu", "vulkan.gpu", "vulkan.app", "native.window", "app.native-window"}
                & chosen,
                path,
            )
            self.assertFalse(
                path in ("crates/render-2d/tests/scale.rs", "crates/render-2d/tests/scale/rig.rs")
                and "render2d.core" not in chosen,
                path,
            )

    def test_06_every_harness_file_is_claimed_by_a_group(self) -> None:
        for path in (*self.HARNESS_FILES, "crates/render-2d/tests/scale_pure.rs"):
            self.assertTrue(check.is_claimed(check.STEPS, path), path)

    def test_07_the_pure_tests_run_in_the_plain_renderer_group(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        flags = list(check.CARGO_FLAGS)
        self.assertIn(
            ["cargo", "test", "-p", "ck-render-2d", "--test", "scale_pure", *flags],
            by_name["render2d.core"].commands(),
        )


class OptionalVulkanScaleGroup(unittest.TestCase):
    """CK-162: the milestone 5.5 scale run on Vulkan is an optional group too, with the same rules: window-needing, in no level, its two
    renderer harness told to run (`CK_SCALE_RUN=1`), in release with `--features vulkan` (never `--all-features`). The app harness has
    its own optional group. The renderer group's paths are exactly its target and target directory."""

    NAME = "vulkan.scale"
    HARNESS_FILES = (
        "crates/render-2d/tests/vulkan_scale.rs",
        "crates/render-2d/tests/vulkan_scale/rig.rs",
        "crates/render-2d/tests/vulkan_scale/evidence.rs",
    )

    def step(self) -> check.Step:
        return {step.name: step for step in check.STEPS}[self.NAME]

    def test_01_the_group_is_optional_window_needing_and_in_no_level(self) -> None:
        step = self.step()
        self.assertEqual((step.category, step.needs, step.levels), ("optional", "window", ()))
        for level in ("quick", "fast", "full"):
            self.assertNotIn(self.NAME, check.select(level), level)
        self.assertIn(self.NAME, check.select("planned", [step]))

    def test_02_it_runs_the_two_harnesses_in_release_with_the_vulkan_feature_told_to_run(
        self,
    ) -> None:
        step = self.step()
        self.assertEqual(dict(step.env), {"CK_SCALE_RUN": "1"})
        flags = ["--locked", "--features", "vulkan"]
        self.assertEqual(check.VULKAN_SCALE_CARGO_FLAGS, flags)
        self.assertEqual(
            step.commands(),
            [
                [
                    "cargo",
                    "test",
                    "--release",
                    "-p",
                    "ck-render-2d",
                    "--test",
                    "vulkan_scale",
                    *flags,
                ]
            ],
        )
        # Metal's group is unchanged by it.
        self.assertEqual(check.SCALE_CARGO_FLAGS, ["--locked", "--features", "metal"])

    def test_02b_it_never_builds_all_features(self) -> None:
        for command in self.step().commands():
            self.assertNotIn("--all-features", command)
            self.assertIn("--release", command)
            self.assertIn("--locked", command)
            self.assertEqual(command.count("--features"), 1)
            self.assertEqual(command[command.index("--features") + 1], "vulkan")

    def test_03_its_paths_are_exactly_its_target_and_its_target_directory(
        self,
    ) -> None:
        self.assertEqual(
            sorted(self.step().paths),
            sorted(
                ("crates/render-2d/tests/vulkan_scale.rs", "crates/render-2d/tests/vulkan_scale/")
            ),
        )
        # Not the Metal directory and not its evidence module, which imports the Metal timing types.
        self.assertNotIn("crates/render-2d/tests/scale/", self.step().paths)
        self.assertNotIn("crates/render-2d/tests/scale/evidence.rs", self.step().paths)

    def test_04_a_plan_never_selects_it_unless_it_is_named(self) -> None:
        for path in self.HARNESS_FILES:
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertNotIn(self.NAME, chosen, path)
            named = check.plan(check.STEPS, [path], requested=[self.NAME])
            self.assertIn(self.NAME, {c.step.name for c in named.choices if c.selected}, path)
        by_name = {
            c.step.name: c
            for c in check.plan(check.STEPS, ["config/scale-lua-vulkan.toml"]).choices
        }
        self.assertEqual(by_name[self.NAME].why, "optional: runs only when requested by name")

    def test_05_the_harness_files_select_no_window_or_gpu_group(self) -> None:
        for path in self.HARNESS_FILES:
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertFalse(
                {"metal.gpu", "vulkan.gpu", "vulkan.app", "native.window", "app.native-window"}
                & chosen,
                path,
            )
        # The renderer's pure group judges the harness's sources (they are compiled by its clippy and build checks).
        for path in (
            "crates/render-2d/tests/vulkan_scale.rs",
            "crates/render-2d/tests/vulkan_scale/rig.rs",
        ):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertIn("render2d.core", chosen, path)

    def test_06_every_harness_file_is_claimed_by_a_group(self) -> None:
        for path in self.HARNESS_FILES:
            self.assertTrue(check.is_claimed(check.STEPS, path), path)

    def test_07_the_metal_group_does_not_run_the_vulkan_targets_and_the_reverse(self) -> None:
        metal = {step.name: step for step in check.STEPS}["metal.scale"]
        for command in metal.commands():
            self.assertNotIn("vulkan_scale", " ".join(command))
            self.assertNotIn("vulkan", command)
        for command in self.step().commands():
            self.assertNotIn("metal", command)
            self.assertNotIn("scale", command)
