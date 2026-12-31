"""Check-catalog tests for guard inventory, scanner inputs, license and rgignore groups."""

import subprocess
import sys
import unittest
from pathlib import Path

from catalog_fix import (
    ALL_FEATURES,
    QUOTE,
    REPO,
    TARGETS,
    Guard,
    Unit,
    group_units,
    need_of,
    python_references,
    repository_texts,
    rust_references,
    unregistered,
)
from catalog_guards_app import GUARDS

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class GuardInventory(unittest.TestCase):
    """CK-84: a guard that reads files outside its group's paths is run when those files change."""

    def selected(self, path: str) -> dict[str, str]:
        return {c.step.name: c.why for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_every_input_of_every_guard_selects_the_group_that_runs_it_naming_the_input(
        self,
    ) -> None:
        for guard in GUARDS:
            chosen = self.selected(guard.file)
            group = next(step for step in check.STEPS if step.name == guard.group)
            if group.category in ("optional", "full"):
                self.assertNotIn(
                    guard.group,
                    chosen,
                    f"group is scheduled by level or name, not by its inputs: {guard.file}",
                )
                continue
            if (
                guard.group in {f"unittest-{g}" for g in check.GATE_UNITTEST_GROUPS}
                and guard.file.startswith("tests/")
                and guard.file not in check.GATE_TEST_PATHS
            ):
                self.assertNotIn(guard.group, chosen, guard.file)
                continue
            self.assertIn(
                guard.group, chosen, f"the guard's own crate must select it: {guard.file}"
            )

    def test_02_the_deliberate_exclusions_are_stated_and_stay_unselected(self) -> None:
        stated = 0
        for guard in GUARDS:
            for read, reason in guard.unselected:
                stated += 1
                self.assertIn(read, guard.reads)
                self.assertGreater(len(reason), 20, (guard.file, read))
                # A cross-crate input is deliberately not a selection edge. If it is otherwise
                # unclaimed, the normal fail-wide rule still applies to that path.
        self.assertGreaterEqual(stated, 4)

    def test_03_the_inventory_names_real_files_a_group_runs(self) -> None:
        names = {step.name for step in check.STEPS}
        for guard in GUARDS:
            self.assertIn(guard.group, names, guard.file)
            if guard.after and not (REPO / guard.file).exists():
                continue  # described ahead of the issue that adds it
            self.assertTrue((REPO / guard.file).is_file(), guard.file)
            for read in guard.reads:
                self.assertTrue((REPO / read).exists(), f"{guard.file} reads {read}")
        self.assertEqual(len({guard.file for guard in GUARDS}), len(GUARDS), "one entry per file")

    def test_04_the_guide_probe_rows_select_their_guards(self) -> None:
        """GUARDS-2's rows, which selected no guard in the accepted catalog."""
        rows = {
            "crates/window-glfw/src/backend.rs": "glfw.core",
            "crates/window-cocoa/native/window.m": "native.window",
        }
        for path, group in rows.items():
            self.assertIn(group, self.selected(path), path)
        # CK-238: the Vulkan app group is optional, so its own files select no guard of it.
        for path in ("apps/codekarl/src/vulkan/real.rs", "apps/codekarl/tests/vulkan_app.rs"):
            self.assertNotIn("vulkan.app", self.selected(path), path)

    def test_05_the_shared_glfw_test_support_selects_no_vulkan_or_glfw_window_group(
        self,
    ) -> None:
        for path in (
            "crates/window-glfw/tests/native/testing.h",
            "crates/window-glfw/tests/native/testing.m",
        ):
            chosen = self.selected(path)
            self.assertNotIn("glfw.window", chosen, path)  # CK-238: optional
            self.assertNotIn("vulkan.window", chosen, path)
            self.assertNotIn("vulkan.gpu", chosen, path)
        # Nothing else of the GLFW crate reaches the Vulkan groups.
        for path in (
            "crates/window-glfw/src/backend.rs",
            "crates/window-glfw/tests/window_glfw.rs",
        ):
            self.assertNotIn("vulkan.window", self.selected(path), path)

    def test_06_the_application_and_the_glfw_crate_never_select_the_metal_gpu_or_native_window_groups(
        self,
    ) -> None:
        listing = subprocess.run(
            ["pijul", "list"], cwd=REPO, check=True, capture_output=True, text=True
        )
        paths = [
            name
            for name in listing.stdout.splitlines()
            if name.startswith(("apps/codekarl/", "crates/window-glfw/"))
            and (REPO / name).is_file()
        ]
        self.assertGreater(len(paths), 30)
        native_application_files = (
            "apps/codekarl/src/native",
            "apps/codekarl/tests/windowed.rs",
            "apps/codekarl/build.rs",
            "apps/codekarl/tests/native/",
        )
        for path in paths:
            if path.startswith(native_application_files):
                continue
            chosen = self.selected(path)
            self.assertFalse(
                {"metal.gpu", "native.window"} & chosen.keys(), f"{path}: {sorted(chosen)}"
            )

    def test_07_the_static_guards_run_in_plain_groups_and_each_target_runs_once(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        for name, package in (
            ("metal.isolation", "ck-gpu-metal"),
            ("vulkan.isolation", "ck-gpu-vulkan"),
        ):
            units = group_units(by_name[name], TARGETS)
            self.assertEqual({(unit[0], unit[2]) for unit in units}, {(package, "hook_isolation")})
            self.assertEqual(by_name[name].needs, "plain")
            self.assertEqual({need_of(unit) for unit in units}, {"plain"})
        for name in ("metal.gpu", "vulkan.gpu"):
            self.assertNotIn(
                "hook_isolation", {unit[2] for unit in group_units(by_name[name], TARGETS)}
            )
        owners: dict[Unit, list[str]] = {}
        for step in check.STEPS:
            if step.name in ("glfw.window-focus", "app.ui-witness"):
                continue
            for unit in group_units(step, TARGETS):
                owners.setdefault(unit, []).append(step.name)
        self.assertEqual({unit: names for unit, names in owners.items() if len(names) > 1}, {})
        for package in ("ck-gpu-metal", "ck-gpu-vulkan"):
            unit = (package, "test", "hook_isolation", ALL_FEATURES, "*")
            self.assertEqual(len(owners[unit]), 1, unit)

    def test_08_a_rust_source_or_manifest_change_selects_its_crate_and_catalog_tests(
        self,
    ) -> None:
        for path, owner in (
            ("crates/log/Cargo.toml", "rust.core"),
            ("crates/window/tests/a_new_test.rs", "rust.core"),
            ("apps/codekarl/tests/a_new_test.rs", "unittest-catalog"),
            ("apps/codekarl/src/bin/tool.rs", "unittest-catalog"),
        ):
            chosen = self.selected(path)
            self.assertIn(owner, chosen, path)
            self.assertIn("unittest-catalog", chosen, path)
        self.assertNotIn("unittest-catalog", self.selected("Cargo.toml"))
        self.assertNotIn("unittest-batch", self.selected("crates/window-glfw/src/backend.rs"))

    def test_09_the_python_tests_are_in_exactly_one_group_and_the_catalog_tests_have_their_own(
        self,
    ) -> None:
        groups = dict(check.UNITTEST_GROUPS)
        self.assertEqual(
            groups["catalog"],
            (
                "test_check_catalog",
                "test_check_catalog_crates",
                "test_check_catalog_metal_and_scale",
                "test_check_catalog_vulkan_and_app",
                "test_check_catalog_guards",
                "test_check_catalog_cli",
            ),
        )
        for module in groups["catalog"]:
            self.assertNotIn(module, groups["batch"])
        check.verify_groups(REPO / "tests")

    def test_10_every_reference_outside_the_crate_in_the_repository_is_in_the_inventory(
        self,
    ) -> None:
        texts = repository_texts()
        self.assertGreater(len(texts), 100)
        self.assertEqual(unregistered(texts, GUARDS), [])
        # The scan is not vacuous: the inventory's own examples are among what it finds.
        self.assertIn(
            "crates/window-glfw/tests/native/testing.m",
            rust_references("crates/gpu-vulkan/build.rs", texts["crates/gpu-vulkan/build.rs"]),
        )
        self.assertIn(
            "apps/codekarl/tests/supervisor/mod.rs",
            rust_references(
                "crates/gpu-vulkan/tests/gpu.rs", texts["crates/gpu-vulkan/tests/gpu.rs"]
            ),
        )
        self.assertIn(
            "crates/window-glfw/src",
            python_references(texts["tests/test_check_catalog_guards.py"]),
        )
        self.assertIn(
            "crates/gpu-metal/tests/presenter.rs",
            python_references(texts["tests/catalog_fix.py"]),
        )
        without_catalog_fix = [g for g in GUARDS if g.file != "tests/catalog_fix.py"]
        self.assertIn(
            "tests/catalog_fix.py reads crates/gpu-metal/tests/presenter.rs and is in no guard",
            unregistered(texts, without_catalog_fix),
        )

    def test_11_a_guard_that_reads_outside_its_group_and_is_not_registered_fails_the_scan(
        self,
    ) -> None:
        reading = {
            "crates/a/tests/guard.rs": 'let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../b/src");',
            "crates/a/build.rs": 'const SOURCE: &str = "../c/native/x.m";',
            "crates/a/tests/include.rs": 'const T: &str = include_str!("../../d/src/lib.rs");',
            "crates/a/tests/path.rs": '#[path = "../../../apps/x/tests/supervisor/mod.rs"]\nmod supervisor;',
            "tests/test_new.py": f"text = (REPO / {QUOTE}crates/z/src/lib.rs{QUOTE}).read_text()",
        }
        problems = unregistered(reading, GUARDS)
        self.assertEqual(len(problems), 5, problems)
        for path in reading:
            self.assertTrue(any(problem.startswith(path) for problem in problems), path)
        # Inside the crate nothing is a read of someone else's files.
        inside = {
            "crates/a/tests/guard.rs": 'include_str!("../src/lib.rs"); Path::new(env!("CARGO_MANIFEST_DIR")).join("src")',
            "crates/a/tests/other/x.rs": '#[path = "y.rs"]\nmod y;',
            "tests/test_other.py": f"text = (REPO / {QUOTE}tools/check.py{QUOTE}).read_text()",
        }
        self.assertEqual(unregistered(inside, GUARDS), [])
        # Registered, it passes; with the wrong read declared, it does not.
        guard = Guard("crates/a/tests/guard.rs", "g", ("crates/b/src/",))
        text = {"crates/a/tests/guard.rs": reading["crates/a/tests/guard.rs"]}
        self.assertEqual(unregistered(text, [guard]), [])
        wrong = Guard("crates/a/tests/guard.rs", "g", ("crates/q/",))
        self.assertEqual(len(unregistered(text, [wrong])), 1)


class ScannerInputs(unittest.TestCase):
    """CK-263: catalog tests are selected by every Rust source directory they inventory."""

    def selected(self, path: str) -> dict[str, str]:
        return {c.step.name: c.why for c in check.plan(check.STEPS, [path]).choices if c.selected}

    def test_01_rust_files_select_their_own_group_and_the_catalog_tests(self) -> None:
        texts = repository_texts()
        self.assertGreater(len(texts), 100)
        for path in texts:
            if path.startswith(("apps/", "crates/")):
                self.assertIn("unittest-catalog", self.selected(path), path)
        for path in (
            "tests/catalog_fix.py",
            "tests/catalog_guards_core.py",
            "tests/catalog_guards_sim.py",
            "tests/catalog_guards_app.py",
            "tests/test_check_catalog.py",
            "tests/test_check_catalog_crates.py",
            "tests/test_check_catalog_metal_and_scale.py",
            "tests/test_check_catalog_vulkan_and_app.py",
            "tests/test_check_catalog_guards.py",
            "tests/test_check_catalog_cli.py",
        ):
            self.assertIn("unittest-catalog", self.selected(path), path)

    def test_02_crate_changes_select_their_owner_and_catalog_tests(self) -> None:
        cases = (
            ("crates/log/src/a_new_reader.rs", "rust.core"),
            ("crates/runtime/src/deep/er/a_new_reader.rs", "rust.core"),
            ("apps/codekarl/src/new_module/reader.rs", "unittest-catalog"),
            ("apps/codekarl/tests/a_new_test.rs", "unittest-catalog"),
            ("crates/gpu-metal/build.rs", "metal.gpu"),
            ("crates/window-cocoa/build.rs", "native.window"),
            ("crates/window-glfw/build.rs", "glfw.core"),
        )
        for path, owner in cases:
            chosen = self.selected(path)
            self.assertIn(owner, chosen, path)
            self.assertIn("unittest-catalog", chosen, path)

    def test_03_the_scan_and_the_selection_share_one_definition_of_the_crates(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        self.assertEqual(tuple(by_name["unittest-catalog"].paths), check.CATALOG_PATHS)
        self.assertEqual(check.CATALOG_PATHS, (*check.PYTHON_PATHS, *check.RUST_SOURCE_DIRS))
        manifests = {
            str(path.parent.relative_to(REPO)) + "/"
            for root in ("apps", "crates")
            for path in (REPO / root).glob("*/Cargo.toml")
        }
        self.assertEqual(manifests, set(check.RUST_SOURCE_DIRS))
        self.assertEqual(
            {
                path.split("/")[1]
                for path in repository_texts()
                if path.startswith(("apps/", "crates/"))
            },
            {directory.split("/")[1] for directory in check.RUST_SOURCE_DIRS},
        )


class LicenseGroups(unittest.TestCase):
    """CK-153: the root `LICENSE` is claimed by the doctor group, so it selects the floor and no window, GPU or Vulkan group."""

    def test_01_license_is_claimed_and_selects_only_the_floor(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        self.assertIn("LICENSE", by_name["doctor"].paths)
        self.assertTrue(check.is_claimed(check.STEPS, "LICENSE"))
        plan = check.plan(check.STEPS, ["LICENSE"])
        self.assertFalse([c for c in plan.choices if "claimed by no group" in c.why])
        selected = {c.step.name: c.step.category for c in plan.choices if c.selected}
        self.assertEqual(set(selected.values()), {"floor"}, selected)


class RgIgnoreGroups(unittest.TestCase):
    """CK-86: `.rgignore` (ripgrep's ignore file) is claimed, and the test that reads it is selected by it."""

    def chosen(self, path: str) -> dict[str, str]:
        plan = check.plan(check.STEPS, [path])
        self.assertFalse(
            [c for c in plan.choices if "claimed by no group" in c.why], f"{path} would fail wide"
        )
        return {c.step.name: c.why for c in plan.choices if c.selected}

    def test_01_rgignore_is_claimed_by_the_doctor_group_beside_ignore(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        self.assertIn(".rgignore", by_name["doctor"].paths)
        self.assertIn(".ignore", by_name["doctor"].paths)
        # Claimed by the doctor floor group without selecting gate Python suites.
        self.assertTrue(check.is_claimed(check.STEPS, ".rgignore"))
        self.assertNotIn("unittest-check", self.chosen(".rgignore"))
        self.assertIn(
            "tests/test_rgignore.py", self.chosen("tests/test_rgignore.py")["unittest-check"]
        )

    def test_02_a_change_to_either_ignore_file_or_agents_md_runs_without_gate_or_window_groups(
        self,
    ) -> None:
        for path in (".rgignore", ".ignore", "AGENTS.md"):
            chosen = self.chosen(path)
            self.assertNotIn("unittest-check", chosen, path)
            self.assertNotIn("native.window", chosen, path)
            self.assertNotIn("metal.gpu", chosen, path)

    def test_02b_a_change_below_docs_stays_claimed_without_running_gate_or_window_groups(
        self,
    ) -> None:
        for path in (
            "docs/guide/CURSOR.md",  # deleting or editing the guide's cursor
            "docs/guide/a_new_report.md",  # a new file under the guide's directory
            "docs/archive/a_new_record.md",  # a new archived record
            "docs/archive/reviews/a_new_review.md",
            "docs/vision.md",
        ):
            chosen = self.chosen(path)
            self.assertIn("doctor", chosen, path)
            self.assertNotIn("unittest-check", chosen, path)
            self.assertNotIn("native.window", chosen, path)
            self.assertNotIn("metal.gpu", chosen, path)
        # A directory entry (a new untracked directory below docs) stays claimed as well.
        self.assertIn("doctor", self.chosen("docs/archive/new_directory/"))

    def test_03_the_test_module_is_in_a_group_and_inventoried(self) -> None:
        groups = dict(check.UNITTEST_GROUPS)
        self.assertIn("test_rgignore", groups["check"])
        self.assertIn("tests/test_rgignore.py", {guard.file for guard in GUARDS})


class NoSelfDesignatedMainThread(unittest.TestCase):
    def test_01_the_glfw_crate_has_no_api_that_lets_a_thread_designate_itself_the_main_thread(
        self,
    ) -> None:
        """CK-78 fix 3: the main thread is told by the system (pthread_main_np, gettid == getpid), never by
        the first caller of a capture function."""
        sources = sorted((REPO / "crates/window-glfw/src").rglob("*.rs"))
        self.assertGreater(len(sources), 4)
        found = [
            f"{path.relative_to(REPO)}: {line.strip()}"
            for path in sources
            for line in path.read_text().splitlines()
            if "capture_main_thread" in line or "MAIN_THREAD" in line
        ]
        self.assertEqual(found, [])


class NoLoaderVariable(unittest.TestCase):
    def test_01_no_test_or_check_of_the_glfw_crate_or_the_doctor_names_a_dynamic_loader_variable(
        self,
    ) -> None:
        """CK-78 r5: the program is handed the Vulkan loader's function and GLFW never searches, so nothing
        sets or suggests DYLD_FALLBACK_LIBRARY_PATH or another dynamic-loader variable."""
        files = [
            path for path in sorted((REPO / "crates/window-glfw").rglob("*")) if path.is_file()
        ]
        files.append(REPO / "tools/check.py")
        self.assertGreater(len(files), 8)
        found = [
            f"{path.relative_to(REPO)}: {line.strip()}"
            for path in files
            for line in path.read_text(errors="replace").splitlines()
            if "DYLD_" in line or "LD_LIBRARY_PATH" in line
        ]
        self.assertEqual(found, [])
