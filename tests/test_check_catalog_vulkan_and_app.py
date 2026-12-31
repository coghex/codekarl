"""Check-catalog tests for application library/render groups and Vulkan groups."""

import sys
import unittest
from pathlib import Path

from catalog_fix import (
    ALL_FEATURES,
    APP_SOURCES,
    REPO,
    TARGETS,
    full_units,
    group_units,
    need_of,
)
from catalog_guards_app import GUARDS

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class ApplicationLibrary(unittest.TestCase):
    """CK-131: the application is a library and a thin `main`, and its windowed tests run in process behind a test-only
    keyboard filter that a build script compiles for them."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_windowed_tests_and_their_filter_select_the_window_group_and_no_other_window_group(
        self,
    ) -> None:
        for path in (
            "apps/codekarl/tests/windowed.rs",
            "apps/codekarl/build.rs",
            "apps/codekarl/tests/native/testing.m",
        ):
            chosen = self.selected(path)
            self.assertIn("app.native-window", chosen, path)
            for other in ("glfw.window", "vulkan.window", "vulkan.gpu"):
                self.assertNotIn(other, chosen, f"{path}: {other}")
        # CK-159: the build script and the native support are also the `glfw-vulkan` tests' (they run behind the same filter). CK-238:
        # `vulkan.app` is optional, so no change selects it, these included.
        self.assertNotIn("vulkan.app", self.selected("apps/codekarl/tests/windowed.rs"))
        for path in ("apps/codekarl/build.rs", "apps/codekarl/tests/native/testing.m"):
            self.assertNotIn("vulkan.app", self.selected(path), path)

    def test_02_the_libraries_unit_tests_and_doctests_and_the_thin_binary_belong_to_rust_app(
        self,
    ) -> None:
        step = next(step for step in check.STEPS if step.name == "rust.app")
        units = group_units(step, TARGETS)
        for kind in ("lib", "doc", "bin"):
            self.assertIn(("codekarl", kind, "codekarl", ALL_FEATURES, "*"), units, kind)
        self.assertNotIn("windowed", {unit[2] for unit in units})

    def test_03_the_windowed_target_is_a_supervisor_and_worker_executable_that_needs_the_metal_feature(
        self,
    ) -> None:
        manifest = (REPO / "apps/codekarl/Cargo.toml").read_text()
        windowed = manifest[manifest.index('name = "windowed"') :]
        self.assertIn("harness = false", windowed.split("[", 1)[0])
        self.assertIn('required-features = ["metal"]', windowed.split("[[", 1)[0])


class Render2dVulkanSink(unittest.TestCase):
    """CK-98: the Vulkan sink side of `ck-render-2d` is covered by the plain core group and never by a Metal or
    native-window group."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_vulkan_module_its_tests_the_manifest_and_the_lockfile_select_the_core_group_only(
        self,
    ) -> None:
        for path in (
            "crates/render-2d/src/vulkan.rs",
            "crates/render-2d/src/vulkan/convert.rs",  # a directory, if the module ever needs one
            "crates/render-2d/src/tests/vulkan_sink.rs",
            "crates/render-2d/src/tests/vulkan_refusal.rs",
            "crates/render-2d/Cargo.toml",
        ):
            chosen = self.selected(path)
            self.assertIn("render2d.core", chosen, path)
            for forbidden in ("metal.gpu", "native.window"):
                self.assertNotIn(forbidden, chosen, f"{path}: {forbidden}")

    def test_02_a_change_to_the_vulkan_gpu_crate_reruns_the_conversion_tests_and_no_metal_or_native_group(
        self,
    ) -> None:
        for path in ("crates/gpu-vulkan/src/lib.rs", "crates/gpu-vulkan/src/quad.rs"):
            chosen = self.selected(path)
            self.assertNotIn("render2d.core", chosen, path)
            # CK-238: the Vulkan GPU group is optional; the crate's windowless guard is what a change selects.
            self.assertIn("vulkan.isolation", chosen, path)
            self.assertNotIn("vulkan.gpu", chosen, path)
            for forbidden in ("metal.gpu", "native.window"):
                self.assertNotIn(forbidden, chosen, f"{path}: {forbidden}")

    def test_03_the_renderer_window_group_is_owned_by_the_renderer_crate(self) -> None:
        step = next(step for step in check.STEPS if step.name == "render2d.metal-window")
        self.assertEqual(step.paths, ("crates/render-2d/",))
        self.assertIn("metal_window", {unit[2] for unit in group_units(step, TARGETS)})
        for path in ("crates/gpu-vulkan/src/lib.rs", "crates/window-cocoa/src/lib.rs"):
            self.assertNotIn("render2d.metal-window", self.selected(path), path)

    def test_04_the_core_groups_description_names_the_vulkan_sink_conversion(self) -> None:
        core = next(step for step in check.STEPS if step.name == "render2d.core")
        self.assertIn("Vulkan sink", core.description)


