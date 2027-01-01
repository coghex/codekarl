"""S3: check levels, planned selection and manual full checks."""

import contextlib
import io
import itertools
import subprocess
import sys
import tempfile
import tomllib
import unittest
from collections.abc import Sequence
from pathlib import Path
from typing import IO
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import chatfix
import check
from check_fix import (
    ALL,
    OWNER_ONLY_STEPS,
    REPO,
    RUST_STEPS,
    UNITTEST_STEPS,
    VULKAN_OPTIONAL_STEPS,
    CheckFixture,
    clean_environment,
)


def _filesystem_economy_spec(root: Path = REPO) -> tuple[tuple[str, ...], tuple[str, ...]]:
    """Independently discover on-disk `crates/economy*` directories and non-support package names."""
    crates = root / "crates"
    if not crates.is_dir():
        return (), ()
    names = sorted(
        (
            entry.name
            for entry in crates.iterdir()
            if entry.is_dir()
            and (
                entry.name == "economy"
                or (entry.name.startswith("economy-") and len(entry.name) > len("economy-"))
            )
            and (entry / "Cargo.toml").is_file()
        ),
        key=lambda name: name.encode("utf-8"),
    )
    dirs = tuple(f"crates/{name}/" for name in names)
    packages = tuple(
        str(
            tomllib.loads((root / directory / "Cargo.toml").read_text(encoding="utf-8"))["package"][
                "name"
            ]
        )
        for directory in dirs
        if directory != "crates/economy-test-support/"
    )
    return dirs, packages


