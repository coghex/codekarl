"""S3: spawn environment, hub markers, orphaned slot ordering and real toolchain runs."""

import ast
import contextlib
import inspect
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from collections.abc import Iterator
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import environment
from check_fix import (
    REAL_CHECK_ARGUMENTS,
    REPO,
    SCRATCH,
    TOOLCHAIN_INPUTS,
    CheckFixture,
    alive,
    clean_environment,
    descendants,
    observe_orphaned_slot,
    slot_free,
    write_hub_marker,
)


class SpawnEnvironment(CheckFixture):
    """Batch CI runs the whole suite with CK_CI_LOCK_FD, CK_CHAT_INPUTS and CK_REQUIRE_FULL_SPEC
    inherited. A test that spawns Python (a driver or check.py) must therefore build its environment
    with clean_environment(); a missing one failed 25 tests only in batch CI."""

    def test_every_python_spawn_in_this_module_builds_its_environment_with_clean_environment(
        self,
    ) -> None:
        tests_dir = Path(__file__).resolve().parent
        check_files = [
            tests_dir / name
            for name in (
                "check_fix.py",
                "test_check.py",
                "test_check_steps.py",
                "test_check_slots.py",
                "test_check_watchdog.py",
                "test_check_watchdog_signals.py",
                "test_check_env.py",
            )
        ]
        spawns: list[tuple[str, bool]] = []
        for path in check_files:
            module = path.read_text()
            for node in ast.walk(ast.parse(module)):
                if not (
                    isinstance(node, ast.Call)
                    and isinstance(node.func, ast.Attribute)
                    and node.func.attr in ("Popen", "run", "check_output", "check_call", "call")
                    and isinstance(node.func.value, ast.Name)
                    and node.func.value.id == "subprocess"
                    and node.args
                    and isinstance(node.args[0], ast.List)
                    and "sys.executable" in (ast.get_source_segment(module, node.args[0]) or "")
                ):
                    continue
                env = next((kw.value for kw in node.keywords if kw.arg == "env"), None)
                ok = env is not None and "clean_environment" in (
                    ast.get_source_segment(module, env) or ""
                )
                spawns.append((f"{path.name}:{node.lineno}", ok))
        self.assertGreater(len(spawns), 5)  # the scan finds the split check suite's spawns
        self.assertEqual(
            [loc for loc, ok in spawns if not ok], [], "spawns without clean_environment()"
        )

    def test_the_driver_ignores_the_batch_variables_it_inherits(self) -> None:
        inherited = {
            "CK_CI_LOCK_FD": "9",
            "CK_CHAT_INPUTS": "/nonexistent/record",
            "CK_REQUIRE_FULL_SPEC": "1",
        }
        steps = (
            "[Step('probe', ('fast',), action=lambda: print('SEEN', sorted(k for k in os.environ"
            " if k in ('CK_CI_LOCK_FD', 'CK_CHAT_INPUTS', 'CK_REQUIRE_FULL_SPEC'))))]"
        )
        with mock.patch.dict(os.environ, inherited):
            result = self.driver(steps, "fast", prelude="import os")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("SEEN []", result.stdout)

    def test_cargo_incremental_policy_by_execution_mode(self) -> None:
        steps = (
            "[Step('probe', ('quick', 'fast', 'planned', 'full'), "
            "lambda: [[sys.executable, '-c', "
            "\"import os; print('INC=' + repr(os.environ.get('CARGO_INCREMENTAL')))\"]])]"
        )
        for level, expected in (
            ("full", "INC='0'"),
            ("planned", "INC='0'"),
            ("fast", "INC='1'"),
            ("quick", "INC='1'"),
        ):
            with self.subTest(level=level, inherited="1"):
                result = self.driver(
                    steps,
                    level,
                    prelude="import os",
                    env=clean_environment(CARGO_INCREMENTAL="1"),
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(expected, result.stdout)
        for level, expected in (
            ("full", "INC='0'"),
            ("fast", "INC=None"),
        ):
            with self.subTest(level=level, inherited=None):
                result = self.driver(steps, level, prelude="import os", env=clean_environment())
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(expected, result.stdout)


class HubMarker(unittest.TestCase):
    """CK-37: the real-toolchain fixture's `.ck-hub` marker is written from the hub the source copy
    resolves to, so it works from a worker copy (which has a marker) and from the root (which is the
    hub and has none)."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="ck-hub-marker-")
        self.addCleanup(self.temp.cleanup)
        self.base = Path(os.path.realpath(self.temp.name))
        self.copy = self.base / "copy"
        self.copy.mkdir()

    def test_01_a_root_shaped_source_without_a_marker_gets_a_marker_naming_the_source(self) -> None:
        source = self.base / "root"
        source.mkdir()
        self.assertFalse((source / ".ck-hub").exists())
        write_hub_marker(source, self.copy)
        self.assertEqual((self.copy / ".ck-hub").read_text().strip(), str(source))

    def test_02_a_worker_shaped_source_passes_its_hub_through(self) -> None:
        hub = self.base / "hub"
        hub.mkdir()
        source = self.base / "worker"
        source.mkdir()
        (source / ".ck-hub").write_text(f"{hub}\n")
        write_hub_marker(source, self.copy)
        self.assertEqual((self.copy / ".ck-hub").read_text().strip(), str(hub))

    def test_03_the_marker_names_the_hub_the_source_resolves_to(self) -> None:
        for source in (REPO, self.base):
            with self.subTest(source=source):
                write_hub_marker(source, self.copy)
                self.assertEqual(
                    Path((self.copy / ".ck-hub").read_text().strip()), environment.hub_for(source)
                )


class OrphanedSlotObservationOrder(unittest.TestCase):
    """CK-316: the order in which test 7 observes the slot and the orphans, with no real toolchain.

    A fake clock: each observation takes the next tick, so a test says what is true at which
    observation, and the helper's order decides which tick each of the two sees.
    """

    def clock(self) -> Iterator[int]:
        return iter(range(100))

    def test_a_normal_exit_between_the_two_observations_is_not_a_violation(self) -> None:
        # The process lives and holds the slot at tick 0 and has exited, releasing it, by tick 1.
        ticks = self.clock()
        violation, finished = observe_orphaned_slot(
            lambda: next(ticks) >= 1, lambda: [1447] if next(ticks) < 1 else []
        )
        self.assertEqual(violation, [], "slot first: held at tick 0, then no process at tick 1")
        self.assertFalse(finished, "the next observation sees the free slot and ends")
        # The same timeline observed in the old order (processes first) is the false failure.
        ticks = self.clock()
        living = [1447] if next(ticks) < 1 else []
        free = next(ticks) >= 1
        self.assertEqual((living, free), ([1447], True), "what the old order reported")

    def test_a_slot_free_while_the_same_process_stays_alive_is_a_violation(self) -> None:
        violation, finished = observe_orphaned_slot(lambda: True, lambda: [1447])
        self.assertEqual(violation, [1447])
        self.assertFalse(finished)

    def test_a_held_slot_and_a_living_process_is_neither_a_violation_nor_the_end(self) -> None:
        self.assertEqual(observe_orphaned_slot(lambda: False, lambda: [1447]), ([], False))

    def test_a_free_slot_and_no_process_ends_the_wait(self) -> None:
        self.assertEqual(observe_orphaned_slot(lambda: True, list), ([], True))

    def test_the_real_loop_uses_the_helper_in_that_order(self) -> None:
        source = inspect.getsource(
            RealToolchain.test_07_sigkill_of_check_py_leaves_the_slot_held_by_the_real_toolchain
        )
        self.assertIn("observe_orphaned_slot(", source)
        self.assertNotIn("if living:", source, "the old in-loop decision is gone")


class RealToolchain(unittest.TestCase):
    """Test 7: the real Cargo recipe on a disposable copy, interrupted with SIGKILL."""

    def kill_during_a_cargo_step(self) -> tuple[Path, set[int]]:
        """Start a real planned check (the focus-free `rust.core` group) on a disposable copy and
        SIGKILL check.py while a real Cargo step is compiling. Returns (copy, orphans still alive)."""
        temp = tempfile.TemporaryDirectory(prefix="ck-check-real-")
        self.addCleanup(temp.cleanup)
        copy = Path(os.path.realpath(temp.name)) / "copy"
        copy.mkdir()
        # Only what the toolchain recipe needs: no docs/ and no top-level *.md (ordinary
        # documentation is not a test input, CK-33).
        for name in TOOLCHAIN_INPUTS:
            if name == "assets":
                (copy / "assets/game").mkdir(parents=True)
                for data in (
                    "weather.toml",
                    "causes.toml",
                    "diseases.toml",
                    "economy.toml",
                    "travel.toml",
                ):
                    shutil.copy2(REPO / "assets/game" / data, copy / "assets/game" / data)
                continue
            if name == ".ck-hub":  # only worker copies have a marker; the root is the hub
                write_hub_marker(REPO, copy)
                continue
            source = REPO / name
            if source.is_dir():
                shutil.copytree(source, copy / name, ignore=SCRATCH)
            else:
                shutil.copy2(source, copy / name)
        self.assertTrue((copy / ".ck-hub").exists())
        # ShellCheck discovery reads the tracked files, so the copy is a (never recorded) repository.
        for arguments in (["init"], ["add", "--recursive", "."]):
            subprocess.run(
                ["pijul", *arguments],
                cwd=copy,
                env=clean_environment(),
                check=True,
                capture_output=True,
            )
        self.assertEqual(
            sorted(path.name for path in copy.iterdir()),
            sorted([*TOOLCHAIN_INPUTS, ".pijul"]),
            "copy inputs",
        )
        process = subprocess.Popen(
            [sys.executable, str(copy / "tools/check.py"), *REAL_CHECK_ARGUMENTS],
            cwd=copy,
            # No ssh-agent: a SIGKILLed check.py could not clean one up.
            env=clean_environment(CK_SIGNING_ACTIVE=(copy / ".ck-hub").read_text().strip()),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        seen: dict[int, str] = {}

        def cleanup() -> None:
            for pid in [*list(seen), process.pid]:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, signal.SIGKILL)

        self.addCleanup(cleanup)
        deadline = time.monotonic() + 600
        while time.monotonic() < deadline:
            self.assertIsNone(process.poll(), "check.py ended before a Cargo step compiled")
            found = descendants(process.pid)
            # A real Cargo build or test step (never clippy): a `cargo test|build` process with rustc
            # compiling a crate, or a test binary running from the slot directory.
            building = any(
                Path(command.split()[0]).name == "cargo"
                and command.split()[1:2] in (["test"], ["build"])
                for command in found.values()
            )
            if building and any(
                (Path(command.split()[0]).name == "rustc" and "--crate-name" in command)
                or "/target/ck-full/0/debug/deps/" in command.split()[0]
                for command in found.values()
            ):
                seen.update(found)
                break
            time.sleep(0.02)
        else:
            self.fail("no Cargo build or test step reached rustc or a test binary")
        os.kill(process.pid, signal.SIGKILL)
        process.wait()
        return copy, {pid for pid in seen if alive(pid)}

    def test_07_sigkill_of_check_py_leaves_the_slot_held_by_the_real_toolchain(self) -> None:
        for _ in range(5):  # the toolchain can finish between detection and the kill
            copy, orphans = self.kill_during_a_cargo_step()
            if orphans:
                break
        self.assertTrue(orphans, "the Cargo descendants always died with check.py")
        base = copy / "target/ck-full"
        # Orphaned descendants keep slot 0 held (they inherited its descriptor): the refusal is
        # the nonblocking flock, and a new real manual run takes slot 1.
        self.assertFalse(slot_free(base / "0.lock"))
        self.assertEqual(self.slot_of_a_manual_run(copy), 1)
        # Slot 0 stays held for as long as any orphaned process lives, then is free again.
        deadline = time.monotonic() + 600
        while True:
            violation, finished = observe_orphaned_slot(
                lambda: slot_free(base / "0.lock"),
                lambda: [pid for pid in orphans if alive(pid)],
            )
            self.assertFalse(violation, f"slot 0 was free while {violation} lived")
            if finished:
                break
            self.assertLess(time.monotonic(), deadline, "the orphaned toolchain never exited")
            time.sleep(0.05)
        self.assertEqual(self.slot_of_a_manual_run(copy), 0)  # a later run reuses slot 0

    def slot_of_a_manual_run(self, copy: Path) -> int:
        """Start a real manual planned check.py on the copy, read the slot it announces, then
        SIGTERM it (it kills and reaps its step group before releasing the slot)."""
        process = subprocess.Popen(
            [sys.executable, str(copy / "tools/check.py"), *REAL_CHECK_ARGUMENTS],
            cwd=copy,
            env=clean_environment(),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        try:
            assert process.stdout is not None
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                line = process.stdout.readline()
                if line.startswith("check: build slot "):
                    return int(line.split()[3])
                if not line and process.poll() is not None:
                    break
            self.fail("the manual run never announced a build slot")
        finally:
            process.send_signal(signal.SIGTERM)
            try:
                process.communicate(timeout=120)
            except subprocess.TimeoutExpired:
                process.kill()
                process.communicate()


if __name__ == "__main__":
    unittest.main()
