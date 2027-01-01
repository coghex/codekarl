"""Check-catalog tests for graphics doctor, quick check and change-set selection."""

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from catalog_fix import (
    REPO,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check


class GraphicsDoctor(unittest.TestCase):
    """The doctor's GLFW, Vulkan loader and validation-layer checks, against a fixture installation."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="ck-graphics-")
        self.addCleanup(self.temp.cleanup)
        self.base = Path(os.path.realpath(self.temp.name))
        self.keg = self.base / "prefix/opt/glfw"
        (self.keg / "include/GLFW").mkdir(parents=True)
        (self.keg / "lib").mkdir()
        (self.keg / "lib/libglfw.dylib").write_text("")
        self.header(3, 5, 1)
        self.libs = self.base / "usr/local/lib"
        self.libs.mkdir(parents=True)
        (self.libs / "libvulkan.1.dylib").write_text("")
        self.layers = self.base / "usr/local/share/vulkan/explicit_layer.d"
        self.layers.mkdir(parents=True)
        self.layer(json.dumps({"layer": {"name": "VK_LAYER_KHRONOS_validation"}}))
        self.bin = self.base / "usr/local/bin"
        self.bin.mkdir(parents=True)
        self.glslc(self.bin, "shaderc v2025.1 v2025.1\nspirv-tools v2025.1")

    def glslc(self, directory: Path, text: str | None, exit_status: int = 0) -> Path:
        """A fake `glslc` in `directory` that prints `text` and exits with `exit_status` (none when `text` is None)."""
        path = directory / "glslc"
        if text is None:
            path.unlink(missing_ok=True)
            return path
        path.write_text(f"#!/bin/sh\ncat <<'EOF'\n{text}\nEOF\nexit {exit_status}\n")
        path.chmod(0o755)
        return path

    def header(self, major: int, minor: int, revision: int) -> None:
        (self.keg / "include/GLFW/glfw3.h").write_text(
            f"#define GLFW_VERSION_MAJOR          {major}\n"
            f"#define GLFW_VERSION_MINOR          {minor}\n"
            f"#define GLFW_VERSION_REVISION       {revision}\n"
        )

    def layer(self, text: str) -> None:
        (self.layers / check.VALIDATION_LAYER).write_text(text)

    sdk = ""

    def run_doctor(
        self,
        runtime: tuple[int, int, int] = (3, 5, 1),
        loader_version: tuple[int, int, int] = (1, 3, 296),
        status: int = 0,
    ) -> str:
        """Runs the check against the fixture; returns what it printed or raises its RuntimeError."""
        packed = (loader_version[0] << 22) | (loader_version[1] << 12) | loader_version[2]

        def vulkan_version(pointer: object) -> int:
            ctypes_value = getattr(pointer, "_obj", None)
            assert ctypes_value is not None
            ctypes_value.value = packed
            return status

        library = mock.MagicMock()
        library.vkEnumerateInstanceVersion.side_effect = vulkan_version
        printed: list[str] = []
        with (
            mock.patch.dict(os.environ, {"HOMEBREW_PREFIX": str(self.base / "prefix")}),
            mock.patch.dict(os.environ, {"VULKAN_SDK": self.sdk}),
            mock.patch.object(check, "GLSLC_DIRECTORIES", (str(self.bin),)),
            mock.patch.object(check, "glfw_runtime_version", return_value=runtime),
            mock.patch.object(check, "VULKAN_LIBRARY_DIRECTORIES", (str(self.libs),)),
            mock.patch.object(check, "VULKAN_LAYER_DIRECTORIES", (str(self.layers),)),
            mock.patch("ctypes.CDLL", return_value=library),
            mock.patch(
                "builtins.print", side_effect=lambda *a, **k: printed.append(" ".join(map(str, a)))
            ),
        ):
            check.graphics_doctor()
        return "\n".join(printed)

    def refused(self, *args: object, **kwargs: object) -> str:
        with self.assertRaises(RuntimeError) as caught:
            self.run_doctor(*args, **kwargs)  # type: ignore[arg-type]
        return str(caught.exception)

    def test_01_a_complete_installation_passes_and_names_what_it_found(self) -> None:
        shown = self.run_doctor()
        self.assertIn("GLFW 3.5.1", shown)
        self.assertIn("expected GLFW 3.4 or newer 3.x", shown)
        self.assertIn("Vulkan loader 1.3.296", shown)
        self.assertIn(str(self.libs / "libvulkan.1.dylib"), shown, "the loader's absolute path")
        self.assertNotIn("DYLD_", shown, "no dynamic-loader variable is suggested")
        self.assertIn("VK_LAYER_KHRONOS_validation", shown)
        self.header(3, 4, 0)
        self.assertIn("GLFW 3.4.0", self.run_doctor(runtime=(3, 4, 0)))

    def test_02_missing_glfw_names_expected_and_found_and_the_install_command(self) -> None:
        (self.keg / "include/GLFW/glfw3.h").unlink()
        message = self.refused()
        self.assertIn("GLFW 3.4 or newer 3.x", message)
        self.assertIn("found no", message)
        self.assertIn("tools/bootstrap", message)
        (self.keg / "lib/libglfw.dylib").unlink()
        self.header(3, 5, 1)
        self.assertIn("libglfw.dylib", self.refused())

    def test_03_a_version_other_than_3_4_or_newer_3_x_is_refused(self) -> None:
        for declared, running in (
            ((3, 3, 4), (3, 3, 4)),
            ((4, 0, 0), (4, 0, 0)),
            ((2, 9, 0), (2, 9, 0)),
        ):
            with self.subTest(running):
                self.header(*declared)
                message = self.refused(runtime=running)
                self.assertIn("Expected GLFW 3.4 or newer 3.x", message)
                self.assertIn(".".join(map(str, running)), message)
        # The header and the library must agree.
        self.header(3, 5, 1)
        message = self.refused(runtime=(3, 4, 0))
        self.assertIn("header declaring 3.5.1", message)
        self.assertIn("found the library 3.4.0", message)
        self.header(3, 4, 0)
        self.header(3, 5, 1)
        (self.keg / "include/GLFW/glfw3.h").write_text("no version here\n")
        self.assertIn("GLFW_VERSION_MAJOR", self.refused())

    def test_04_the_vulkan_loader_is_required_and_must_be_1_3_or_newer(self) -> None:
        self.assertIn("Vulkan loader 1.4.0", self.run_doctor(loader_version=(1, 4, 0)))
        message = self.refused(loader_version=(1, 2, 198))
        self.assertIn("1.3 or newer", message)
        self.assertIn("1.2.198", message)
        self.assertIn("status", self.refused(status=-3))
        (self.libs / "libvulkan.1.dylib").unlink()
        message = self.refused()
        self.assertIn("libvulkan.1.dylib", message)
        self.assertIn("found none", message)

    def test_05_the_validation_layer_manifest_is_required_and_must_name_the_layer(self) -> None:
        self.layer(json.dumps({"layer": {"name": "VK_LAYER_other"}}))
        self.assertIn("VK_LAYER_other", self.refused())
        self.layer("not json")
        self.assertIn("cannot be read", self.refused())
        self.layer(json.dumps({"layer": {}}))
        self.assertIn("cannot be read", self.refused())
        (self.layers / check.VALIDATION_LAYER).unlink()
        message = self.refused()
        self.assertIn(check.VALIDATION_LAYER, message)
        self.assertIn("found none", message)

    def test_07_glslc_is_found_by_explicit_path_and_run(self) -> None:
        shown = self.run_doctor()
        self.assertIn("glslc shaderc v2025.1", shown)
        self.assertIn(str(self.bin / "glslc"), shown, "the path it was found at")

    def test_08_a_missing_glslc_names_the_directories_searched_and_the_install_command(
        self,
    ) -> None:
        self.glslc(self.bin, None)
        message = self.refused()
        self.assertIn("glslc", message)
        self.assertIn(str(self.bin), message, "the directory that was searched")
        self.assertIn("found none", message)
        self.assertIn("shaderc", message, "the install command")
        self.assertIn("tools/bootstrap", message)

    def test_09_a_glslc_that_does_not_run_is_refused_naming_it(self) -> None:
        self.glslc(self.bin, "boom", exit_status=3)
        message = self.refused()
        self.assertIn(str(self.bin / "glslc"), message)
        self.assertIn("does not run", message)
        self.assertIn("shaderc", message)

    def test_10_vulkan_sdk_is_searched_first_and_a_missing_one_falls_through(self) -> None:
        sdk = self.base / "sdk"
        (sdk / "bin").mkdir(parents=True)
        self.glslc(sdk / "bin", "shaderc from the SDK")
        self.sdk = str(sdk)
        shown = self.run_doctor()
        self.assertIn("shaderc from the SDK", shown)
        self.assertIn(str(sdk / "bin" / "glslc"), shown)
        # An SDK directory without glslc falls through to the fixed directories.
        self.glslc(sdk / "bin", None)
        self.assertIn("shaderc v2025.1", self.run_doctor())
        # And with none anywhere, the message names the SDK's bin first, then the fixed one.
        self.glslc(self.bin, None)
        message = self.refused()
        self.assertLess(message.index(str(sdk / "bin")), message.index(str(self.bin)))

    def test_11_the_search_order_is_the_build_scripts_and_the_bootstrap_installs_when_none_has_it(
        self,
    ) -> None:
        build = (REPO / "crates/gpu-vulkan/build.rs").read_text()
        listed = re.search(r"const GLSLC_DIRECTORIES: \[&str; \d+\] = \[([^\]]*)\];", build)
        assert listed is not None, "build.rs lists its directories in GLSLC_DIRECTORIES"
        self.assertEqual(tuple(re.findall(r'"([^"]+)"', listed.group(1))), check.GLSLC_DIRECTORIES)
        self.assertIn("VULKAN_SDK", build)
        bootstrap = (REPO / "tools/bootstrap").read_text()
        self.assertIn("brew install shaderc", bootstrap)
        for place in check.GLSLC_DIRECTORIES:
            self.assertIn(f"{place}/glslc", bootstrap)
        self.assertIn("VULKAN_SDK", bootstrap)

    def test_12_the_command_asks_for_the_graphics_check_by_default_and_the_floor_does_not(
        self,
    ) -> None:
        with (
            mock.patch.object(check, "graphics_doctor") as graphics,
            mock.patch.object(
                check, "probe", side_effect=RuntimeError("stop after the graphics check")
            ),
        ):
            with self.assertRaises(RuntimeError):
                check.doctor()
            graphics.assert_called_once_with()
            graphics.reset_mock()
            with self.assertRaises(RuntimeError):
                check.doctor(graphics=False)
            graphics.assert_not_called()


class Quick(unittest.TestCase):
    def test_01_quick_and_fast_keep_their_meaning_through_the_catalog(self) -> None:
        self.assertEqual(check.select("quick"), ["fmt", "ruff", "shellcheck", "file-sizes"])
        self.assertEqual(
            check.select("fast"),
            [name for name in check.select("full") if name not in ("travel.scale", "methods.year")],
        )
        # CK-130: an optional step (`metal.scale`) has no level, so no level selects it.
        everything = [step.name for step in check.STEPS if step.levels]
        self.assertEqual(check.select("full"), everything)
        by_name = {step.name: step for step in check.STEPS}
        self.assertEqual(
            check.select("planned", [by_name["fmt"], by_name["file-sizes"]]), ["fmt", "file-sizes"]
        )
        self.assertEqual(check.select("planned", []), [])


class ChangeSet(unittest.TestCase):
    """The change set against the accepted base, on a disposable repository (pijul init/add, no record)."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="ck-changeset-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(os.path.realpath(self.temp.name)) / "copy"
        self.root.mkdir()
        self.hub = self.root.parent / "hub"
        for path, text in {
            "a.txt": "a\n",
            "b.txt": "b\n",
            "script.sh": "#!/bin/sh\n",
            "d/c.txt": "c\n",
            "m.txt": "move me\n",
        }.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text(text)
        for arguments in (["init"], ["add", "--recursive", "."]):
            subprocess.run(["pijul", *arguments], cwd=self.root, check=True, capture_output=True)
        self.write_ignore("/target\n__pycache__\n*.o\n")
        self.base = self.fingerprint()

    def write_ignore(self, text: str) -> None:
        (self.root / ".ignore").write_text(text)

    def write(self, files: dict[str, str]) -> None:
        for name, text in files.items():
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text(text)

    def listing(self) -> list[str]:
        shown = subprocess.run(
            ["pijul", "list"], cwd=self.root, check=True, capture_output=True, text=True
        )
        return shown.stdout.splitlines()

    def pijul_would_add(self, *paths: str) -> list[str]:
        """The files Pijul itself adds below `paths` (the oracle for the ignore rules): it tracks them
        in this disposable repository, and the files it now tracks, minus the ones before, are listed."""
        before = set(self.listing())
        subprocess.run(
            ["pijul", "add", "--recursive", *paths], cwd=self.root, check=True, capture_output=True
        )
        return sorted(name for name in set(self.listing()) - before if (self.root / name).is_file())

    def fingerprint(self) -> dict[str, dict[str, object]]:
        found: dict[str, dict[str, object]] = {}
        for path in sorted(self.root.rglob("*")):
            if path.is_file() and ".pijul" not in path.parts:
                found[path.relative_to(self.root).as_posix()] = {
                    "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                    "executable": bool(path.stat().st_mode & 0o111),
                }
        return found

    def changed(self, base: dict[str, dict[str, object]] | None = None) -> list[str]:
        pointer = {"fingerprint": {"files": self.base if base is None else base}}
        with mock.patch.object(check, "read_pointer", return_value=pointer):
            return check.changed_paths(self.root, self.hub)

    def test_01_a_copy_equal_to_its_base_has_no_changes(self) -> None:
        self.assertEqual(self.changed(), [])

    def test_02_edits_additions_deletions_moves_and_mode_changes_are_all_seen(self) -> None:
        # Recorded-but-unaccepted patches and unrecorded edits both differ from the accepted bytes, so the
        # comparison needs no record to tell them apart; here none is recorded (a record signs).
        (self.root / "a.txt").write_text("a edited\n")  # an edit of a tracked file
        (self.root / "b.txt").unlink()  # a deletion that is still tracked
        (self.root / "n.txt").write_text("new\n")  # an addition that was never added to pijul
        (self.root / "script.sh").chmod(0o755)  # a mode change
        (self.root / "m.txt").rename(self.root / "moved.txt")  # a move: the old and the new path
        self.assertEqual(
            self.changed(),
            ["a.txt", "b.txt", "m.txt", "moved.txt", "n.txt", "script.sh"],
        )

    def test_03_an_added_but_unrecorded_file_is_seen(self) -> None:
        (self.root / "added.txt").write_text("x\n")
        subprocess.run(
            ["pijul", "add", "added.txt"], cwd=self.root, check=True, capture_output=True
        )
        self.assertEqual(self.changed(), ["added.txt"])

    def test_04_a_file_the_base_lacks_and_one_the_copy_lacks_are_both_changes(self) -> None:
        shorter = {k: v for k, v in self.base.items() if k != "d/c.txt"}
        self.assertEqual(self.changed(shorter), ["d/c.txt"])
        extra = {**self.base, "gone.txt": {"sha256": "0" * 64, "executable": False}}
        self.assertEqual(self.changed(extra), ["gone.txt"])

    def test_05_a_failure_to_compare_raises_and_is_never_an_empty_change_set(self) -> None:
        with (
            mock.patch.object(
                check, "read_pointer", side_effect=RuntimeError("no accepted pointer")
            ),
            self.assertRaises(check.ChangeSetError) as caught,
        ):
            check.changed_paths(self.root, self.hub)
        self.assertIn("no accepted pointer", str(caught.exception))
        (self.root / "link").symlink_to("a.txt")
        subprocess.run(["pijul", "add", "link"], cwd=self.root, check=False, capture_output=True)
        with self.assertRaises(check.ChangeSetError) as linked:
            self.changed()
        self.assertIn("symbolic link", str(linked.exception))
        (self.root / "link").unlink()
        with (
            mock.patch.object(check, "read_pointer", return_value={"fingerprint": {}}),
            self.assertRaises(check.ChangeSetError),
        ):
            check.changed_paths(self.root, self.hub)
        with (
            mock.patch.dict(os.environ, {"PATH": "/nonexistent"}),
            mock.patch.object(
                check, "read_pointer", return_value={"fingerprint": {"files": self.base}}
            ),
            self.assertRaises(check.ChangeSetError),
        ):
            check.changed_paths(self.root, self.hub)

    def test_07_an_untracked_directory_is_one_directory_entry_below_a_tracked_parent_and_at_the_root(
        self,
    ) -> None:
        # Pijul reports an untracked directory as one entry; it is neither walked nor interpreted.
        self.write({"d/new/src/lib.rs": "x\n", "d/new/Cargo.toml": "y\n", "fresh/x/y/z.rs": "z\n"})
        (self.root / "d/n.txt").write_text("a file stays a file\n")
        self.assertEqual(self.changed(), ["d/n.txt", "d/new/", "fresh/"])

    def test_08_whatever_pijul_would_ignore_the_directory_is_still_reported(self) -> None:
        # Ignored contents can only make the plan wider: the directory is the change, not its files.
        self.write(
            {
                "only/__pycache__/x.pyc": "p\n",
                "only/a.o": "o\n",
                "mix/keep.rs": "k\n",
                "mix/__pycache__/y.pyc": "p\n",
            }
        )
        (self.root / "mix/__pycache__/lnk").symlink_to("../keep.rs")  # never looked at
        self.assertEqual(self.changed(), ["mix/", "only/"])

    def test_09_a_symbolic_link_as_an_untracked_entry_is_refused_as_before(self) -> None:
        (self.root / "linked").symlink_to("d")  # an untracked symlinked directory
        with self.assertRaises(check.ChangeSetError) as top:
            self.changed()
        self.assertIn("symbolic link", str(top.exception))
        (self.root / "linked").unlink()
        (self.root / "alias.txt").symlink_to("a.txt")  # an untracked symlinked file
        with self.assertRaises(check.ChangeSetError) as file:
            self.changed()
        self.assertIn("alias.txt", str(file.exception))

    def test_10_an_unreadable_untracked_directory_is_still_a_change(self) -> None:
        self.write({"new/locked/keep.rs": "k\n", "new/open.rs": "o\n"})
        locked = self.root / "new/locked"
        locked.chmod(0o000)
        self.addCleanup(locked.chmod, 0o755)
        found = self.changed()
        self.assertEqual(found, ["new/"])
        # Never a floor-only plan: the unclaimed directory selects every affected group.
        chosen = check.plan(check.STEPS, found)
        self.assertTrue(
            all(
                c.selected
                for c in chosen.choices
                if c.step.category == "affected" and c.step.name != "app.ui-witness"
            )
        )
        self.assertEqual(
            next(c for c in chosen.choices if c.step.name == "app.ui-witness").why,
            "covered by app.native-window",
        )
        locked.chmod(0o755)

    def test_11_the_rules_pijul_reads_differently_from_other_tools_cannot_hide_a_file(self) -> None:
        # The review's cases: a rule with a leading space, and a caret class. Real Pijul adds the file
        # (the oracle); we never evaluate the rules, so the directory is reported whatever they say.
        for number, (rules, name) in enumerate(((" secret\n", "secret"), ("[^x].rs\n", "x.rs"))):
            with self.subTest(rules):
                self.write_ignore(rules)
                directory = f"tree{number}"
                self.write({f"{directory}/{name}": "s\n"})
                self.assertIn(f"{directory}/", self.changed())
                self.assertEqual(self.pijul_would_add(directory), [f"{directory}/{name}"])

    def test_12_a_new_crate_before_pijul_add_is_a_directory_the_planner_widens_or_attributes(
        self,
    ) -> None:
        self.write({"d/gpu-vulkan/src/lib.rs": "pub fn f() {}\n", "ck/x/lib.rs": "y\n"})
        self.assertEqual(self.changed(), ["ck/", "d/gpu-vulkan/"])

    def test_06_planned_prints_the_change_set_and_fails_wide_when_it_cannot_be_computed(
        self,
    ) -> None:
        with (
            mock.patch.object(check, "verify_groups"),
            mock.patch.object(check, "changed_paths", side_effect=check.ChangeSetError("boom")),
            mock.patch("builtins.print") as printed,
        ):
            built = check.planned(self.root, self.hub, True, [])
        self.assertTrue(
            all(
                c.selected
                for c in built.choices
                if c.step.category == "affected" and c.step.name != "app.ui-witness"
            )
        )
        self.assertEqual(
            next(c for c in built.choices if c.step.name == "app.ui-witness").why,
            "covered by app.native-window",
        )
        shown = "\n".join(str(call.args[0]) for call in printed.call_args_list)
        self.assertIn("boom", shown)
        self.assertEqual(shown.count("check: plan:"), len(check.STEPS))