class Levels(CheckFixture):
    def test_01_levels_select_the_exact_steps_in_order(self) -> None:
        self.assertEqual(check.select("quick"), ["fmt", "ruff", "shellcheck", "file-sizes"])
        self.assertEqual(
            check.select("fast"),
            [
                "doctor",
                "doctor.graphics",
                "fmt",
                "ruff",
                "shellcheck",
                "file-sizes",
                "clippy",
                "doc",
                *(
                    name
                    for name in RUST_STEPS
                    if name not in (*VULKAN_OPTIONAL_STEPS, *OWNER_ONLY_STEPS)
                ),
                *UNITTEST_STEPS,
                "mypy",
                "chat-ci",
            ],
        )
        self.assertEqual(
            check.select("full"),
            [
                "doctor",
                "doctor.graphics",
                "fmt",
                "ruff",
                "shellcheck",
                "file-sizes",
                "clippy",
                "doc",
                *(
                    name
                    for name in RUST_STEPS
                    if name not in (*VULKAN_OPTIONAL_STEPS, *OWNER_ONLY_STEPS)
                ),
                *UNITTEST_STEPS,
                "mypy",
                "chat-ci",
            ],
        )
        by_name = {step.name: step for step in check.STEPS}
        # The Vulkan GPU and window groups are in no level: optional, run only when named, exactly as `metal.scale` is. So are the
        # two owner-only groups (CK-513): the full level no longer runs them.
        for name in (*VULKAN_OPTIONAL_STEPS, *OWNER_ONLY_STEPS):
            self.assertEqual((by_name[name].category, by_name[name].levels), ("optional", ()), name)
        self.assertEqual(by_name["fmt"].commands(), [["cargo", "fmt", "--all", "--", "--check"]])
        self.assertIs(by_name["clippy"].action, check.check_clippy)
        self.assertEqual(
            check.CLIPPY_COMMAND,
            (
                "cargo",
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--locked",
                "--keep-going",
                "--quiet",
                "--color",
                "never",
                "--message-format=json",
                "--",
                "-D",
                "warnings",
            ),
        )
        self.assertEqual(
            by_name["doc"].commands(),
            [["cargo", "doc", "--workspace", "--no-deps", "--all-features", "--locked"]],
        )
        flags = ["--all-features", "--locked"]
        self.assertEqual(
            by_name["rust.core"].commands(),
            [
                [
                    "cargo",
                    "test",
                    "-p",
                    "ck-log",
                    "-p",
                    "ck-lua",
                    "-p",
                    "ck-runtime",
                    "-p",
                    "ck-window",
                    *flags,
                ]
            ],
        )
        self.assertEqual(
            by_name["economy.core"].commands(),
            [
                *(
                    ["cargo", "test", "-p", package, *flags]
                    for package in _filesystem_economy_spec()[1]
                ),
                ["cargo", "test", "-p", "ck-characters", *flags],
                *(
                    ["cargo", "test", "-p", package, "--doc", *flags]
                    for package in _filesystem_economy_spec()[1]
                ),
            ],
        )
        self.assertEqual(
            by_name["economy.core"].paths,
            (
                *_filesystem_economy_spec()[0],
                "crates/characters/",
                "assets/game/peoples.toml",
                "assets/game/genetics/",
                "assets/game/personality.toml",
                "assets/game/events/",
                "assets/game/lifecycle/",
                "assets/game/economy.toml",
                "assets/game/causes.toml",
                "assets/game/diseases.toml",
                "assets/game/weather.toml",
                "assets/scenarios/ireland-768/economy.toml",
            ),
        )
        self.assertEqual(by_name["economy.core"].needs, "plain")
        self.assertEqual(
            by_name["rust.app"].commands(),
            [
                [
                    "cargo",
                    "test",
                    "-p",
                    "codekarl",
                    "--lib",
                    "--bin",
                    "codekarl",
                    # The headless economy soak's binary: a thin `main` over the library, whose tests run with it.
                    "--bin",
                    "economy-soak",
                    "--bin",
                    "travel-times",
                    "--bin",
                    "sim-bench",
                    "--bin",
                    "weather-trial",
                    "--bin",
                    "colour-sheet-data",
                    "--test",
                    "cli_spec_unit",
                    "--test",
                    "lua_vms",
                    "--test",
                    "modes",
                    "--test",
                    "ore_export",
                    "--test",
                    "render",
                    "--test",
                    "runtime",
                    "--test",
                    "signals",
                    "--test",
                    "source_guard",
                    "--test",
                    "ui_pointer_streams",
                    *flags,
                ],
                [
                    "cargo",
                    "test",
                    "-p",
                    "codekarl",
                    "--test",
                    "cli_spec",
                    *flags,
                    "--",
                    "--set",
                    "plain",
                ],
                # CK-131: the application is a library now, with doctests (Cargo refuses `--doc` beside other
                # target selectors).
                ["cargo", "test", "-p", "codekarl", "--doc", *flags],
            ],
        )
        # CK-44: the application is also tested without its `metal` feature.
        self.assertEqual(
            by_name["rust.app-default"].commands(),
            [
                ["cargo", "test", "-p", "codekarl", "--all-targets", "--no-run", "--locked"],
                [
                    "cargo",
                    "test",
                    "-p",
                    "codekarl",
                    "--lib",
                    "--test",
                    "modes",
                    "--test",
                    "runtime",
                    "--locked",
                    "--",
                    *check.APP_DEFAULT_TESTS,
                ],
                ["cargo", "test", "-p", "codekarl", "--test", "cli_spec", "--locked"],
                # CK-162: the `vulkan` feature alone compiles (every target, none run).
                [
                    "cargo",
                    "check",
                    "-p",
                    "codekarl",
                    "--no-default-features",
                    "--features",
                    "vulkan",
                    "--all-targets",
                    "--locked",
                ],
            ],
        )
        self.assertEqual(by_name["rust.app-default"].levels, ("fast", "full"))
        self.assertFalse(by_name["rust.app-default"].full_spec)
        self.assertFalse(by_name["rust.app-default"].analyze)
        self.assertEqual(
            by_name["metal.gpu"].commands(),
            [
                [
                    "cargo",
                    "test",
                    "-p",
                    "ck-gpu-metal",
                    "--lib",
                    "--test",
                    "gpu_probe",
                    "--test",
                    "textures",
                    "--test",
                    "shader_debug",
                    *flags,
                ],
                ["cargo", "test", "-p", "ck-gpu-metal", "--doc", *flags],
                [
                    "cargo",
                    "test",
                    "-p",
                    "ck-gpu-metal",
                    "--test",
                    "presenter",
                    *flags,
                    "--",
                    "--set",
                    "gpu",
                ],
            ],
        )
        self.assertEqual(
            by_name["app.metal-gpu"].commands(),
            [
                [
                    "cargo",
                    "test",
                    "-p",
                    "codekarl",
                    "--test",
                    "cli_spec",
                    *flags,
                    "--",
                    "--set",
                    "gpu",
                ]
            ],
        )
        self.assertEqual(
            by_name["native.window"].commands(),
            [["cargo", "test", "-p", "ck-window-cocoa", *flags]],
        )
        self.assertEqual(
            by_name["app.native-window"].commands(),
            [["cargo", "test", "-p", "codekarl", "--test", "windowed", *flags]],
        )
        self.assertEqual(
            by_name["render2d.metal-window"].commands(),
            [
                [
                    "cargo",
                    "test",
                    "-p",
                    "ck-render-2d",
                    "--test",
                    "metal_window",
                    "--test",
                    "metal_group_readback",
                    *flags,
                ]
            ],
        )
        # CK-142: the presenter's windowed cases, one group per set (the old `--set window` is an error now).
        for name in ("window-core", "window-scene", "window-compat", "window-instanced"):
            self.assertEqual(
                by_name[f"metal.{name}"].commands(),
                [
                    [
                        "cargo",
                        "test",
                        "-p",
                        "ck-gpu-metal",
                        "--test",
                        "presenter",
                        *flags,
                        "--",
                        "--set",
                        name,
                    ],
                ],
                name,
            )
        # CK-78: the GLFW backend's two groups, and its graphics doctor.
        self.assertEqual(
            by_name["glfw.core"].commands(),
            [
                ["cargo", "test", "-p", "ck-window-glfw", "--lib", *flags],
                ["cargo", "test", "-p", "ck-window-glfw", "--doc", *flags],
            ],
        )
        self.assertEqual(
            by_name["glfw.window"].commands(),
            [["cargo", "test", "-p", "ck-window-glfw", "--test", "window_glfw", *flags]],
        )
        self.assertEqual(
            (by_name["glfw.window"].needs, by_name["glfw.core"].needs), ("window", "plain")
        )
        self.assertEqual(
            by_name["glfw.window"].paths,
            ("crates/window-glfw/",),
        )
        # CK-79: the Vulkan presenter's two groups, each selected only by the crate's own paths.
        self.assertEqual(
            by_name["vulkan.gpu"].commands(),
            [
                ["cargo", "test", "-p", "ck-gpu-vulkan", "--lib", *flags],
                ["cargo", "test", "-p", "ck-gpu-vulkan", "--doc", *flags],
                ["cargo", "test", "-p", "ck-gpu-vulkan", "--test", "gpu", *flags],
            ],
        )
        # CK-84: the two hook-isolation guards are their own plain groups.
        self.assertEqual(
            by_name["metal.isolation"].commands(),
            [["cargo", "test", "-p", "ck-gpu-metal", "--test", "hook_isolation", *flags]],
        )
        self.assertEqual(
            by_name["vulkan.isolation"].commands(),
            [["cargo", "test", "-p", "ck-gpu-vulkan", "--test", "hook_isolation", *flags]],
        )
        self.assertEqual(
            (by_name["metal.isolation"].needs, by_name["vulkan.isolation"].needs),
            ("plain", "plain"),
        )
        self.assertEqual(
            by_name["vulkan.window"].commands(),
            [["cargo", "test", "-p", "ck-gpu-vulkan", "--test", "window", *flags]],
        )
        self.assertEqual(
            (by_name["vulkan.gpu"].needs, by_name["vulkan.window"].needs), ("gpu", "window")
        )
        self.assertEqual(
            by_name["vulkan.gpu"].paths,
            ("crates/gpu-vulkan/",),
        )
        self.assertEqual(
            by_name["vulkan.window"].paths,
            ("crates/gpu-vulkan/",),
        )
        # CK-80: the application's glfw-vulkan path, a window group selected only by its own files.
        self.assertEqual(
            by_name["vulkan.app"].commands(),
            [["cargo", "test", "-p", "codekarl", "--test", "vulkan_app", *flags]],
        )
        self.assertEqual(by_name["vulkan.app"].needs, "window")
        self.assertEqual(
            by_name["vulkan.app"].paths,
            (
                "apps/codekarl/Cargo.toml",  # CK-99: carries the `vulkan` feature's wiring
                "apps/codekarl/build.rs",
                "apps/codekarl/src/vulkan.rs",
                "apps/codekarl/src/vulkan/",
                "apps/codekarl/tests/native/",  # CK-159: its native source
                "apps/codekarl/tests/support/map_modes.rs",  # CK-231: the map modes' window witness
                "apps/codekarl/tests/vulkan_app.rs",
                "apps/codekarl/tests/vulkan_app/",
            ),
        )
        self.assertEqual(by_name["doctor.graphics"].category, "affected")
        self.assertEqual(by_name["doctor"].category, "floor")
        self.assertNotIn("test", by_name)  # CK-77: the one `cargo test` became per-unit groups
        self.assertNotIn("test-default", by_name)
        self.assertEqual(by_name["mypy"].commands(), [[check.hub_tool("mypy")]])  # S7a
        self.assertNotIn("unittest", by_name)  # CK-36: the single step became bounded groups
        for group, modules in check.UNITTEST_GROUPS:
            self.assertEqual(
                by_name[f"unittest-{group}"].commands(),
                [
                    [
                        check.hub_tool("python")
                        if module in {"test_map_weather", "test_map_backdrop", "test_map_materials"}
                        else sys.executable,
                        "-m",
                        "unittest",
                        "discover",
                        "-s",
                        "tests",
                        "-b",
                        "-p",
                        f"{module}.py",
                    ]
                    for module in modules
                ],
            )
        self.assertEqual(
            by_name["chat-ci"].commands(), [[sys.executable, "tools/chat/install.py", "ci"]]
        )
        self.assertNotIn("build", by_name)  # Phase B: no separate cargo build step ...
        self.assertNotIn("probes", by_name)  # ... and no Python executable probes

    def test_01c_economy_crates_are_discovered_from_disk_and_test_support_runs_no_tests(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # Only `crates/economy` is a workspace member; valid unlisted crates on disk still count.
            (root / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["crates/economy"]\n', encoding="utf-8"
            )
            for directory, pkg_name in (
                ("economy", "ck-economy"),
                ("economy-example", "ck-economy-example"),
                ("economy-test-support", "ck-economy-test-support"),
                ("economy-unlisted", "ck-economy-unlisted"),
                ("economy-world", "ck-economy-world"),
                ("economyfoo", "ck-economyfoo"),
            ):
                crate = root / "crates" / directory
                crate.mkdir(parents=True)
                (crate / "Cargo.toml").write_text(
                    f'[package]\nname = "{pkg_name}"\nversion = "0.1.0"\n',
                    encoding="utf-8",
                )
            (root / "crates" / "economy-").mkdir()
            (root / "crates" / "economy-" / "Cargo.toml").write_text(
                '[package]\nname = "ck-economy-dash"\n', encoding="utf-8"
            )
            (root / "crates" / "economy-empty").mkdir()

            expected_dirs, expected_packages = _filesystem_economy_spec(root)
            self.assertEqual(
                expected_dirs,
                (
                    "crates/economy/",
                    "crates/economy-example/",
                    "crates/economy-test-support/",
                    "crates/economy-unlisted/",
                    "crates/economy-world/",
                ),
            )
            self.assertEqual(
                expected_packages,
                ("ck-economy", "ck-economy-example", "ck-economy-unlisted", "ck-economy-world"),
            )
            self.assertEqual(check.economy_crate_dirs(root), expected_dirs)
            self.assertEqual(check.economy_test_packages(root), expected_packages)
            by_name = {step.name: step for step in check.build_steps(root)}
            flags = ("--all-features", "--locked")
            self.assertEqual(
                by_name["economy.core"].commands(),
                [
                    ["cargo", "test", "-p", "ck-economy", *flags],
                    ["cargo", "test", "-p", "ck-economy-example", *flags],
                    ["cargo", "test", "-p", "ck-economy-unlisted", *flags],
                    ["cargo", "test", "-p", "ck-economy-world", *flags],
                    ["cargo", "test", "-p", "ck-characters", *flags],
                    ["cargo", "test", "-p", "ck-economy", "--doc", *flags],
                    ["cargo", "test", "-p", "ck-economy-example", "--doc", *flags],
                    ["cargo", "test", "-p", "ck-economy-unlisted", "--doc", *flags],
                    ["cargo", "test", "-p", "ck-economy-world", "--doc", *flags],
                ],
            )
            for group in (
                "economy.core",
                "methods.year",
                "rust.app",
                "rust.app-default",
                "unittest-catalog",
            ):
                self.assertIn("crates/economy-example/", by_name[group].paths, group)
                self.assertIn("crates/economy-unlisted/", by_name[group].paths, group)
                self.assertIn("crates/economy-test-support/", by_name[group].paths, group)
                self.assertNotIn("crates/economyfoo/", by_name[group].paths, group)
                self.assertNotIn("crates/economy-/", by_name[group].paths, group)

    def test_01a_each_selected_step_runs_once_in_order_without_running_cargo(self) -> None:
        for level in ALL:
            with self.subTest(level), mock.patch.object(check, "run") as run:
                with (
                    mock.patch.object(check, "doctor") as doctor,
                    mock.patch.object(check, "graphics_doctor") as graphics,
                    # The discovery reads the tracked files; nothing here depends on the hub's tools.
                    mock.patch.object(check, "capture", return_value="tools/bootstrap\n"),
                    mock.patch.object(check, "hub_tool", return_value=sys.executable),
                ):
                    check.checks(self.hub, level)
                self.assertEqual(doctor.call_count, 0 if level == "quick" else 1)
                self.assertEqual(graphics.call_count, 0 if level == "quick" else 1)
                names = [
                    "clippy" if call.args[0] == check.CLIPPY_COMMAND else call.kwargs["step"].name
                    for call in run.call_args_list
                ]
                expected = [
                    n
                    for n in check.select(level)
                    if n not in {"file-sizes", "doctor", "doctor.graphics", "ruff"}
                ]
                # a step with several commands (a unittest group) runs them one after another
                steps = [name for name, _calls in itertools.groupby(names) if name != "ruff"]
                self.assertEqual(steps, expected)
                self.assertEqual(names.count("ruff"), 2)  # check and format --check

    def test_01b_the_run_prints_its_recipe_header_for_the_batch_gate(self) -> None:
        # CK-38: the batch gate reads the watchdog and the steps from the run's own log.
        for level, watchdog in (("fast", 123.0), ("full", 2700.0)):
            with self.subTest(level):
                steps = self.step_source("pass", name="probe", levels=(level,))
                result = self.driver(steps, level, watchdog=watchdog)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                lines = result.stdout.splitlines()
                self.assertEqual(
                    lines[0], f"check: recipe {level}; watchdog {watchdog:g} s; steps probe"
                )
                self.assertIn("check: step probe took ", result.stdout)
                self.assertTrue(lines[-1].endswith("=> PASS"), lines[-1])
        header = f"check: recipe full; watchdog {check.WATCHDOG:g} s; steps {','.join(check.select('full'))}"
        with mock.patch.object(check, "checks"), contextlib.redirect_stdout(io.StringIO()) as out:
            check.execute(self.copy, self.hub, "full")
        self.assertEqual(out.getvalue().splitlines()[0], header)

    def test_clippy_preserves_partial_output_on_timeout(self) -> None:
        incomplete = '{"reason":"compiler-message"'
        progress = "cargo output before timeout\n"

        def time_out(
            command: Sequence[str], *, cwd: Path, stdout: IO[str], stderr: IO[str]
        ) -> None:
            self.assertEqual(command, check.CLIPPY_COMMAND)
            self.assertEqual(cwd, self.copy.resolve())
            stdout.write(incomplete)
            stderr.write(progress)
            raise check.StepTimeout("clippy", 10.0, 10.0)

        with (
            mock.patch.object(check, "run", side_effect=time_out),
            contextlib.redirect_stdout(io.StringIO()) as output,
            contextlib.redirect_stderr(io.StringIO()) as errors,
            self.assertRaises(check.StepTimeout),
        ):
            check.check_clippy(self.copy)
        self.assertEqual(output.getvalue(), incomplete)
        self.assertEqual(errors.getvalue(), progress)

    def test_02_output_is_quiet_when_passing_and_full_when_failing(self) -> None:
        tests = self.copy / "tests"
        tests.mkdir()
        (tests / "test_fixture.py").write_text(
            "import unittest\n\n\nclass Fixture(unittest.TestCase):\n"
            "    def test_quiet_name(self):\n        print('stdout of a passing test')\n"
        )
        unit = "[check.unittest_step('fixture', ('test_fixture',))]"
        passing = self.driver(unit, "fast", env=clean_environment())
        self.assertEqual(passing.returncode, 0, passing.stderr)
        self.assertNotIn("test_quiet_name", passing.stdout + passing.stderr)
        self.assertNotIn("stdout of a passing test", passing.stdout + passing.stderr)
        self.assertIn("-s tests -b", passing.stdout)
        self.assertNotIn(" -v", passing.stdout)
        self.assertIn("check fast: unittest-fixture ok => PASS", passing.stdout)
        (tests / "test_fixture.py").write_text(
            "import unittest\n\n\nclass Fixture(unittest.TestCase):\n"
            "    def test_loud_failure(self):\n        print('captured output')\n"
            "        self.fail('the assertion text')\n"
        )
        failing = self.driver(unit, "fast", env=clean_environment())
        self.assertEqual(failing.returncode, 1)
        shown = failing.stdout + failing.stderr
        for text in ("test_loud_failure", "the assertion text", "captured output"):
            self.assertIn(text, shown)
        self.assertIn("check fast: unittest-fixture FAILED => FAIL", failing.stdout)

    def test_02b_a_passing_suite_prints_no_nested_suite_summaries(self) -> None:
        # Tests that run sub-suites (the staged chat fixtures) must capture them: only the outer
        # `Ran N tests` summary may appear in a passing run.
        result = subprocess.run(
            [
                sys.executable,
                "-m",
                "unittest",
                "discover",
                "-s",
                "tests",
                "-b",
                "-p",
                "test_chat_ci.py",
            ],
            check=False,
            cwd=REPO,
            env=clean_environment(),
            capture_output=True,
            text=True,
            timeout=300,
        )
        self.assertEqual(result.returncode, 0, result.stderr[-2000:])
        self.assertEqual(result.stdout, "")
        self.assertEqual(result.stderr.count("Ran "), 1, result.stderr[-2000:])

    def test_02c_a_failing_nested_suite_shows_its_failure_output_in_full(self) -> None:
        quiet = chatfix.quiet_run(subprocess.run)
        failing = [
            sys.executable,
            "-c",
            "import sys; print('NESTED STDOUT'); print('NESTED FAILURE DIAGNOSTIC', file=sys.stderr);"
            " sys.exit(3)",
        ]
        passing = [
            sys.executable,
            "-c",
            "import sys; print('quiet'); print('quiet', file=sys.stderr)",
        ]
        for label, kwargs in (("exit code", {}), ("check=True", {"check": True})):
            with self.subTest(label):
                out, err = io.StringIO(), io.StringIO()
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                    if kwargs:
                        with self.assertRaises(subprocess.CalledProcessError):
                            quiet(failing, **kwargs)
                    else:
                        self.assertEqual(quiet(failing).returncode, 3)
                self.assertIn("NESTED STDOUT", out.getvalue())
                self.assertIn("NESTED FAILURE DIAGNOSTIC", err.getvalue())
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            self.assertEqual(quiet(passing).returncode, 0)
        self.assertEqual((out.getvalue(), err.getvalue()), ("", ""))
        # A caller that routes any stream itself keeps full control of them: capturing on top of
        # stdout=, stderr= or capture_output= would raise ValueError.
        routed = quiet(passing, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.assertEqual(sorted(routed.stdout.split()), ["quiet", "quiet"])
        only_stderr = quiet(passing, stderr=subprocess.DEVNULL)
        self.assertEqual(only_stderr.returncode, 0)
        only_stdout = quiet(passing, stdout=subprocess.DEVNULL)
        self.assertEqual(only_stdout.returncode, 0)
        explicit = quiet(passing, capture_output=True, text=True)
        self.assertEqual(sorted(explicit.stdout.split()), ["quiet"])

    def test_02a_the_summary_names_every_step_and_the_ones_not_run(self) -> None:
        steps = (
            "[Step('one', ('full',), lambda: [[sys.executable, '-c', 'pass']]),"
            " Step('two', ('full',), lambda: [[sys.executable, '-c', 'raise SystemExit(3)']]),"
            " Step('three', ('full',), lambda: [[sys.executable, '-c', 'pass']])]"
        )
        result = self.driver(steps, "full", env=clean_environment())
        self.assertEqual(result.returncode, 1)
        self.assertIn("check full: one ok, two FAILED, three not run => FAIL", result.stdout)


if __name__ == "__main__":
    unittest.main()