class AppRenderGroup(unittest.TestCase):
    """CK-93: the application's render API, its demonstration files and its source guard, in the real catalog."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_demonstration_files_select_the_plain_app_groups_and_never_a_window_group(
        self,
    ) -> None:
        for path in (
            "config/demo-quad.toml",
            "scripts/ui/demo_quad.lua",
            "assets/demo-quad.png",
            "assets/generate_demo_quad.py",
            # CK-126: the live-scene demonstration (the owner's hand-run command: config/demo-scene.toml)
            "config/demo-scene.toml",
            "scripts/ui/demo_scene.lua",
            "assets/demo-scene/tile-01-stripes-h.png",
            "assets/generate_demo_scene.py",
        ):
            chosen = self.selected(path)
            self.assertIn("clippy", chosen, path)
            self.assertFalse(
                {"rust.app", "rust.app-default"} & chosen,
                path,
            )
            for other in (
                "native.window",
                "metal.gpu",
                "vulkan.window",
                "vulkan.app",
                "glfw.window",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_the_new_test_targets_run_in_rust_app_and_need_nothing(self) -> None:
        step = next(step for step in check.STEPS if step.name == "rust.app")
        units = group_units(step, TARGETS)
        targets = {(kind, name) for _, kind, name, _, _ in units if kind == "test"}
        self.assertLessEqual({("test", "render"), ("test", "source_guard")}, targets)
        for unit in units:
            if unit[2] in {"render", "source_guard"}:
                self.assertEqual(need_of(unit), "plain", unit)

    def test_03_the_source_guard_and_the_render_tests_are_registered_as_guards(self) -> None:
        registered = {guard.file: guard for guard in GUARDS}
        guard = registered["apps/codekarl/tests/source_guard.rs"]
        self.assertEqual(guard.group, "rust.app")
        self.assertEqual(set(guard.reads), set(APP_SOURCES))
        for path in ("apps/codekarl/src/render_api.rs", "apps/codekarl/tests/source_guard.rs"):
            chosen = self.selected(path)
            self.assertIn("unittest-catalog", chosen, path)
            self.assertNotIn("rust.app", chosen, path)
        render = registered["apps/codekarl/tests/render.rs"]
        self.assertEqual(render.group, "rust.app")
        for read in render.reads:
            self.assertIn("clippy", self.selected(read), read)
            self.assertNotIn("rust.app", self.selected(read), read)
        # The real-window case reads the demonstration's image; replacing it opens no window by itself.
        windowed = registered["apps/codekarl/tests/windowed.rs"]
        self.assertIn("assets/", windowed.reads)
        self.assertIn("assets/", dict(windowed.unselected))
        self.assertNotIn("native.window", self.selected("assets/demo-quad.png"))
        self.assertIn("app.native-window", self.selected("apps/codekarl/tests/windowed.rs"))

    def test_04_application_code_and_inputs_select_its_own_gpu_and_window_groups(self) -> None:
        for path in (
            "apps/codekarl/src/native.rs",
            "apps/codekarl/src/windowed.rs",
            "apps/codekarl/Cargo.toml",
            "apps/codekarl/build.rs",
        ):
            chosen = self.selected(path)
            self.assertIn("app.native-window", chosen, path)
            self.assertIn("app.metal-gpu", chosen, path)
        self.assertIn("app.metal-gpu", self.selected("specs/bootstrap.json"))
        self.assertNotIn("app.native-window", self.selected("specs/bootstrap.json"))


class VulkanGroups(unittest.TestCase):
    """CK-79: the Vulkan presenter's groups, in the real catalog."""

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_00_the_quad_shaders_and_their_tests_select_the_vulkan_groups_and_the_doctor_only(
        self,
    ) -> None:
        """CK-95: `glslc` compiles the shaders in `build.rs`, so a shader selects the graphics doctor and the
        groups that build the crate; none of it selects a Metal or native-window group."""
        for path in (
            "crates/gpu-vulkan/shaders/quad.vert",
            "crates/gpu-vulkan/shaders/quad.frag",
            "crates/gpu-vulkan/src/draw.rs",
            "crates/gpu-vulkan/src/quad.rs",
            "crates/gpu-vulkan/src/readback_quad.rs",
            "crates/gpu-vulkan/tests/gpu_quad/mod.rs",
        ):
            chosen = self.selected(path)
            # CK-238: `vulkan.gpu` is optional (runs only when named); the crate's windowless guard is what a change selects.
            self.assertIn("vulkan.isolation", chosen, path)
            self.assertNotIn("vulkan.gpu", chosen, path)
            self.assertNotIn("doctor.graphics", chosen)
            self.assertNotIn("unittest-lints", chosen)
            for other in ("native.window", "metal.gpu", "metal.isolation", "glfw.window"):
                self.assertNotIn(other, chosen, f"{path}: {other}")
        # The new test module is part of the `gpu` target, which `vulkan.gpu` runs.
        step = next(step for step in check.STEPS if step.name == "vulkan.gpu")
        self.assertIn(
            ("ck-gpu-vulkan", "test", "gpu"),
            {(package, kind, name) for package, kind, name, _, _ in group_units(step, TARGETS)},
        )

    def test_01_the_crates_paths_select_only_its_guard_and_never_the_native_ones(self) -> None:
        for path in ("crates/gpu-vulkan/src/render.rs", "crates/gpu-vulkan/tests/window.rs"):
            chosen = self.selected(path)
            # CK-238: the GPU and window groups are optional (run only when named).
            self.assertIn("vulkan.isolation", chosen, path)
            self.assertFalse({"vulkan.gpu", "vulkan.window"} & chosen, path)
            self.assertNotIn("doctor.graphics", chosen)
            self.assertNotIn("unittest-lints", chosen)
            for other in (
                "native.window",
                "metal.gpu",
                "glfw.window",
                "glfw.core",
                "rust.core",
                "rust.app",
                "rust.app-default",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_02_the_vulkan_groups_are_selected_only_by_the_crates_own_paths(self) -> None:
        for path in (
            "crates/window/src/main_loop.rs",
            "crates/window-glfw/src/backend.rs",
            "crates/window-glfw/tests/window_glfw.rs",
            "crates/window-cocoa/src/backend.rs",
            "crates/gpu-metal/src/lib.rs",
            "apps/codekarl/src/main.rs",
            "Cargo.lock",
            "Cargo.toml",
            "tools/check.py",
            "tools/bootstrap",
        ):
            chosen = self.selected(path)
            self.assertNotIn("vulkan.window", chosen, path)
            self.assertNotIn("vulkan.gpu", chosen, path)

    def test_03_the_groups_are_classified_by_what_they_run(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        self.assertEqual(by_name["vulkan.gpu"].needs, "gpu")
        self.assertEqual(by_name["vulkan.window"].needs, "window")
        units = group_units(by_name["vulkan.window"], TARGETS)
        self.assertEqual({(unit[0], unit[2]) for unit in units}, {("ck-gpu-vulkan", "window")})
        gpu_units = group_units(by_name["vulkan.gpu"], TARGETS)
        self.assertEqual({unit[2] for unit in gpu_units}, {"ck_gpu_vulkan", "gpu"})
        # CK-84: the static guard is its own plain group.
        static_units = group_units(by_name["vulkan.isolation"], TARGETS)
        self.assertEqual({unit[2] for unit in static_units}, {"hook_isolation"})
        self.assertEqual(by_name["vulkan.isolation"].needs, "plain")
        # Every unit of the crate is run by exactly one of the three groups.
        crate = {unit for unit in full_units(TARGETS) if unit[0] == "ck-gpu-vulkan"}
        self.assertEqual(crate, units | gpu_units | static_units)


class VulkanOptionalGroups(unittest.TestCase):
    """CK-238 (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so its GPU and window
    groups are optional: no change, fail-wide plan or level selects them, and naming one still runs it."""

    NAMES = ("glfw.window", "vulkan.gpu", "vulkan.window", "render2d.vulkan-window", "vulkan.app")
    REASON = "optional: runs only when requested by name"

    def choices(
        self, changed: list[str] | None, requested: list[str] | None = None
    ) -> dict[str, check.Choice]:
        plan = check.plan(check.STEPS, changed, requested or [])
        return {choice.step.name: choice for choice in plan.choices}

    def test_01_a_change_under_the_vulkan_crates_or_the_app_manifest_selects_none_of_the_five(
        self,
    ) -> None:
        for path in (
            "crates/gpu-vulkan/src/render.rs",
            "crates/gpu-vulkan/shaders/map.frag",
            "crates/gpu-vulkan/tests/window.rs",
            "crates/window-glfw/src/backend.rs",
            "crates/window-glfw/tests/window_glfw.rs",
            "crates/render-2d/src/vulkan.rs",
            "apps/codekarl/Cargo.toml",
            "apps/codekarl/tests/vulkan_app.rs",
        ):
            chosen = self.choices([path])
            for name in self.NAMES:
                self.assertFalse(chosen[name].selected, f"{path}: {name}")
                self.assertEqual(chosen[name].why, self.REASON, f"{path}: {name}")

    def test_02_the_windowless_vulkan_and_glfw_groups_stay_affected(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        for name in ("glfw.core", "vulkan.isolation"):
            self.assertEqual(by_name[name].category, "affected", name)
            self.assertNotEqual(by_name[name].levels, (), name)
        chosen = self.choices(["crates/gpu-vulkan/src/lib.rs", "crates/window-glfw/src/lib.rs"])
        self.assertTrue(chosen["vulkan.isolation"].selected and chosen["glfw.core"].selected)

    def test_03_naming_a_group_still_selects_it_and_a_fail_wide_plan_does_not(self) -> None:
        for name in self.NAMES:
            named = self.choices(None, [name])
            self.assertTrue(named[name].selected, name)
            self.assertEqual(named[name].why, "requested by name", name)
            self.assertEqual(
                [other for other in self.NAMES if named[other].selected],
                [name],
                "only the named one",
            )
        # An unclaimed path, and a change set that could not be computed, select every affected group and still none of these.
        for plan in (
            check.plan(check.STEPS, ["brand-new-top-level/file.txt"]),
            check.plan(check.STEPS, None, failure="the base could not be read"),
        ):
            chosen = {choice.step.name: choice for choice in plan.choices}
            for name in self.NAMES:
                self.assertFalse(chosen[name].selected, name)
                self.assertEqual(chosen[name].why, self.REASON, name)
            self.assertTrue(chosen["vulkan.isolation"].selected)

    def test_04_no_level_includes_them_and_clippy_is_the_compile_check_the_description_says_so(
        self,
    ) -> None:
        by_name = {step.name: step for step in check.STEPS}
        for name in self.NAMES:
            self.assertEqual((by_name[name].category, by_name[name].levels), ("optional", ()), name)
            self.assertIn("Vulkan is compile-only", by_name[name].description, name)
        for level in ("quick", "fast", "full"):
            self.assertFalse(set(self.NAMES) & set(check.select(level)), level)
        clippy = by_name["clippy"]
        self.assertEqual(clippy.category, "floor")
        self.assertIs(clippy.action, check.check_clippy)
        self.assertIn("--workspace", check.CLIPPY_COMMAND)
        self.assertIn("--all-targets", check.CLIPPY_COMMAND)
        self.assertIn("--all-features", check.CLIPPY_COMMAND)
        self.assertIn("compile check of the Vulkan path", clippy.description)

    def test_06_the_map_modes_window_witness_belongs_to_the_native_window_group(self) -> None:
        witness = "apps/codekarl/tests/support/map_modes.rs"
        chosen = {c.step.name for c in check.plan(check.STEPS, [witness]).choices if c.selected}
        self.assertIn("app.native-window", chosen)
        self.assertNotIn("vulkan.app", chosen)  # optional: only by name
        # The shipped UI script selects only the narrow witness exception.
        script = {
            c.step.name
            for c in check.plan(check.STEPS, ["scripts/ui/main.lua"]).choices
            if c.selected
        }
        self.assertIn("app.ui-witness", script)
        self.assertNotIn("app.native-window", script)
        self.assertNotIn("metal.window-core", script)

    def test_05_the_check_reference_states_the_vulkan_policy(self) -> None:
        checks = " ".join((REPO / "skills/references/checks.md").read_text().split())
        for name in self.NAMES:
            self.assertIn(name, checks, name)
        self.assertIn("compile-only", checks)
        self.assertIn("Linux", checks)
        self.assertIn("native-metal", checks)
        self.assertIn("catch-up (CK-239)", checks)
        self.assertIn("parked until the owner says so", checks)
        self.assertNotIn("one catch-up issue", checks)
        self.assertIn("Neither is a milestone gate", checks)
        self.assertIn("compiling", checks)


class VulkanAppGroups(unittest.TestCase):
    """CK-80: the application's glfw-vulkan path, in the real catalog."""

    OWN = (
        "apps/codekarl/src/vulkan.rs",
        "apps/codekarl/src/vulkan/real.rs",
        "apps/codekarl/src/vulkan/tests.rs",
        "apps/codekarl/src/vulkan/fake.rs",
        "apps/codekarl/src/vulkan/quad_tests.rs",
        "apps/codekarl/src/vulkan/logging.rs",
        "apps/codekarl/tests/vulkan_app.rs",
        "apps/codekarl/tests/vulkan_app/harness.rs",
    )

    def selected(self, path: str) -> set[str]:
        return {c.step.name for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_the_paths_of_the_path_never_select_the_optional_vulkan_app_group_or_the_native_window_ones(
        self,
    ) -> None:
        for path in self.OWN:
            chosen = self.selected(path)
            # CK-238: optional (owner decision 2026-11-09), so not even its own files select it; only naming it does.
            self.assertNotIn("vulkan.app", chosen, path)
            self.assertNotIn("doctor.graphics", chosen, path)
            for other in (
                "native.window",
                "metal.gpu",
                "glfw.window",
                "vulkan.window",
                "vulkan.gpu",
            ):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_01b_the_build_script_and_the_native_support_select_the_native_window_groups_and_not_vulkan_app(
        self,
    ) -> None:
        """Application-owned support selects only the app's own native window group (CK-238: `vulkan.app` is optional)."""
        for path in ("apps/codekarl/build.rs", "apps/codekarl/tests/native/testing.m"):
            chosen = self.selected(path)
            self.assertNotIn("vulkan.app", chosen, path)
            self.assertIn("app.native-window", chosen, path)
            self.assertNotIn("doctor.graphics", chosen, path)
            for group in (
                "metal.window-core",
                "metal.window-scene",
                "metal.window-compat",
                "metal.window-instanced",
            ):
                self.assertNotIn(group, chosen, f"{path}: {group}")
            for other in ("metal.gpu", "glfw.window", "vulkan.window", "vulkan.gpu"):
                self.assertNotIn(other, chosen, f"{path}: {other}")

    def test_01c_the_vulkan_app_target_is_a_supervisor_and_worker_executable_that_needs_the_vulkan_feature(
        self,
    ) -> None:
        manifest = (REPO / "apps/codekarl/Cargo.toml").read_text()
        target = manifest[manifest.index('name = "vulkan_app"') :]
        self.assertIn("harness = false", target.split("[", 1)[0])
        self.assertIn('required-features = ["vulkan"]', target.split("[[", 1)[0])

    def test_02_the_group_is_selected_only_by_the_paths_own_files(self) -> None:
        for path in (
            "apps/codekarl/src/main.rs",
            "apps/codekarl/src/native.rs",
            "apps/codekarl/src/windowed.rs",
            "apps/codekarl/tests/windowed.rs",
            "apps/codekarl/tests/modes.rs",
            "config/codekarl.toml",
            "config/demo-decline.toml",
            "crates/window/src/main_loop.rs",
            "crates/window-glfw/src/backend.rs",
            "crates/gpu-vulkan/src/render.rs",
            "Cargo.lock",
            "tools/check.py",
        ):
            self.assertNotIn("vulkan.app", self.selected(path), path)

    def test_02b_the_manifest_selects_its_app_groups_and_the_quad_demonstration_is_independent(
        self,
    ) -> None:
        """CK-99: the app manifest carries Vulkan wiring; CK-186 also assigns it to both app groups."""
        for path in ("apps/codekarl/Cargo.toml",):
            chosen = self.selected(path)
            self.assertNotIn("vulkan.app", chosen, path)  # CK-238: optional
            self.assertIn("app.native-window", chosen, path)
            self.assertIn("app.metal-gpu", chosen, path)
            for forbidden in ("metal.gpu", "native.window"):
                self.assertNotIn(forbidden, chosen, f"{path}: {forbidden}")
        self.assertNotIn("vulkan.app", self.selected("config/demo-quad-vulkan.toml"))
        # The Metal demonstration is still the native group's alone.
        self.assertNotIn("vulkan.app", self.selected("config/demo-quad.toml"))

    def test_03_the_group_runs_exactly_the_vulkan_app_test_target_and_needs_a_window(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        units = group_units(by_name["vulkan.app"], TARGETS)
        self.assertEqual({(unit[0], unit[2]) for unit in units}, {("codekarl", "vulkan_app")})
        self.assertEqual({need_of(unit) for unit in units}, {"window"})
        self.assertEqual(by_name["vulkan.app"].needs, "window")

    def test_04_no_other_group_runs_the_vulkan_app_target_and_the_native_reverse_override_is_native(
        self,
    ) -> None:
        """A Vulkan-only plan cannot open the native backend, and the reverse override (which does) is in
        `windowed.rs`, run by the native window group and by the full run only."""
        owners: dict[str, set[str]] = {}
        for step in check.STEPS:
            for unit in group_units(step, TARGETS):
                if unit[3] == ALL_FEATURES and unit[4] == "*":
                    owners.setdefault(unit[2], set()).add(step.name)
        self.assertEqual(owners["vulkan_app"], {"vulkan.app"})
        self.assertEqual(owners["windowed"], {"app.native-window"})
        self.assertNotIn(
            "windowed",
            {
                unit[2]
                for unit in group_units(
                    next(step for step in check.STEPS if step.name == "vulkan.app"), TARGETS
                )
            },
        )
        # The Vulkan-only plan of each of the path's files runs no native window group.
        for path in self.OWN:
            plan = check.plan(check.STEPS, [path])
            commands = [
                command
                for choice in plan.choices
                if choice.selected
                for command in (choice.step.commands() if choice.step.action is None else [])
            ]
            self.assertFalse(
                [
                    command
                    for command in commands
                    if "windowed" in command or "ck-window-cocoa" in command
                ],
                path,
            )
        text = (REPO / "apps/codekarl/tests/windowed.rs").read_text()
        self.assertIn(
            "fn backend_native_metal_over_a_glfw_vulkan_configuration_opens_the_native_window", text
        )
        for source_path in (
            REPO / "apps/codekarl/tests/vulkan_app.rs",
            *sorted((REPO / "apps/codekarl/tests/vulkan_app").glob("*.rs")),
        ):
            self.assertNotIn(
                '"native-metal"]', source_path.read_text(), source_path.name
            )  # no case here passes `--backend native-metal`: that direction is native coverage
