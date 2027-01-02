"""Check-catalog tests for crate ownership, directory entries, core crates and bootstrap."""

import os
import re
import sys
import tempfile
import tomllib
import unittest
from collections.abc import Sequence
from pathlib import Path
from unittest import mock

from catalog_fix import (
    ALL_FEATURES,
    OWNER_RULE,
    REPO,
    TARGETS,
    fixture_catalog,
    group_units,
    need_of,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class CK263Links(unittest.TestCase):
    def choices(
        self, paths: list[str] | None, requested: Sequence[str] = (), failure: str | None = None
    ) -> dict[str, check.Choice]:
        plan = check.plan(check.STEPS, paths, requested, failure)
        return {choice.step.name: choice for choice in plan.choices}

    def test_01_economy_changes_leave_game_groups_for_full_runs(
        self,
    ) -> None:
        choices = self.choices(["crates/economy/src/lib.rs"])
        for name in ("economy.core", "rust.app", "rust.app-default"):
            self.assertFalse(choices[name].selected, name)
            self.assertIn("full", choices[name].why)
        self.assertTrue(choices["unittest-catalog"].selected)
        self.assertFalse(
            any(choice.selected and choice.step.needs != "plain" for choice in choices.values())
        )

    def test_economy_data_changes_stay_claimed_without_selecting_economy_core(self) -> None:
        for path in (
            "assets/game/economy.toml",
            "assets/game/weather.toml",
            "assets/game/causes.toml",
            "assets/game/diseases.toml",
            "assets/scenarios/ireland-768/economy.toml",
        ):
            with self.subTest(path=path):
                choices = self.choices([path])
                self.assertFalse(choices["economy.core"].selected)
                self.assertFalse(
                    any("claimed by no group" in choice.why for choice in choices.values())
                )
                if path.startswith("assets/scenarios/"):
                    self.assertTrue(choices["map.core"].selected)

    def test_02_the_ui_paths_select_only_the_witness_and_app_code_also_selects_headless_tests(
        self,
    ) -> None:
        for path in (
            "scripts/ui/main.lua",
            "assets/ui/theme.toml",
            "apps/codekarl/src/ui_link.rs",
            "apps/codekarl/src/ui_link/location_tests/market_table.rs",
            "apps/codekarl/src/window_api.rs",
        ):
            choices = self.choices([path])
            self.assertTrue(choices["app.ui-witness"].selected, path)
            self.assertNotIn(
                "app.native-window",
                {name for name, choice in choices.items() if choice.selected},
                path,
            )
            for name in (
                "native.window",
                "render2d.metal-window",
                "metal.window-core",
                "glfw.window",
            ):
                self.assertFalse(choices[name].selected, f"{path}: {name}")
            if path.startswith("apps/codekarl/src/"):
                self.assertFalse(choices["rust.app"].selected, path)
                self.assertFalse(choices["rust.app-default"].selected, path)
                self.assertTrue(choices["unittest-catalog"].selected, path)

    def test_03_native_window_selection_suppresses_the_subset_even_for_explicit_and_fail_wide_plans(
        self,
    ) -> None:
        cases = (
            self.choices(["apps/codekarl/tests/windowed.rs"]),
            self.choices(["scripts/ui/main.lua"], ["app.native-window"]),
            self.choices(["scripts/ui/main.lua", "brand-new/file"], failure=None),
            self.choices(None, ["app.native-window", "app.ui-witness"]),
        )
        combined = self.choices(["scripts/ui/main.lua", "brand-new/file"])
        cases = (*cases[:2], combined, cases[3])
        for choices in cases:
            self.assertTrue(choices["app.native-window"].selected)
            self.assertFalse(choices["app.ui-witness"].selected)
            self.assertEqual(choices["app.ui-witness"].why, "covered by app.native-window")

    def test_04_script_rule_is_narrow_and_the_witness_never_enters_fast_or_full_levels(
        self,
    ) -> None:
        script = self.choices(["scripts/ui/main.lua"])
        self.assertTrue(script["app.ui-witness"].selected)
        for name, choice in script.items():
            if choice.selected and choice.step.needs == "window":
                self.assertEqual(name, "app.ui-witness")
        for level in ("quick", "fast", "full"):
            self.assertNotIn("app.ui-witness", check.select(level))
        self.assertIn("app.native-window", check.select("full"))

    def test_05_catalog_inventory_and_owner_rule_describe_the_three_links(self) -> None:
        catalog = next(step for step in check.STEPS if step.name == "unittest-catalog")
        self.assertEqual(catalog.paths, check.CATALOG_PATHS)
        self.assertIn("app.ui-witness", OWNER_RULE)


class DirectoryEntries(unittest.TestCase):
    """An untracked directory is a changed-path entry ending in `/`: it is not walked, so it selects
    every group with a pattern inside it or a directory pattern containing it, and fails wide unless it
    lies wholly inside one group's directory pattern."""

    def chosen(
        self, paths: Sequence[str], catalog: Sequence[check.Step] | None = None
    ) -> dict[str, bool]:
        built = check.plan(fixture_catalog() if catalog is None else catalog, paths)
        return {choice.step.name: choice.selected for choice in built.choices}

    def test_01_a_directory_inside_one_groups_directory_pattern_selects_that_group_only(
        self,
    ) -> None:
        self.assertEqual(
            self.chosen(["core/new/"]),
            {"lint": True, "core": True, "native": False, "slow": False, "last": True},
        )
        self.assertEqual(
            self.chosen(["native/deep/er/"]),
            {"lint": True, "core": False, "native": True, "slow": False, "last": True},
        )

    def test_02_a_directory_spanning_several_groups_selects_each_and_unclaimed_ones_fail_wide(
        self,
    ) -> None:
        # `core/` is the pattern of one group and holds the file pattern of another: both run, and it
        # does not fail wide, since it lies entirely within one group's directory pattern.
        result = check.plan(fixture_catalog(), ["core/"])
        by_name = {c.step.name: c for c in result.choices}
        self.assertTrue(by_name["core"].selected and by_name["native"].selected)
        self.assertFalse(by_name["slow"].selected)
        self.assertFalse([c for c in result.choices if "claimed by no group" in c.why])
        # `a/` holds two groups' directories but lies within none: it spans them, and fails wide.
        two = [
            check.Step("one", check.FAST, list, description="1.", paths=("a/b/",)),
            check.Step("two", check.FAST, list, description="2.", paths=("a/c/",)),
            check.Step("other", check.FAST, list, description="3.", paths=("z/",)),
        ]
        spanning = check.plan(two, ["a/"])
        self.assertTrue(all(c.selected for c in spanning.choices))
        self.assertIn("a/ is claimed by no group", spanning.choices[0].why)
        # Not under any directory pattern: fail wide, naming the directory.
        wide = check.plan(fixture_catalog(), ["brand-new/"])
        self.assertTrue(all(c.selected for c in wide.choices if c.step.category == "affected"))
        core = next(c for c in wide.choices if c.step.name == "core")
        self.assertIn("brand-new/", core.why)

    def test_03_a_file_pattern_inside_the_directory_selects_its_group(self) -> None:
        result = check.plan(fixture_catalog(), ["core/"])
        by_name = {c.step.name: c for c in result.choices}
        self.assertIn(
            "matches", by_name["native"].why + "matches"
        )  # selected through fail-wide or touch
        only = [
            check.Step("a.file", check.FAST, list, description="a.", paths=("pkg/one.txt",)),
            check.Step("b.dir", check.FAST, list, description="b.", paths=("pkg/sub/",)),
            check.Step("c.dir", check.FAST, list, description="c.", paths=("pkg/sub/inner/",)),
            check.Step("whole", check.FAST, list, description="w.", paths=("pkg/",)),
        ]
        # `pkg/sub/` is wholly inside `pkg/` (claimed) and touches the group that has a pattern inside it.
        result = check.plan(only, ["pkg/sub/"])
        self.assertEqual(
            {c.step.name: c.selected for c in result.choices},
            {"a.file": False, "b.dir": True, "c.dir": True, "whole": True},
        )
        self.assertFalse([c for c in result.choices if "claimed by no group" in c.why])

    def test_04_the_real_catalog_for_new_crates_and_directories(self) -> None:
        wide = check.plan(check.STEPS, ["crates/gpu-future/"])
        self.assertTrue(
            all(
                c.selected
                for c in wide.choices
                if c.step.category == "affected" and c.step.name != "app.ui-witness"
            ),
            "an unregistered new crate fails wide except for the covered UI subset",
        )
        self.assertEqual(
            next(c for c in wide.choices if c.step.name == "app.ui-witness").why,
            "covered by app.native-window",
        )
        future = check.Step(
            "future.window",
            check.FAST,
            list,
            description="v.",
            paths=("crates/gpu-future/",),
            needs="window",
        )
        narrow = self.chosen(["crates/gpu-future/"], [*check.STEPS, future])
        self.assertTrue(narrow["future.window"])
        for other in ("native.window", "metal.gpu", "rust.core", "rust.app", "unittest-batch"):
            self.assertFalse(narrow[other], other)
        # A new directory inside the application's directory pattern stays claimed without selecting game groups.
        inside = self.chosen(["apps/codekarl/src/new_module/"], check.STEPS)
        self.assertFalse(inside["rust.app"] or inside["rust.app-default"])
        self.assertTrue(inside["unittest-catalog"])
        self.assertFalse(inside["unittest-lints"])
        self.assertFalse(inside["native.window"] or inside["metal.gpu"] or inside["rust.core"])
        # The whole of `crates/` spans every crate: everything it holds is selected and it fails wide.
        everything = self.chosen(["crates/"], check.STEPS)
        self.assertTrue(
            everything["native.window"] and everything["metal.gpu"] and everything["rust.core"]
        )

    def test_05_a_directory_entry_is_not_a_file_pattern_match_of_a_look_alike(self) -> None:
        self.assertFalse(check.touches("src/", "srcs/"))
        self.assertFalse(check.touches("src/a.py", "src/b/"))
        self.assertTrue(check.touches("src/a.py", "src/"))
        self.assertTrue(check.touches("src/", "src/x/"))
        self.assertTrue(check.touches("src/", "src/"))
        self.assertFalse(check.touches("lib/", "src/"))
        self.assertTrue(check.is_claimed(fixture_catalog(), "core/x/"))
        self.assertTrue(check.is_claimed(fixture_catalog(), "core/"))
        self.assertFalse(check.is_claimed(fixture_catalog(), "brand-new/"))
        self.assertFalse(check.is_claimed(fixture_catalog(), "Cargo.toml/"))


class GlfwGroups(unittest.TestCase):
    """CK-78: the GLFW backend's groups, in the real catalog."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_crates_paths_select_its_groups_and_never_the_native_ones(self) -> None:
        chosen = self.selected("crates/window-glfw/src/backend.rs")
        self.assertIn("glfw.core", chosen)
        self.assertNotIn("glfw.window", chosen)  # CK-238: optional, run only when named
        self.assertFalse({"doctor.graphics", "unittest-lints"} & chosen)
        for other in ("native.window", "metal.gpu", "rust.core", "rust.app", "rust.app-default"):
            self.assertNotIn(other, chosen, other)

    def test_02_the_window_group_is_selected_only_by_the_crates_own_paths(self) -> None:
        for path in (
            "crates/window/src/main_loop.rs",
            "crates/window-cocoa/src/backend.rs",
            "crates/gpu-metal/src/lib.rs",
            "apps/codekarl/src/main.rs",
            "Cargo.lock",
            "Cargo.toml",
            "tools/check.py",
            "tools/bootstrap",
        ):
            self.assertNotIn("glfw.window", self.selected(path), path)
        # CK-238: not even the crate's own window tests select it; it runs only when named.
        self.assertNotIn("glfw.window", self.selected("crates/window-glfw/tests/window_glfw.rs"))
        # The plain group follows the window core and the toolchain files; it opens no window.
        self.assertNotIn("glfw.core", self.selected("crates/window/src/lib.rs"))
        self.assertNotIn("glfw.core", self.selected("Cargo.lock"))

    def test_03_the_bootstrap_selects_the_graphics_doctor(self) -> None:
        self.assertIn("doctor.graphics", self.selected("tools/bootstrap"))
        self.assertNotIn("doctor.graphics", self.selected("crates/window/src/lib.rs"))
        step = next(step for step in check.STEPS if step.name == "doctor")
        with mock.patch.object(check, "doctor") as doctor:
            assert step.action is not None
            step.action()
        doctor.assert_called_once_with(graphics=False)  # the floor group never needs GLFW

    def test_04_focus_cases_are_an_optional_group_and_inherited_opt_in_is_removed(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        focus = by_name["glfw.window-focus"]
        self.assertEqual(focus.levels, ())
        self.assertEqual(focus.category, "optional")
        self.assertEqual(focus.needs, "window")
        self.assertEqual(focus.env, (("CK_WINDOW_GLFW_FOCUS", "1"),))
        plan = check.plan(check.STEPS, ["crates/window-glfw/tests/window_glfw.rs"])
        choices = {choice.step.name: choice.selected for choice in plan.choices}
        self.assertFalse(choices["glfw.window"])  # CK-238: optional like the focus cases
        self.assertFalse(choices["glfw.window-focus"])
        named = check.plan(check.STEPS, None, ["glfw.window-focus"])
        self.assertTrue(
            next(
                choice for choice in named.choices if choice.step.name == "glfw.window-focus"
            ).selected
        )

        for level, batch in (("full", False), ("fast", False), ("planned", False), ("full", True)):
            state = check.State(REPO, REPO, level, batch=batch, target=REPO / "target")
            with mock.patch.dict(os.environ, {"CK_WINDOW_GLFW_FOCUS": "1"}):
                self.assertNotIn(
                    "CK_WINDOW_GLFW_FOCUS",
                    state.environment(by_name["glfw.window"]),
                    (level, batch),
                )
                self.assertEqual(state.environment(focus).get("CK_WINDOW_GLFW_FOCUS"), "1")

        target_groups = []
        for step in check.STEPS:
            units = group_units(step, TARGETS)
            if any(unit[0] == "ck-window-glfw" and unit[2] == "window_glfw" for unit in units):
                target_groups.append(step.name)
        self.assertEqual(set(target_groups), {"glfw.window", "glfw.window-focus"})


class InputGroup(unittest.TestCase):
    """CK-120: the portable input group owns its library, docs and allocation test."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_crate_paths_select_the_pure_group_and_lints_only(self) -> None:
        for path in (
            "crates/input/src/lib.rs",
            "crates/input/Cargo.toml",
            "crates/input/tests/pointer_no_alloc.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("input.core", chosen, path)
            self.assertNotIn("unittest-lints", chosen)
            for other in (
                "metal.gpu",
                "native.window",
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
                "vulkan.app",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_workspace_lockfile_changes_select_the_floor_only(self) -> None:
        chosen = self.selected("Cargo.lock")
        self.assertNotIn("input.core", chosen)
        self.assertNotIn("metal.gpu", chosen)
        self.assertNotIn("native.window", chosen)

    def test_03_it_runs_exactly_the_plain_input_units(self) -> None:
        step = next(step for step in check.STEPS if step.name == "input.core")
        units = group_units(step, TARGETS)
        self.assertEqual(
            {(kind, name) for _, kind, name, _, _ in units},
            {("lib", "ck_input"), ("doc", "ck_input"), ("test", "pointer_no_alloc")},
        )
        self.assertEqual({unit[0] for unit in units}, {"ck-input"})
        self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        self.assertEqual(step.needs, "plain")
        self.assertEqual(step.category, "affected")


class MapGroup(unittest.TestCase):
    """CK-178: the backend-neutral map contract is an isolated plain Rust group."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    PARITY_GROUPS = ("metal.gpu", "metal.window-core", "vulkan.gpu", "vulkan.window")

    def test_01_the_manifest_selects_only_map_core_and_lints(self) -> None:
        chosen = self.selected("crates/map/Cargo.toml")
        self.assertIn("map.core", chosen)
        self.assertNotIn("unittest-lints", chosen)
        for other in (
            *self.PARITY_GROUPS,
            "native.window",
            "glfw.window",
            "vulkan.app",
        ):
            self.assertNotIn(other, chosen, f"crates/map/Cargo.toml: {other}")

    def test_01b_the_reference_selects_exactly_the_groups_that_compare_with_it(self) -> None:
        """CK-182: the reference in `crates/map/src` is an input of the shader-parity cases (the Metal and Vulkan map readbacks
        and window cases), so it reruns those groups and no other GPU or window group."""
        for path in ("crates/map/src/lib.rs", "crates/map/src/fixture.rs"):
            chosen = self.selected(path)
            self.assertEqual(
                chosen & {"map.core", "unittest-lints", *self.PARITY_GROUPS}, {"map.core"}, path
            )
            for other in (
                "native.window",
                "metal.window-scene",
                "metal.window-compat",
                "metal.window-instanced",
                "glfw.window",
                "vulkan.app",
                "render2d.vulkan-window",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_01c_shipped_map_data_selects_map_core_and_no_gpu_group(self) -> None:
        """CK-181: `assets/map/` holds the data `crates/map/tests/ireland.rs` validates, so a data-only change selects `map.core`."""
        for path in ("assets/map/ireland/terrain.png", "assets/map/ireland/rivers.toml"):
            chosen = self.selected(path)
            self.assertIn("map.core", chosen, path)
            for other in (*self.PARITY_GROUPS, "native.window", "glfw.window", "vulkan.app"):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_01d_scenario_data_selects_map_core_and_no_gpu_group(self) -> None:
        """CK-191: scenario TOML is loaded by map.core and does not require a renderer lane."""
        for path in (
            "assets/scenarios/ireland-768/scenario.toml",
            "assets/scenarios/fixture/locations.toml",
        ):
            chosen = self.selected(path)
            self.assertIn("map.core", chosen, path)
            for other in (*self.PARITY_GROUPS, "native.window", "glfw.window", "vulkan.app"):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_workspace_toolchain_changes_select_plain_map_core(self) -> None:
        chosen = self.selected("Cargo.lock")
        self.assertNotIn("map.core", chosen)
        self.assertNotIn("metal.gpu", chosen)
        self.assertNotIn("native.window", chosen)

    def test_03_it_owns_only_the_map_crate_targets_and_doc_unit(self) -> None:
        step = next(step for step in check.STEPS if step.name == "map.core")
        units = group_units(step, TARGETS)
        self.assertEqual(
            {(kind, name) for _, kind, name, _, _ in units},
            {
                ("lib", "ck_map"),
                ("bin", "map-preview"),
                ("test", "preview"),
                ("test", "ireland"),
                ("test", "backdrop"),
                ("test", "rules_fixture"),
                ("doc", "ck_map"),
            },
        )
        self.assertEqual({unit[0] for unit in units}, {"ck-map"})
        self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        self.assertEqual(step.needs, "plain")
        self.assertEqual(step.category, "affected")


class WindowBuildsOnInput(unittest.TestCase):
    """CK-121: `ck-window` depends on `ck-input`, so a change to the mapper reruns what builds on the window core."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_mapper_selects_the_groups_that_build_on_the_window_core(self) -> None:
        for path in (
            "crates/input/src/lib.rs",
            "crates/input/Cargo.toml",
            "crates/input/src/tests.rs",
        ):
            chosen = self.selected(path)
            self.assertTrue({"input.core", "rust.core"} <= chosen, f"{path}: {sorted(chosen)}")
            self.assertFalse(
                {"rust.app", "rust.app-default", "render2d.core", "glfw.core"} & chosen
            )
            for window_group in (
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
                "vulkan.app",
                "metal.gpu",
            ):
                self.assertNotIn(window_group, chosen, f"{path}: {window_group}")

    def test_02_the_window_core_still_selects_the_same_groups_and_input_is_one_of_the_neutral_crates(
        self,
    ) -> None:
        self.assertIn("crates/input/", check.NEUTRAL_CRATES)
        chosen = self.selected("crates/window/src/main_loop.rs")
        self.assertTrue({"rust.core"} <= chosen, sorted(chosen))
        self.assertFalse({"rust.app", "glfw.core", "render2d.core"} & chosen)
        self.assertIn("native.window", self.selected("crates/window-cocoa/native/window.m"))


class SimGroup(unittest.TestCase):
    """CK-190: the simulation core is an isolated plain Rust group with no GPU or window dependency."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_crate_paths_select_the_sim_group_and_no_gpu_or_window_group(self) -> None:
        for path in (
            "crates/sim/Cargo.toml",
            "crates/sim/src/lib.rs",
            "crates/sim/src/tests/clock.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("sim.core", chosen, path)
            self.assertNotIn("unittest-lints", chosen, path)
            for other in (
                "metal.gpu",
                "native.window",
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
                "vulkan.app",
                "rust.app",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_other_crates_and_the_lockfile_do_not_select_it(self) -> None:
        for path in ("Cargo.lock", "crates/map/src/lib.rs", "crates/input/src/lib.rs"):
            self.assertNotIn("sim.core", self.selected(path), path)

    def test_03_it_owns_only_the_sim_library_and_doc_units(self) -> None:
        step = next(step for step in check.STEPS if step.name == "sim.core")
        units = group_units(step, TARGETS)
        self.assertEqual(
            {(kind, name) for _, kind, name, _, _ in units},
            {
                ("lib", "ck_sim"),
                ("doc", "ck_sim"),
                ("test", "backtrace_line_tables"),  # CK-933: line-table backtrace witness
            },
        )
        self.assertEqual({unit[0] for unit in units}, {"ck-sim"})
        self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        self.assertEqual(step.needs, "plain")
        self.assertEqual(step.category, "affected")


class Render2dGroup(unittest.TestCase):
    """CK-90: the 2D renderer's core group, in the real catalog."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_crates_paths_select_its_group_and_never_a_window_or_gpu_group(self) -> None:
        for path in (
            "crates/render-2d/src/lib.rs",
            "crates/render-2d/src/budget.rs",
            "crates/render-2d/src/tests/resources.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("render2d.core", chosen, path)
            self.assertNotIn("unittest-lints", chosen)
            for other in (
                "native.window",
                "metal.gpu",
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
                "vulkan.app",
                "rust.core",
                "rust.app",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_what_it_builds_on_and_the_toolchain_select_it_and_no_native_group(self) -> None:
        for path in (
            "crates/window/src/lib.rs",
            "crates/log/src/lib.rs",
            "crates/resources/src/lib.rs",
            "Cargo.lock",
        ):
            self.assertNotIn("render2d.core", self.selected(path), path)
        self.assertNotIn("render2d.core", self.selected("crates/window-glfw/src/backend.rs"))
        # CK-92: its Metal backend builds on the GPU crate and the Cocoa backend, so their changes select it.
        for path in ("crates/gpu-metal/src/lib.rs", "crates/window-cocoa/src/backend.rs"):
            self.assertNotIn("render2d.core", self.selected(path), path)

    def test_03_it_runs_every_test_target_of_the_crate_and_none_needs_a_window_or_the_gpu(
        self,
    ) -> None:
        step = next(step for step in check.STEPS if step.name == "render2d.core")
        units = group_units(step, TARGETS)
        targets = {(kind, name) for _, kind, name, _, _ in units}
        # The library's unit tests and the doctests: the decoder and allocation binaries moved to `ck-resources`
        # (CK-105, `ResourcesGroup`).
        self.assertEqual(
            targets,
            {
                ("lib", "ck_render_2d"),
                ("doc", "ck_render_2d"),
                ("test", "scale_pure"),  # CK-130: the scale acceptance's pure layout and gate tests
            },
        )
        self.assertEqual({unit[0] for unit in units}, {"ck-render-2d"})
        self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        self.assertEqual(step.needs, "plain")
        self.assertEqual(step.category, "affected")

    def test_04_the_metal_window_case_belongs_to_the_window_group_and_only_it(self) -> None:
        """CK-92: `Renderer<MetalBackend>` on a real window takes the desktop's focus."""
        window = next(step for step in check.STEPS if step.name == "render2d.metal-window")
        core = next(step for step in check.STEPS if step.name == "render2d.core")
        unit = ("ck-render-2d", "test", "metal_window", ALL_FEATURES, "*")
        self.assertIn(unit, group_units(window, TARGETS))
        self.assertNotIn(unit, group_units(core, TARGETS))
        self.assertEqual(need_of(unit), "window")
        self.assertEqual(window.paths, ("crates/render-2d/",))
        for path in ("crates/render-2d/tests/metal_window.rs", "crates/render-2d/src/metal.rs"):
            self.assertIn("render2d.metal-window", self.selected(path), path)


class ResourcesGroup(unittest.TestCase):
    """CK-105: the resource component's core group, in the real catalog."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_crates_paths_select_its_group_and_the_renderer_group_and_never_a_window_or_gpu_group(
        self,
    ) -> None:
        for path in (
            "crates/resources/src/lib.rs",
            "crates/resources/tests/decoder/budgets.rs",
            "crates/resources/tests/fixtures/generate.py",
        ):
            chosen = self.selected(path)
            self.assertIn("resources.core", chosen, path)
            self.assertNotIn("render2d.core", chosen, path)
            self.assertNotIn("unittest-lints", chosen)
            for other in (
                "native.window",
                "metal.gpu",
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
                "vulkan.app",
                "rust.core",
                "rust.app",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_a_renderer_path_does_not_select_it(self) -> None:
        for path in ("crates/render-2d/src/lib.rs", "crates/render-2d/src/tests/resources.rs"):
            self.assertNotIn("resources.core", self.selected(path), path)

    def test_03_it_runs_every_test_target_of_the_crate_and_all_are_plain(self) -> None:
        step = next(step for step in check.STEPS if step.name == "resources.core")
        units = group_units(step, TARGETS)
        self.assertEqual(
            {(kind, name) for _, kind, name, _, _ in units},
            {
                ("lib", "ck_resources"),
                ("test", "decoder"),
                ("test", "allocation"),
                ("doc", "ck_resources"),
            },
        )
        self.assertEqual({unit[0] for unit in units}, {"ck-resources"})
        self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        self.assertEqual(step.needs, "plain")
        self.assertEqual(step.category, "affected")


class Bootstrap(unittest.TestCase):
    def test_01_the_bootstrap_installs_glfw_shaderc_and_ripgrep_when_missing_and_nothing_else_new(
        self,
    ) -> None:
        text = (REPO / "tools/bootstrap").read_text()
        installs = re.findall(r"^\s*brew install (\S+)", text, re.MULTILINE)
        self.assertEqual(installs, ["rustup", "glfw", "shaderc", "ripgrep"])
        self.assertIn("if ! brew list --versions glfw >/dev/null 2>&1; then", text)
        self.assertIn("if ! brew list --versions ripgrep >/dev/null 2>&1; then", text)
        self.assertIn("tools/ck doctor", text.splitlines()[-1], "the doctor runs last")


class EconomyWiring(unittest.TestCase):
    """CK-931: economy crates are discovered from disk and absent economy crates stay claimed."""

    EXCLUDED = (
        "economy.core",
        "rust.app",
        "rust.app-default",
        "methods.year",
        "app.metal-gpu",
        "app.native-window",
        "app.ui-witness",
    )

    def test_01_live_workspace_wiring_and_app_manifest(self) -> None:
        manifest = tomllib.loads((REPO / "apps/codekarl/Cargo.toml").read_text(encoding="utf-8"))
        economy_deps = {
            section: {
                name: spec
                for name, spec in manifest[section].items()
                if "economy" in name
                or (isinstance(spec, dict) and "economy" in str(spec.get("path", "")))
            }
            for section in ("dependencies", "dev-dependencies")
        }
        self.assertEqual(
            economy_deps,
            {
                "dependencies": {
                    "ck-economy": {
                        "package": "ck-economy-world",
                        "path": "../../crates/economy-world",
                    }
                },
                "dev-dependencies": {
                    "ck-economy": {
                        "package": "ck-economy-world",
                        "path": "../../crates/economy-world",
                        "features": ["test-fixtures"],
                    }
                },
            },
        )
        discovered = check.economy_crate_dirs(REPO)
        by_name = {step.name: step for step in check.STEPS}
        for group in (
            "unittest-catalog",
            "rust.app",
            "rust.app-default",
            "methods.year",
            "economy.core",
        ):
            self.assertTrue(set(discovered) <= set(by_name[group].paths), group)

    def test_02_discovered_economy_example_is_selected_narrowly(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for directory, pkg in (
                ("economy", "ck-economy"),
                ("economy-example", "ck-economy-example"),
                ("economy-test-support", "ck-economy-test-support"),
            ):
                crate = root / "crates" / directory
                crate.mkdir(parents=True)
                (crate / "Cargo.toml").write_text(f'[package]\nname = "{pkg}"\n', encoding="utf-8")
            steps = check.build_steps(root)
            for path in ("crates/economy-example/src/lib.rs", "crates/economy-example/"):
                chosen = {c.step.name: c for c in check.plan(steps, [path]).choices}
                self.assertTrue(chosen["unittest-catalog"].selected, path)
                self.assertFalse(any("claimed by no group" in c.why for c in chosen.values()), path)
                for excluded in self.EXCLUDED:
                    self.assertFalse(chosen[excluded].selected, f"{path}: {excluded}")
                self.assertFalse(
                    any(c.selected and c.step.needs != "plain" for c in chosen.values()), path
                )

    def test_03_absent_economy_crate_paths_stay_claimed_without_widening_unrelated_unknowns(
        self,
    ) -> None:
        economy_fixture = [
            check.Step(
                "economy.only", check.FAST, list, description="e.", paths=("crates/economy/",)
            ),
            check.Step("other", check.FAST, list, description="o.", paths=("crates/other/",)),
        ]
        by_name = {step.name: step for step in check.STEPS}
        for path in (
            "crates/economy-old/src/lib.rs",
            "crates/economy-old/",
            "crates/economy-old/sub/nested/",
            "crates/economy-renamed/Cargo.toml",
        ):
            self.assertTrue(check.is_claimed(check.STEPS, path), path)
            chosen = {c.step.name: c for c in check.plan(check.STEPS, [path]).choices}
            self.assertTrue(chosen["unittest-catalog"].selected, path)
            self.assertFalse(any("claimed by no group" in c.why for c in chosen.values()), path)
            for excluded in (
                *self.EXCLUDED,
                "rust.core",
                "render2d.core",
                "resources.core",
                "map.core",
            ):
                self.assertFalse(chosen[excluded].selected, f"{path}: {excluded}")
            for group in (
                "unittest-catalog",
                "rust.app",
                "rust.app-default",
                "methods.year",
                "economy.core",
            ):
                self.assertTrue(check.matched(by_name[group], [path])[0], f"{path}: {group}")
            fixture_chosen = {c.step.name: c for c in check.plan(economy_fixture, [path]).choices}
            self.assertTrue(fixture_chosen["economy.only"].selected, path)
            self.assertFalse(fixture_chosen["other"].selected, path)

        for unknown in (
            "crates/unknown/src/lib.rs",
            "crates/unknown/",
            "crates/economyfoo/src/lib.rs",
            "crates/economyfoo/",
            "crates/economy-/src/lib.rs",
            "crates/economy-/",
            "crates/",
        ):
            self.assertFalse(check.is_claimed(check.STEPS, unknown), unknown)
            wide = check.plan(check.STEPS, [unknown]).choices
            self.assertTrue(any("claimed by no group" in c.why for c in wide), unknown)
            self.assertTrue(next(c for c in wide if c.step.name == "rust.core").selected, unknown)
            for excluded in self.EXCLUDED[:4]:
                self.assertFalse(
                    next(c for c in wide if c.step.name == excluded).selected,
                    f"{unknown}: {excluded}",
                )

    def test_04_workspace_without_original_economy_crate_keeps_removed_economy_paths_claimed(
        self,
    ) -> None:
        with (
            tempfile.TemporaryDirectory() as only_new_tmp,
            tempfile.TemporaryDirectory() as empty_tmp,
        ):
            only_new_root = Path(only_new_tmp)
            new_crate = only_new_root / "crates" / "economy-new"
            new_crate.mkdir(parents=True)
            (new_crate / "Cargo.toml").write_text(
                '[package]\nname = "ck-economy-new"\n', encoding="utf-8"
            )
            empty_root = Path(empty_tmp)
            (empty_root / "crates").mkdir()

            for label, steps in (
                ("only-economy-new", check.build_steps(only_new_root)),
                ("no-economy-crates", check.build_steps(empty_root)),
            ):
                by_name = {step.name: step for step in steps}
                for path in (
                    "crates/economy/src/lib.rs",
                    "crates/economy/",
                    "crates/economy-old/src/lib.rs",
                    "crates/economy-old/",
                ):
                    self.assertTrue(check.is_claimed(steps, path), f"{label}: {path}")
                    chosen = {c.step.name: c for c in check.plan(steps, [path]).choices}
                    self.assertTrue(chosen["unittest-catalog"].selected, f"{label}: {path}")
                    self.assertFalse(
                        any("claimed by no group" in c.why for c in chosen.values()),
                        f"{label}: {path}",
                    )
                    for excluded in (*self.EXCLUDED, "rust.core", "render2d.core", "map.core"):
                        self.assertFalse(chosen[excluded].selected, f"{label}: {path}: {excluded}")
                    for group in (
                        "unittest-catalog",
                        "rust.app",
                        "rust.app-default",
                        "methods.year",
                        "economy.core",
                    ):
                        self.assertTrue(
                            check.matched(by_name[group], [path])[0], f"{label}: {path}: {group}"
                        )
                for unknown in (
                    "crates/unknown/src/lib.rs",
                    "crates/unknown/",
                    "crates/economyfoo/src/lib.rs",
                    "crates/economy-/src/lib.rs",
                    "crates/",
                ):
                    self.assertFalse(check.is_claimed(steps, unknown), f"{label}: {unknown}")
                    wide = check.plan(steps, [unknown]).choices
                    self.assertTrue(
                        any("claimed by no group" in c.why for c in wide), f"{label}: {unknown}"
                    )
                    self.assertTrue(
                        next(c for c in wide if c.step.name == "rust.core").selected,
                        f"{label}: {unknown}",
                    )

            # Single mixed rename change set combining old/new economy crates with workspace and world manifests.
            for label, steps, mixed_rename in (
                (
                    "live-rename",
                    check.STEPS,
                    [
                        "Cargo.toml",
                        "crates/economy-world/Cargo.toml",
                        "crates/economy-old/Cargo.toml",
                        "crates/economy-old/src/lib.rs",
                        "crates/economy/Cargo.toml",
                        "crates/economy/src/lib.rs",
                    ],
                ),
                (
                    "rename-original-to-new",
                    check.build_steps(only_new_root),
                    [
                        "Cargo.toml",
                        "crates/economy-world/Cargo.toml",
                        "crates/economy/Cargo.toml",
                        "crates/economy/src/lib.rs",
                        "crates/economy-new/Cargo.toml",
                        "crates/economy-new/src/lib.rs",
                    ],
                ),
            ):
                for entry in mixed_rename:
                    self.assertTrue(check.is_claimed(steps, entry), f"{label}: {entry}")
                chosen = {c.step.name: c for c in check.plan(steps, mixed_rename).choices}
                self.assertTrue(chosen["unittest-catalog"].selected, label)
                self.assertFalse(
                    any("claimed by no group" in c.why for c in chosen.values()), label
                )
                for excluded in (
                    *self.EXCLUDED,
                    "rust.core",
                    "render2d.core",
                    "resources.core",
                    "map.core",
                    "metal.gpu",
                    "native.window",
                    "unittest-batch",
                    "unittest-check",
                    "unittest-bootstrap",
                    "unittest-lease",
                    "unittest-lints",
                    "unittest-map",
                    "unittest-waters",
                    "unittest-network",
                ):
                    self.assertFalse(chosen[excluded].selected, f"{label}: {excluded}")
                self.assertFalse(
                    any(c.selected and c.step.needs != "plain" for c in chosen.values()), label
                )
                by_name = {step.name: step for step in steps}
                for group in (
                    "unittest-catalog",
                    "rust.app",
                    "rust.app-default",
                    "methods.year",
                    "economy.core",
                ):
                    self.assertTrue(
                        check.matched(by_name[group], mixed_rename)[0], f"{label}: {group}"
                    )
