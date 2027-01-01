"""CK-77: the check catalog, its ownership of every test unit, and the planned check.

Three kinds of proof, none of them from labels alone:

- the **commands** of every group are parsed into the test units they run (a package, a target, a
  feature variant and, for the two split runners, a case set) and compared with the units of the whole
  workspace, read from `cargo metadata`: the groups are disjoint and together exactly the full run;
- what each group **needs** (nothing, the GPU, or the desktop's focus) is derived from those units by an
  oracle written here, and must equal the group's own classification, so a group that is not classified
  as taking focus cannot start a window test, directly or through a nested recipe;
- the **planner** and the **change set** are run on fixture catalogs and on a disposable repository.

No test here opens a window or touches the GPU.
"""

import os
import re
import subprocess
import sys
import unittest
from collections.abc import Sequence
from io import StringIO
from pathlib import Path
from unittest import mock

from catalog_fix import (
    ALL_FEATURES,
    RELEASE_METAL,
    RELEASE_VULKAN,
    REPO,
    SCALE_TARGETS,
    SPLIT_RUNNERS,
    TARGETS,
    VULKAN_SCALE_TARGETS,
    Unit,
    fixture_catalog,
    full_units,
    group_units,
    need_of,
    parse_cargo_test,
    section,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class ApplicationPartition(unittest.TestCase):
    def test_the_library_runs_once_and_whole_with_every_feature(self) -> None:
        # CK-840: no second group and no filter, in a batch as in a full run.
        full_library = [
            (step.name, command)
            for step in check.STEPS
            if step.name not in ("methods.year", "rust.app-default")
            for command in (step.commands() if step.action is None else [])
            if command[:4] == ["cargo", "test", "-p", "codekarl"] and "--lib" in command
        ]
        self.assertEqual([name for name, _ in full_library], ["rust.app"])
        self.assertNotIn("--", full_library[0][1])
        self.assertIn("rust.app", check.select("full"))
        for path in ("apps/codekarl/src/lib.rs", "crates/economy/src/lib.rs"):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertNotIn("rust.app", chosen)
        named = {
            c.step.name for c in check.plan(check.STEPS, None, ["rust.app"]).choices if c.selected
        }
        self.assertIn("rust.app", named)

    def test_default_filters_name_real_tests(self) -> None:
        self.assertTrue(check.APP_DEFAULT_TESTS)
        sources = "\n".join(p.read_text() for p in (REPO / "apps/codekarl").rglob("*.rs"))
        for name in check.APP_DEFAULT_TESTS:
            self.assertRegex(sources, rf"(?m)^\s*fn {re.escape(name)}\s*\(")


class Ownership(unittest.TestCase):
    """Every unit of the full run belongs to exactly one group, derived from the commands."""

    def test_01_the_groups_run_disjoint_units_that_together_are_exactly_the_full_run(self) -> None:
        owners: dict[Unit, list[str]] = {}
        for step in check.STEPS:
            # These groups are named subsets of a target owned by another group, not additional full-run units.
            if step.name in ("glfw.window-focus", "app.ui-witness"):
                continue
            for unit in group_units(step, TARGETS):
                owners.setdefault(unit, []).append(step.name)
        shared = {unit: names for unit, names in owners.items() if len(names) > 1}
        self.assertEqual(shared, {}, "a unit is run by two groups")
        full = full_units(TARGETS)
        # CK-130: `metal.scale` runs the two scale harnesses as the recipe builds them (release, `--features metal`), which is
        # none of the full run's variants. Those units are matched by target: they are exactly the scale harnesses, and the full
        # run's all-features instances of those targets (no-ops without `CK_SCALE_RUN`) are the ones they stand for.
        scale_build = {unit for unit in owners if unit[3] == RELEASE_METAL}
        self.assertEqual({unit[:3] for unit in scale_build}, SCALE_TARGETS)
        self.assertEqual(
            {owners[unit][0] for unit in scale_build}, {"metal.scale", "app.metal-scale"}
        )
        # CK-162: and `vulkan.scale` runs its two as the Vulkan recipe builds them (release, `--features vulkan`), by target the same way.
        vulkan_scale_build = {unit for unit in owners if unit[3] == RELEASE_VULKAN}
        self.assertEqual({unit[:3] for unit in vulkan_scale_build}, VULKAN_SCALE_TARGETS)
        self.assertEqual(
            {owners[unit][0] for unit in vulkan_scale_build}, {"vulkan.scale", "app.vulkan-scale"}
        )
        scale_build |= vulkan_scale_build
        every_scale_target = SCALE_TARGETS | VULKAN_SCALE_TARGETS
        stood_for = {
            unit for unit in full if unit[:3] in every_scale_target and unit[3] == ALL_FEATURES
        }
        self.assertEqual({unit[:3] for unit in stood_for}, every_scale_target)
        self.assertEqual(
            sorted(full - owners.keys() - stood_for),
            [],
            "a unit of the full run belongs to no group",
        )
        self.assertEqual(
            sorted(owners.keys() - full - scale_build),
            [],
            "a group runs something the full run does not",
        )

    def test_01b_the_ui_witness_is_an_exact_named_subset_of_the_native_window_target(self) -> None:
        expected = (
            "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window",
            "a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag",
        )
        step = next(step for step in check.STEPS if step.name == "app.ui-witness")
        command = step.commands()[0]
        packages, explicit, variant, chosen_set, filters = parse_cargo_test(command, TARGETS)
        self.assertEqual(
            (packages, explicit, variant, chosen_set, filters),
            (["codekarl"], [("test", "windowed")], ALL_FEATURES, None, expected),
        )
        self.assertEqual(
            group_units(step, TARGETS),
            {("codekarl", "test", "windowed", ALL_FEATURES, f"filter:{name}") for name in expected},
        )
        suite = next(step for step in check.STEPS if step.name == "app.native-window")
        self.assertEqual(
            group_units(suite, TARGETS),
            {("codekarl", "test", "windowed", ALL_FEATURES, "*")},
        )
        source = (REPO / "apps/codekarl/tests/windowed.rs").read_text()
        for name in expected:
            self.assertEqual(source.count(f"case!({name})"), 1, name)
        self.assertIn("Mode::Quiet", source)
        self.assertIn("Mode::Typing", source)
        self.assertEqual(step.needs, "window")
        self.assertEqual(step.levels, ())

    def test_02_the_oracle_matches_every_groups_classification(self) -> None:
        rank = {"plain": 0, "gpu": 1, "window": 2}
        for step in check.STEPS:
            units = group_units(step, TARGETS)
            needed = max((need_of(unit) for unit in units), default="plain", key=rank.__getitem__)
            self.assertEqual(
                step.needs, needed, f"{step.name} is classified {step.needs}, runs {needed}"
            )
            if step.needs == "plain":
                self.assertEqual([u for u in units if need_of(u) != "plain"], [], step.name)

    def test_03_only_the_window_groups_run_a_window_unit_and_only_the_gpu_groups_a_gpu_unit(
        self,
    ) -> None:
        by_need: dict[str, set[str]] = {"gpu": set(), "window": set()}
        for step in check.STEPS:
            for unit in group_units(step, TARGETS):
                if need_of(unit) != "plain":
                    by_need[need_of(unit)].add(step.name)
        self.assertEqual(
            by_need["window"],
            {
                "native.window",
                "app.native-window",
                "app.ui-witness",
                "render2d.metal-window",
                "metal.window-core",
                "metal.window-scene",
                "metal.window-compat",
                "metal.window-instanced",
                "metal.scale",
                "app.metal-scale",
                "vulkan.scale",
                "app.vulkan-scale",
                "glfw.window",
                "glfw.window-focus",
                "vulkan.window",
                "render2d.vulkan-window",
                "vulkan.app",
            },
        )
        self.assertEqual(by_need["gpu"], {"metal.gpu", "app.metal-gpu", "vulkan.gpu"})

    def test_04_the_floor_and_python_groups_run_no_cargo_test_and_nothing_nested_that_does(
        self,
    ) -> None:
        for step in check.STEPS:
            if (
                step.category == "floor"
                or step.name.startswith("unittest-")
                or step.name == "chat-ci"
            ):
                self.assertEqual(group_units(step, TARGETS), set(), step.name)
                self.assertEqual(step.needs, "plain", step.name)
        # `check.py` is started by one Python test only: the real-toolchain lease test, over these groups.
        self.assertEqual(check.REAL_TOOLCHAIN_GROUPS, ("rust.core",))
        for name in check.REAL_TOOLCHAIN_GROUPS:
            step = next(step for step in check.STEPS if step.name == name)
            self.assertEqual(step.needs, "plain")
            self.assertTrue(group_units(step, TARGETS), "the real workload runs real Cargo tests")

    def test_05_the_real_check_py_runs_of_the_suite_are_planned_runs_over_the_focus_free_groups(
        self,
    ) -> None:
        """A real run of the full level would start the native window tests. The suite starts `check.py`
        for real in exactly two places (the real-toolchain lease test), both with the planned arguments."""
        fix_source = (REPO / "tests/check_fix.py").read_text()
        self.assertIn(
            'REAL_CHECK_ARGUMENTS = ["--group", *check.REAL_TOOLCHAIN_GROUPS]', fix_source
        )
        starts = 0
        guarded = 0
        for path in sorted((REPO / "tests").glob("*.py")):
            if path.name == "test_check_catalog.py":
                continue
            source = path.read_text()
            starts += source.count('str(copy / "tools/check.py")')
            guarded += source.count('str(copy / "tools/check.py"), *REAL_CHECK_ARGUMENTS')
            self.assertNotIn('check.py"), cwd', source, path.name)
        self.assertEqual((starts, guarded), (2, 2))

    def test_06_each_split_runner_declares_exactly_the_sets_the_groups_use(self) -> None:
        declared = {
            ("ck-gpu-metal", "presenter"): re.findall(
                r'\("([\w-]+)", CaseSet::\w+\)',
                section((REPO / "crates/gpu-metal/tests/presenter.rs").read_text(), "const SETS"),
            ),
            ("codekarl", "cli_spec"): re.findall(
                r'\("(\w+)", Self::\w+\)',
                section(
                    (REPO / "apps/codekarl/tests/cli_spec/support.rs").read_text(),
                    "pub(crate) const ALL",
                ),
            ),
        }
        self.assertEqual({key: tuple(value) for key, value in declared.items()}, SPLIT_RUNNERS)
        used: dict[tuple[str, str], list[str]] = {key: [] for key in SPLIT_RUNNERS}
        for step in check.STEPS:
            for unit in group_units(step, TARGETS):
                if (
                    unit[:1] + unit[2:3] in [(p, n) for (p, n) in SPLIT_RUNNERS]
                    and unit[3] == ALL_FEATURES
                ):
                    used[(unit[0], unit[2])].append(unit[4])
        for key, sets in SPLIT_RUNNERS.items():
            self.assertEqual(sorted(used[key]), sorted(sets), f"{key}: each set runs once")

    def test_07_the_default_variant_of_the_real_window_target_is_empty(self) -> None:
        text = (REPO / "apps/codekarl/tests/windowed.rs").read_text()
        self.assertIn('#![cfg(all(feature = "metal", target_os = "macos"))]', text)


class Catalog(unittest.TestCase):
    """The catalog's own rules."""

    def test_01_the_real_catalog_is_valid(self) -> None:
        self.assertEqual(check.catalog_problems(check.STEPS), [])
        check.verify_catalog()

    def test_02_every_tracked_path_is_claimed_and_focus_groups_are_selected_only_by_their_own_paths(
        self,
    ) -> None:
        listing = subprocess.run(
            ["pijul", "list"], cwd=REPO, check=True, capture_output=True, text=True
        )
        paths = [name for name in listing.stdout.splitlines() if (REPO / name).is_file()]
        self.assertGreater(len(paths), 100)
        focus = {step.name for step in check.STEPS if step.needs != "plain"}
        native_paths = (
            "crates/gpu-vulkan/",
            "crates/window-glfw/",
            "crates/window-cocoa/",
            "crates/gpu-metal/",
            *check.APP_NATIVE_WINDOW_FILES,
            "scripts/ui/",
            "assets/ui/",
            "apps/codekarl/src/ui_link.rs",
            "apps/codekarl/src/ui_link/",
            "apps/codekarl/src/window_api.rs",
            *check.VULKAN_APP_FILES,
            *check.APP_METAL_GPU_FILES,
            "crates/render-2d/",
            "specs/bootstrap.json",
        )
        for path in paths:
            chosen = check.plan(check.STEPS, [path])
            self.assertFalse(
                [choice for choice in chosen.choices if "claimed by no group" in choice.why],
                f"{path} is claimed by no group: it would fail wide",
            )
            taking_focus = [
                choice.step.name
                for choice in chosen.choices
                if choice.selected and choice.step.name in focus
            ]
            if taking_focus:
                self.assertTrue(path.startswith(native_paths), f"{path} selects {taking_focus}")

    def test_03_shared_and_other_backend_paths_never_select_a_focus_group(self) -> None:
        for path in (
            "crates/window/src/main_loop.rs",
            "crates/log/src/lib.rs",
            "crates/lua/src/lib.rs",
            "crates/runtime/src/lib.rs",
            "apps/codekarl/src/main.rs",
            "apps/codekarl/tests/modes.rs",
            "config/codekarl.toml",
            "Cargo.toml",
            "Cargo.lock",
            "tools/check.py",
            "tests/test_check.py",
            "AGENTS.md",
            "docs/tooling.md",
        ):
            chosen = [c.step for c in check.plan(check.STEPS, [path]).choices if c.selected]
            self.assertEqual([s.name for s in chosen if s.needs != "plain"], [], path)

    def test_04_a_new_crate_is_unclaimed_until_a_group_registers_it(self) -> None:
        # (A crate of the future: `crates/gpu-vulkan/` itself is registered since CK-79.)
        chosen = check.plan(check.STEPS, ["crates/gpu-future/src/lib.rs"])
        affected = [c for c in chosen.choices if c.step.category == "affected"]
        self.assertTrue(
            all(
                c.selected and "claimed by no group" in c.why
                for c in affected
                if c.step.name != "app.ui-witness"
            )
        )
        witness = next(c for c in affected if c.step.name == "app.ui-witness")
        self.assertFalse(witness.selected)
        self.assertEqual(witness.why, "covered by app.native-window")
        future = check.Step(
            "future.window",
            check.FAST,
            list,
            description="The future crate's window tests.",
            paths=("crates/gpu-future/",),
            needs="window",
        )
        catalog = [*check.STEPS, future]
        self.assertEqual(check.catalog_problems(catalog), [])
        selected = [
            c.step.name
            for c in check.plan(catalog, ["crates/gpu-future/src/lib.rs"]).choices
            if c.selected
        ]
        floor = [s.name for s in check.STEPS if s.category == "floor"]
        self.assertEqual(selected, [*floor, "future.window"])
        self.assertNotIn("native.window", selected)
        self.assertNotIn("metal.gpu", selected)

    def test_05_invalid_catalogs_are_refused_naming_the_group(self) -> None:
        def step(name: str = "g.one", **fields: object) -> check.Step:
            base: dict[str, object] = {
                "description": "A group.",
                "category": "affected",
                "paths": ("a/",),
            }
            base.update(fields)
            return check.Step(name, check.FAST, list, **base)  # type: ignore[arg-type]

        cases = {
            "id": [step("Bad_Id")],
            "twice": [step(), step()],
            "description": [step(description=" ")],
            "category": [step(category="local-only")],
            "needs": [step(needs="focus")],
            "paths": [step(paths=())],
            "pattern": [step(paths=("a/*",))],
        }
        for label, catalog in cases.items():
            with self.subTest(label):
                problems = check.catalog_problems(catalog)
                self.assertTrue(problems, label)
                self.assertTrue(any("g.one" in p or "Bad_Id" in p for p in problems), problems)
        self.assertEqual(check.catalog_problems([step(category="floor", paths=())]), [])
        self.assertEqual(check.catalog_problems([step(category="optional", paths=())]), [])

    def test_06_patterns_follow_the_moskophoros_rules(self) -> None:
        for bad in (
            "",
            " a/",
            "a/ ",
            "/a",
            "a\\b",
            "a*",
            "a?",
            "a[b]",
            "a//b",
            "./a",
            "a/./b",
            "a/../b",
            "../a",
            ".",
        ):
            self.assertIsNotNone(check.pattern_problem(bad), repr(bad))
        for good in ("a", "a/", "a/b.rs", "a/b/", ".cargo/", "Cargo.toml"):
            self.assertIsNone(check.pattern_problem(good), repr(good))
        self.assertIsNotNone(check.pattern_problem(3))
        # A directory pattern claims everything beneath it and not look-alikes; a file pattern one file.
        self.assertTrue(check.claims("src/", "src/a.py"))
        self.assertTrue(check.claims("src/", "src/x/y/z.py"))
        self.assertFalse(check.claims("src/", "srcs/a.py"))
        self.assertFalse(check.claims("src/", "lib/src/a.py"))
        self.assertFalse(check.claims("src/", "src"))
        self.assertTrue(check.claims("pyproject.toml", "pyproject.toml"))
        self.assertFalse(check.claims("pyproject.toml", "pyproject.toml.bak"))
        self.assertFalse(check.claims("pyproject.toml", "sub/pyproject.toml"))
        self.assertFalse(check.claims("src", "src/a.py"))


class Planner(unittest.TestCase):
    """Category selection, patterns and the explanation of every group, on a fixture catalog."""

    def chosen(
        self, paths: Sequence[str] | None, requested: Sequence[str] = (), failure: str | None = None
    ) -> dict[str, tuple[bool, str]]:
        built = check.plan(fixture_catalog(), paths, requested, failure)
        return {choice.step.name: (choice.selected, choice.why) for choice in built.choices}

    def test_01_floor_always_runs_and_affected_groups_follow_their_paths(self) -> None:
        result = self.chosen(["core/a.rs"])
        self.assertEqual(
            {n: s for n, (s, _) in result.items()},
            {"lint": True, "core": True, "native": False, "slow": False, "last": True},
        )
        self.assertIn("core/a.rs matches core/", result["core"][1])
        self.assertEqual(result["lint"][1], "floor: always runs")
        self.assertIn("no changed path matches", result["native"][1])
        self.assertIn("optional", result["slow"][1])

    def test_02_every_group_gets_a_reason_in_the_printed_plan(self) -> None:
        built = check.plan(fixture_catalog(), ["core/native.rs"])
        lines = built.lines()
        self.assertEqual(len(lines), 5)
        for choice, line in zip(built.choices, lines, strict=True):
            self.assertIn(choice.step.name, line)
            self.assertIn(choice.why, line)
            self.assertIn("run " if choice.selected else "skip", line)
        self.assertEqual([s.name for s in built.steps()], ["lint", "core", "native", "last"])

    def test_03_an_empty_change_set_runs_the_floor_only(self) -> None:
        result = self.chosen([])
        self.assertEqual([n for n, (s, _) in result.items() if s], ["lint", "last"])

    def test_04_an_unclaimed_path_selects_every_affected_group_and_says_which(self) -> None:
        result = self.chosen(["core/a.rs", "mystery/new.txt", "other.txt"])
        self.assertEqual(
            [n for n, (s, _) in result.items() if s], ["lint", "core", "native", "last"]
        )
        self.assertIn("mystery/new.txt", result["native"][1])
        self.assertIn("claimed by no group", result["native"][1])
        self.assertFalse(result["slow"][0], "an optional group is never selected by fail-wide")

    def test_05_a_failure_to_compute_the_change_set_fails_wide_too(self) -> None:
        result = self.chosen(None, failure="no accepted pointer")
        self.assertEqual(
            [n for n, (s, _) in result.items() if s], ["lint", "core", "native", "last"]
        )
        self.assertIn("no accepted pointer", result["core"][1])
        self.assertIn("could not be computed", result["core"][1])

    def test_06_named_groups_run_and_an_optional_one_only_when_named(self) -> None:
        result = self.chosen(["core/a.rs"], ["native", "slow"])
        self.assertEqual(result["native"], (True, "requested by name"))
        self.assertEqual(result["slow"], (True, "requested by name"))
        only = self.chosen(None, ["core"])
        self.assertEqual([n for n, (s, _) in only.items() if s], ["lint", "core", "last"])
        self.assertIn("no change set was asked for", only["native"][1])

    def test_07_an_unknown_group_name_is_an_error_listing_the_groups(self) -> None:
        with self.assertRaises(ValueError) as caught:
            check.plan(fixture_catalog(), [], ["nope"])
        self.assertIn("nope", str(caught.exception))
        self.assertIn("native", str(caught.exception))

    def test_08_more_than_one_matching_path_is_counted_and_many_unclaimed_paths_are_abbreviated(
        self,
    ) -> None:
        result = self.chosen(["core/a.rs", "core/b.rs", "Cargo.toml"])
        self.assertIn("(and 2 more)", result["core"][1])
        many = self.chosen([f"z/{n}.txt" for n in range(5)])
        self.assertIn("and 2 more", many["core"][1])

    def test_09_the_real_plan_for_a_window_crate_change_selects_the_neutral_groups_only(
        self,
    ) -> None:
        names = {
            c.step.name: c.selected
            for c in check.plan(check.STEPS, ["crates/window/src/lib.rs"]).choices
        }
        self.assertTrue(names["rust.core"])
        self.assertFalse(names["rust.app"] or names["rust.app-default"])
        self.assertFalse(names["native.window"] or names["metal.gpu"])
        self.assertFalse(names["chat-ci"])
        names = {
            c.step.name: c.selected
            for c in check.plan(check.STEPS, ["crates/gpu-metal/src/presenter.rs"]).choices
        }
        self.assertTrue(names["metal.gpu"])
        self.assertFalse(names["native.window"])
        names = {
            c.step.name: c.selected
            for c in check.plan(check.STEPS, ["crates/gpu-metal/src/lib.rs"]).choices
        }
        self.assertTrue(names["metal.gpu"])
        self.assertFalse(names["native.window"])
        self.assertFalse(names["rust.core"] or names["rust.app"])
        names = {
            c.step.name: c.selected
            for c in check.plan(check.STEPS, ["apps/codekarl/src/native.rs"]).choices
        }
        self.assertFalse(names["rust.app"] or names["rust.app-default"])
        self.assertFalse(names["native.window"] or names["metal.gpu"])
        self.assertTrue(names["app.native-window"] or names["app.metal-gpu"])

    def test_10_game_groups_never_run_by_path_or_fail_wide_and_explain_why(self) -> None:
        game = ("rust.app", "rust.app-default", "economy.core")
        for path in (
            "apps/codekarl/src/lib.rs",
            "crates/economy/src/lib.rs",
            "assets/game/economy.toml",
            "unknown/unclaimed.txt",
        ):
            plan = check.plan(check.STEPS, [path])
            by_name = {choice.step.name: choice for choice in plan.choices}
            for name in game:
                self.assertFalse(by_name[name].selected, (path, name))
                self.assertIn("full", by_name[name].why)
        failed = {c.step.name: c for c in check.plan(check.STEPS, None, failure="boom").choices}
        for name in game:
            self.assertFalse(failed[name].selected, name)
        self.assertTrue(failed["rust.core"].selected)
        self.assertTrue(set(game) <= set(check.select("full")))
        named = {c.step.name for c in check.plan(check.STEPS, None, game).choices if c.selected}
        self.assertTrue(set(game) <= named)

    def test_11_gate_python_groups_are_selected_only_by_gate_tools_and_their_own_modules(
        self,
    ) -> None:
        gate = ("unittest-batch", "unittest-check", "unittest-bootstrap", "unittest-lease")
        for path in (
            "tools/check.py",
            "tools/ck",
            "tools/gate/batch.py",
            "tools/bootstrap",
            "tools/environment.py",
            "tools/launcher.py",
            "tools/pipeline.py",
            "tests/test_batch.py",
            "tests/test_check.py",
            "tests/test_bootstrap.py",
            "tests/test_lease.py",
        ):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertTrue(set(gate) <= chosen, (path, sorted(chosen)))
        for path in (
            "tests/test_map_drainage.py",
            "tests/test_check_catalog.py",
            "tests/batch_fix.py",
            "tests/catalog_guards_core.py",
            "docs/vision.md",
            ".rgignore",
        ):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertFalse(set(gate) & chosen, (path, sorted(chosen)))

    def test_12_metal_gpu_and_window_groups_are_selected_only_by_graphics_crates_and_shaders(
        self,
    ) -> None:
        metal = {
            "metal.gpu",
            "metal.window-core",
            "metal.window-scene",
            "metal.window-compat",
            "metal.window-instanced",
            "render2d.metal-window",
        }
        for path in ("crates/gpu-metal/shaders/quad.metal", "crates/gpu-metal/src/lib.rs"):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertTrue((metal - {"render2d.metal-window"}) <= chosen, path)
        self.assertIn(
            "render2d.metal-window",
            {
                c.step.name
                for c in check.plan(check.STEPS, ["crates/render-2d/src/lib.rs"]).choices
                if c.selected
            },
        )
        for path in (
            "crates/economy/src/lib.rs",
            "apps/codekarl/src/lib.rs",
            "crates/window/src/lib.rs",
            "crates/gpu-vulkan/src/lib.rs",
            "crates/window-glfw/src/lib.rs",
            "tools/check.py",
        ):
            chosen = {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}
            self.assertFalse(metal & chosen, (path, sorted(chosen)))


class TravelScaleGroup(unittest.TestCase):
    def test_exhaustive_travel_is_owner_only_named_never_planned_or_in_a_level(self) -> None:
        group = next(step for step in check.STEPS if step.name == "travel.scale")
        # CK-513: no level runs it; it runs only when the owner asks for it, by name.
        self.assertEqual((group.category, group.needs, group.levels), ("optional", "plain", ()))
        self.assertNotIn("travel.scale", check.select("full"))
        self.assertNotIn("travel.scale", check.select("fast"))
        ordinary = check.plan(check.STEPS, ["apps/codekarl/src/game/travel.rs"])
        choice = next(choice for choice in ordinary.choices if choice.step.name == "travel.scale")
        self.assertFalse(choice.selected)
        named = check.plan(check.STEPS, None, ["travel.scale"])
        self.assertTrue(
            next(choice for choice in named.choices if choice.step.name == "travel.scale").selected
        )
        command = group.commands()[0]
        self.assertIn("--ignored", command)
        self.assertIn("travel_scale", command)


class Command(unittest.TestCase):
    """The command line: which options make a planned check, and what they refuse."""

    def run_main(
        self, arguments: Sequence[str], env: dict[str, str] | None = None
    ) -> tuple[int, str, list[tuple[str, list[str] | None]]]:
        started: list[tuple[str, list[str] | None]] = []

        def execute(
            root: Path, hub: Path, level: str, steps: Sequence[check.Step] | None = None
        ) -> int:
            started.append((level, None if steps is None else [s.name for s in steps]))
            return 0

        errors = StringIO()
        with (
            mock.patch.object(sys, "argv", ["check.py", *arguments]),
            mock.patch.object(check, "enroll", return_value=True),
            mock.patch.object(check, "configure", return_value=REPO),
            mock.patch.object(check, "signing"),
            mock.patch.object(check, "execute", side_effect=execute),
            mock.patch.object(check, "changed_paths", return_value=["crates/window/src/lib.rs"]),
            mock.patch.dict(os.environ, env or {}),
            mock.patch("sys.stderr", errors),
            mock.patch("builtins.print") as printed,
        ):
            # Batch validation runs this suite with the CI lock descriptor exported, and a planned check
            # refuses that environment: a test gets it only when it sets it on purpose.
            if "CK_CI_LOCK_FD" not in (env or {}):
                os.environ.pop("CK_CI_LOCK_FD", None)
            try:
                code = check.main()
            except SystemExit as error:
                code = int(error.code) if isinstance(error.code, int) else 1
        self.shown = "\n".join(str(call.args[0]) for call in printed.call_args_list if call.args)
        return code, errors.getvalue(), started

    def test_01_the_plain_levels_are_unchanged(self) -> None:
        self.assertEqual(self.run_main([])[2], [("full", None)])
        self.assertEqual(self.run_main(["--fast"])[2], [("fast", None)])
        self.assertEqual(self.run_main(["--quick"])[2], [("quick", None)])

    def test_02_changed_runs_a_planned_recipe_of_the_selected_groups(self) -> None:
        code, _, started = self.run_main(["--changed"])
        self.assertEqual(code, 0)
        ((level, names),) = started
        self.assertEqual(level, "planned")
        assert names is not None
        self.assertIn("rust.core", names)
        self.assertNotIn("native.window", names)
        self.assertNotIn("metal.gpu", names)
        self.assertEqual(
            names[:7], ["doctor", "fmt", "ruff", "shellcheck", "file-sizes", "clippy", "doc"]
        )

    def test_03_group_names_a_group_and_runs_no_native_group_unless_named(self) -> None:
        _, _, started = self.run_main(["--group", "rust.core"])
        ((level, names),) = started
        self.assertEqual(level, "planned")
        assert names is not None
        self.assertIn("rust.core", names)
        self.assertNotIn("rust.app", names)
        self.assertNotIn("native.window", names)
        _, _, started = self.run_main(
            ["--changed", "--group", "native.window", "--group", "metal.gpu"]
        )
        assert started[0][1] is not None
        self.assertIn("native.window", started[0][1])
        self.assertIn("metal.gpu", started[0][1])

    def test_04_plan_prints_and_runs_nothing(self) -> None:
        code, _, started = self.run_main(["--changed", "--plan"])
        self.assertEqual((code, started), (0, []))

    def test_04b_plan_prints_an_owner_only_group_as_selected_when_named_and_runs_nothing(
        self,
    ) -> None:
        """CK-513: naming `methods.year` or `travel.scale` selects it; no level does."""
        for name in ("methods.year", "travel.scale"):
            code, _, started = self.run_main(["--plan", "--group", name])
            self.assertEqual((code, started), (0, []), name)
            self.assertRegex(self.shown, rf"plan: run\s+{re.escape(name)} ")
            other = "travel.scale" if name == "methods.year" else "methods.year"
            self.assertRegex(self.shown, rf"plan: skip {re.escape(other)} ")

    def test_05_refusals(self) -> None:
        for arguments, message in (
            (["--plan"], "--plan needs"),
            (["--changed", "--quick"], "do not mix"),
            (["--group", "rust.core", "--fast"], "do not mix"),
            (["--group", "no.such.group"], "unknown group"),
        ):
            with self.subTest(arguments):
                code, errors, started = self.run_main(arguments)
                self.assertEqual(code, 2)
                self.assertIn(message, errors)
                self.assertEqual(started, [])

    def test_06_a_planned_check_is_never_batch_evidence_and_refuses_the_batch_environment(
        self,
    ) -> None:
        code, errors, started = self.run_main(["--changed"], {"CK_CI_LOCK_FD": "9"})
        self.assertEqual(code, 2)
        self.assertIn("planned check under the CI lock", errors)
        self.assertEqual(started, [])
        # The full level still honours the batch environment (execute decides).
        self.assertEqual(self.run_main([], {"CK_CI_LOCK_FD": "9"})[2], [("full", None)])

    def test_07_a_planned_run_names_itself_and_never_uses_the_full_label(self) -> None:
        printed: list[str] = []
        with (
            mock.patch(
                "builtins.print", side_effect=lambda *a, **k: printed.append(" ".join(map(str, a)))
            ),
            mock.patch.object(
                check, "acquire_slot", return_value=(0, os.open(os.devnull, os.O_RDONLY))
            ),
            mock.patch.object(check, "checks"),
            mock.patch.dict(os.environ),
        ):
            os.environ.pop("CK_CI_LOCK_FD", None)
            fmt = next(step for step in check.STEPS if step.name == "fmt")
            code = check.execute(REPO, REPO, "planned", steps=[fmt])
        self.assertEqual(code, 0)
        self.assertTrue(any(line.startswith("check: recipe planned;") for line in printed), printed)
        self.assertFalse(any("recipe full" in line for line in printed))
        self.assertTrue(
            any(line.startswith("check planned:") and line.endswith("PASS") for line in printed),
            printed,
        )

    def test_08_a_planned_run_requires_full_spec_for_the_groups_that_set_it(self) -> None:
        state = check.State(REPO, REPO, "planned", batch=False, target=REPO / "target")
        by_name = {step.name: step for step in check.STEPS}
        with mock.patch.dict(os.environ):
            os.environ.pop("CK_REQUIRE_FULL_SPEC", None)
            for name in ("metal.gpu", "native.window"):
                self.assertEqual(
                    state.environment(by_name[name]).get("CK_REQUIRE_FULL_SPEC"), "1", name
                )
            self.assertNotIn("CK_REQUIRE_FULL_SPEC", state.environment(by_name["rust.app-default"]))


class BatchEnvironment(unittest.TestCase):
    """The command tests do not depend on the caller's environment: batch validation exports
    `CK_CI_LOCK_FD` (and the other batch variables) to the process that runs the suite."""

    def test_01_the_command_tests_pass_with_the_batch_variables_exported(self) -> None:
        env = {
            **os.environ,
            "CK_CI_LOCK_FD": "9",
            "CK_REQUIRE_FULL_SPEC": "1",
            "CK_CHAT_INPUTS": "/nonexistent/chat-inputs.json",
        }
        result = subprocess.run(
            [sys.executable, "-m", "unittest", "-b", "test_check_catalog.Command"],
            cwd=Path(__file__).resolve().parent,
            env=env,
            check=False,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("OK", result.stderr)

    def test_02_the_helper_clears_the_lock_variable_unless_a_test_sets_it_and_restores_it(
        self,
    ) -> None:
        with mock.patch.dict(os.environ, {"CK_CI_LOCK_FD": "9"}):
            code, _, started = Command("test_01_the_plain_levels_are_unchanged").run_main(
                ["--changed"]
            )
            self.assertEqual((code, [level for level, _ in started]), (0, ["planned"]))
            refused, errors, none = Command("test_01_the_plain_levels_are_unchanged").run_main(
                ["--changed"], {"CK_CI_LOCK_FD": "9"}
            )
            self.assertEqual((refused, none), (2, []))
            self.assertIn("planned check under the CI lock", errors)
            self.assertEqual(os.environ["CK_CI_LOCK_FD"], "9", "the caller's value is restored")


class UnittestGroupDescriptions(unittest.TestCase):
    def test_map_group_keeps_its_description_without_replacing_existing_descriptions(self) -> None:
        steps = {step.name: step for step in check.STEPS}
        self.assertIn("standard-library production drainage", steps["unittest-map"].description)
        expected = {
            "unittest-batch": "batch gate, the gate criteria, hashing and the lock holders",
            "unittest-catalog": "check catalog: group ownership",
            "unittest-check": "check runner, its lint policy",
            "unittest-lints": "workspace lint configuration",
            "unittest-bootstrap": "bootstrap, the pipeline",
            "unittest-lease": "checkout lease, gc",
        }
        for name, phrase in expected.items():
            with self.subTest(group=name):
                self.assertIn(phrase, steps[name].description)


if __name__ == "__main__":
    unittest.main()


class NetworkGroupSelection(unittest.TestCase):
    def test_shared_network_fixture_leaves_application_groups_for_full_runs(self) -> None:
        choices = {
            choice.step.name: choice
            for choice in check.plan(
                check.STEPS, ["crates/map/tests/network/scenarios/fixture/roads.toml"]
            ).choices
        }
        self.assertFalse(choices["rust.app"].selected)
        self.assertFalse(choices["rust.app-default"].selected)
        self.assertTrue(choices["unittest-network"].selected)

    def test_network_inputs_and_scenario_only_select_network_test(self) -> None:
        paths = (
            "assets/map/ireland/network.py",
            "assets/map/ireland/terrain.png",
            "assets/scenarios/ireland-768/locations.toml",
            "assets/scenarios/ireland-768/network.toml",
            "assets/scenarios/ireland-768/network-seed.json",
            "assets/scenarios/ireland-768/courses-approved.json",
            "assets/scenarios/ireland-768/roads.toml",
            "crates/map/tests/network/scenarios/fixture/roads.toml",
            "tests/map_network_fix.py",
            "tests/test_map_network.py",
            "tests/test_map_network_storage.py",
            "tests/test_map_network_commands.py",
            "tests/test_map_network_ireland.py",
            "tests/test_map_network_crossings.py",
            "tests/test_map_network_water.py",
            "tests/test_map_network_ireland_water.py",
            "tests/test_map_network_rust_water.py",
        )
        for path in paths:
            with self.subTest(path=path):
                choices = {
                    choice.step.name: choice for choice in check.plan(check.STEPS, [path]).choices
                }
                self.assertTrue(choices["unittest-network"].selected)
                self.assertIn(path, choices["unittest-network"].why)
