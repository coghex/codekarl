"""S3: project locks, build directory isolation, PID files and build slots."""

import contextlib
import fcntl
import inspect
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import textwrap
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import check
from check_fix import (
    ALL,
    ANALYZER_STEPS,
    FULL_SPEC_STEPS,
    TOOLS,
    CheckFixture,
    clean_environment,
    process_state,
    slot_free,
    wait_for_pids,
)
from gate import locks


class Locks(CheckFixture):
    def test_03_a_manual_full_check_ignores_a_batch_holding_ci_lock(self) -> None:
        record = self.hub / ".pipeline/checkpoints/leak.chat-inputs.json"
        steps = (
            "[Step('chat-ci', ('full',), lambda: [[sys.executable, '-c', "
            '\'import os; p = os.environ.get("CK_CHAT_INPUTS"); '
            'open(p, "w").write("x") if p else None; print("ran")\']])]'
        )
        before = self.listing()
        with locks.ci(self.hub):
            started = time.monotonic()
            result = self.driver(steps, "full", env=clean_environment(CK_CHAT_INPUTS=str(record)))
            elapsed = time.monotonic() - started
            # A second batch prepare is still rejected while the first holds the slot.
            with (
                self.assertRaisesRegex(RuntimeError, "Already running"),
                locks.ci(self.hub),
            ):
                pass
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertLess(elapsed, 20)
        self.assertIn("ran", result.stdout)
        self.assertFalse(record.exists())
        self.assertEqual(self.listing(), before)
        self.assertIn("check full: chat-ci ok => PASS", result.stdout)
        self.assertIn("check: manual run; project lock held: none", result.stdout)

    def test_03a_manual_runs_never_hold_or_wait_for_ci_lock(self) -> None:
        steps = self.step_source("pass", levels=ALL)
        for level in ALL:
            with self.subTest(level):
                result = self.driver(steps, level, env=clean_environment())
                self.assertEqual(result.returncode, 0, result.stderr)
        # Nothing the runs left behind keeps the slot: a batch can take it at once.
        with locks.ci(self.hub):
            pass

    def test_04_fast_runs_in_two_copies_while_a_batch_holds_the_slot(self) -> None:
        copies = []
        for name in ("one", "two"):
            copy = self.base / name
            copy.mkdir()
            copies.append(copy)
        steps = self.step_source("import time; time.sleep(1)", levels=ALL)
        with locks.ci(self.hub):
            started = time.monotonic()
            processes = [
                subprocess.Popen(
                    [sys.executable, "-c", self.driver_code(steps, "fast", copy)],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    env=clean_environment(),
                )
                for copy in copies
            ]
            outputs = [process.communicate(timeout=60) for process in processes]
            elapsed = time.monotonic() - started
        self.assertEqual([process.returncode for process in processes], [0, 0])
        self.assertLess(elapsed, 1.9)  # both ran at once
        for stdout, _ in outputs:
            self.assertIn("check fast: probe ok => PASS", stdout)

    def driver_code(self, steps: str, level: str, root: Path) -> str:
        return textwrap.dedent(
            f"""
            import signal, sys
            from pathlib import Path
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            from check import Step
            signal.signal(signal.SIGTERM, check.terminate)
            sys.exit(check.execute(Path({str(root)!r}), Path({str(self.hub)!r}),
                                   {level!r}, steps={steps}))
            """
        )

    def test_05_an_invalid_inherited_descriptor_fails_at_once(self) -> None:
        steps = self.step_source("raise SystemExit('must not run')")
        for value in ("999", "not-a-number", "-1", "0"):
            with self.subTest(value):
                started = time.monotonic()
                result = self.driver(steps, "full", env=clean_environment(CK_CI_LOCK_FD=value))
                self.assertEqual(result.returncode, 1)
                self.assertLess(time.monotonic() - started, 10)
                self.assertIn("CK_CI_LOCK_FD", result.stderr)
                self.assertIn("restart the command as: tools/ck check", result.stderr)
                self.assertNotIn("must not run", result.stdout + result.stderr)

    def test_05a_a_valid_inherited_descriptor_makes_a_batch(self) -> None:
        facts = self.base / "facts.json"
        body = (
            "import json, os; "
            f"json.dump({{'target': os.environ.get('CARGO_TARGET_DIR'), "
            "'record': os.environ.get('CK_CHAT_INPUTS'), "
            f"'fd': os.environ.get('CK_CI_LOCK_FD')}}, open({str(facts)!r}, 'w'))"
        )
        steps = self.step_source(body)
        descriptor = os.open(self.hub / ".pipeline/ci.lock", os.O_RDWR)
        self.addCleanup(os.close, descriptor)
        fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        record = self.hub / ".pipeline/checkpoints/batch.chat-inputs.json"
        result = self.driver(
            steps,
            "full",
            env=clean_environment(CK_CI_LOCK_FD=str(descriptor), CK_CHAT_INPUTS=str(record)),
            pass_fds=(descriptor,),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        seen = json.loads(facts.read_text())
        self.assertEqual(seen["target"], str(self.copy / "target"))  # batch: the candidate's target
        self.assertEqual(seen["record"], str(record))  # a batch keeps CK-6's record path
        self.assertEqual(seen["fd"], str(descriptor))
        self.assertIn("check: batch run; project lock held: ci.lock", result.stdout)
        self.assertFalse((self.copy / "target/ck-full").exists())  # and takes no manual slot


class BuildDirectories(CheckFixture):
    def environment_of(self, level: str, **inherited: str) -> dict[str, str]:
        state = check.State(
            self.copy, self.hub, level, batch=False, target=self.copy / "target/ck-full/0"
        )
        with mock.patch.dict(os.environ, inherited):
            return state.environment(None)

    def test_06_inherited_cargo_variables_are_overridden(self) -> None:
        env = self.environment_of(
            "full",
            CARGO_TARGET_DIR="/elsewhere/a",
            CARGO_BUILD_BUILD_DIR="/elsewhere/b",
            CARGO_BUILD_TARGET_DIR="/elsewhere/c",
        )
        expected = str(self.copy / "target/ck-full/0")
        self.assertEqual((env["CARGO_TARGET_DIR"], env["CARGO_BUILD_BUILD_DIR"]), (expected,) * 2)
        self.assertNotIn("CARGO_BUILD_TARGET_DIR", env)

    def test_06a_the_config_equivalents_are_overridden_by_the_real_cargo(self) -> None:
        crate = self.base / "crate"
        (crate / "src").mkdir(parents=True)
        (crate / "src/main.rs").write_text("fn main() {}\n")
        (crate / "Cargo.toml").write_text('[package]\nname = "fixture"\nversion = "0.0.0"\n')
        (crate / ".cargo").mkdir()
        (crate / ".cargo/config.toml").write_text(
            '[build]\ntarget-dir = "from-config/target"\nbuild-dir = "from-config/build"\n'
        )
        slot = self.base / "slot"
        for label, inherited in (
            ("none", {}),
            ("CARGO_TARGET_DIR", {"CARGO_TARGET_DIR": "/inherited/target"}),
            ("CARGO_BUILD_BUILD_DIR", {"CARGO_BUILD_BUILD_DIR": "/inherited/build"}),
            ("CARGO_BUILD_TARGET_DIR", {"CARGO_BUILD_TARGET_DIR": "/inherited/legacy"}),
        ):
            with self.subTest(label):
                state = check.State(crate, self.hub, "full", batch=False, target=slot)
                with mock.patch.dict(os.environ, inherited):
                    env = state.environment(None)
                result = subprocess.run(
                    ["cargo", "metadata", "--format-version", "1", "--no-deps", "--offline"],
                    check=False,
                    cwd=crate,
                    env=env,
                    capture_output=True,
                    text=True,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout)["target_directory"], str(slot))

    def test_06b_quick_and_fast_use_the_copy_default_target(self) -> None:
        for level in ("quick", "fast"):
            with self.subTest(level):
                state = check.State(
                    self.copy, self.hub, level, batch=False, target=self.copy / "target"
                )
                with mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": "/elsewhere"}):
                    env = state.environment(None)
                self.assertEqual(env["CARGO_TARGET_DIR"], str(self.copy / "target"))
                self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], str(self.copy / "target"))

    def test_06b1_cargo_incremental_is_zero_only_for_batch_and_slots(self) -> None:
        with mock.patch.dict(os.environ, {"CARGO_INCREMENTAL": "1"}):
            batch_state = check.State(
                self.copy, self.hub, "full", batch=True, target=self.copy / "target", slot=None
            )
            self.assertEqual(batch_state.environment(None).get("CARGO_INCREMENTAL"), "0")
            for slot_num in (0, 1):
                slot_state = check.State(
                    self.copy,
                    self.hub,
                    "full",
                    batch=False,
                    target=self.copy / f"target/ck-full/{slot_num}",
                    slot=(slot_num, 10 + slot_num),
                )
                self.assertEqual(
                    slot_state.environment(None).get("CARGO_INCREMENTAL"), "0", slot_num
                )
            for level in ("quick", "fast"):
                manual_state = check.State(
                    self.copy, self.hub, level, batch=False, target=self.copy / "target", slot=None
                )
                self.assertEqual(
                    manual_state.environment(None).get("CARGO_INCREMENTAL"), "1", level
                )
        with mock.patch.dict(os.environ):
            os.environ.pop("CARGO_INCREMENTAL", None)
            for level in ("quick", "fast"):
                manual_state = check.State(
                    self.copy, self.hub, level, batch=False, target=self.copy / "target", slot=None
                )
                self.assertNotIn("CARGO_INCREMENTAL", manual_state.environment(None), level)

    def test_06c_full_spec_is_set_only_for_the_full_steps(self) -> None:
        by_name = {step.name: step for step in check.STEPS}
        state = check.State(self.copy, self.hub, "full", batch=False, target=self.copy / "target")
        fast = check.State(self.copy, self.hub, "fast", batch=False, target=self.copy / "target")
        with mock.patch.dict(os.environ):
            os.environ.pop("CK_REQUIRE_FULL_SPEC", None)  # the caller's own value is not under test
            self.assertEqual(
                [n for n, s in by_name.items() if state.environment(s).get("CK_REQUIRE_FULL_SPEC")],
                [name for name in by_name if name in FULL_SPEC_STEPS],
            )
            self.assertFalse(
                any(fast.environment(s).get("CK_REQUIRE_FULL_SPEC") for s in check.STEPS)
            )

    def test_06c2_the_featureless_test_step_never_sees_the_full_spec_or_analyzer_variables(
        self,
    ) -> None:
        """CK-44: `CK_REQUIRE_FULL_SPEC` and `CK_NATIVE_ANALYZE` are absent from `test-default` even
        when the caller exported both (the environment is copied from the parent), while every other
        step keeps the contract it had."""
        by_name = {step.name: step for step in check.STEPS}
        for level in ("fast", "full"):
            state = check.State(
                self.copy, self.hub, level, batch=False, target=self.copy / "target"
            )
            with mock.patch.dict(
                os.environ, {"CK_REQUIRE_FULL_SPEC": "1", "CK_NATIVE_ANALYZE": "1"}
            ):
                env = state.environment(by_name["rust.app-default"])
                self.assertNotIn("CK_REQUIRE_FULL_SPEC", env, level)
                self.assertNotIn("CK_NATIVE_ANALYZE", env, level)
                # Every other step is unchanged: the caller's full-spec value still reaches it, and
                # the analyzer variable is set only for the steps that share the build-script unit.
                for name, step in by_name.items():
                    if name == "rust.app-default":
                        continue
                    other = state.environment(step)
                    self.assertEqual(other.get("CK_REQUIRE_FULL_SPEC"), "1", (level, name))
                    self.assertEqual(
                        other.get("CK_NATIVE_ANALYZE"),
                        "1" if name in ANALYZER_STEPS else None,
                        (level, name),
                    )
            with mock.patch.dict(os.environ):
                os.environ.pop("CK_REQUIRE_FULL_SPEC", None)
                os.environ.pop("CK_NATIVE_ANALYZE", None)
                clean = state.environment(by_name["rust.app-default"])
                self.assertNotIn("CK_REQUIRE_FULL_SPEC", clean, level)
                self.assertNotIn("CK_NATIVE_ANALYZE", clean, level)

    def test_06d_two_concurrent_manual_runs_take_different_slots_and_neither_waits(self) -> None:
        facts = self.base / "facts"
        facts.mkdir()
        body = (
            "import os, time; "
            f"open({str(facts)!r} + '/' + str(os.getpid()), 'w')"
            ".write(os.environ['CARGO_TARGET_DIR']); time.sleep(2)"
        )
        code = self.driver_source(self.step_source(body, levels=("full",)))
        started = time.monotonic()
        processes = [
            subprocess.Popen(
                [sys.executable, "-c", code],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                env=clean_environment(),
            )
            for _ in range(2)
        ]
        for process in processes:
            process.communicate(timeout=60)
        elapsed = time.monotonic() - started
        self.assertEqual([p.returncode for p in processes], [0, 0])
        self.assertLess(elapsed, 3.8)  # concurrent, not serial
        used = sorted(path.read_text() for path in facts.iterdir())
        self.assertEqual(
            used,
            [str(self.copy / "target/ck-full/0"), str(self.copy / "target/ck-full/1")],
        )

    def driver_source(self, steps: str) -> str:
        return textwrap.dedent(
            f"""
            import signal, sys
            from pathlib import Path
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            from check import Step
            signal.signal(signal.SIGTERM, check.terminate)
            sys.exit(check.execute(Path({str(self.copy)!r}), Path({str(self.hub)!r}),
                                   'full', steps={steps}))
            """
        )


class PidFiles(unittest.TestCase):
    """`wait_for_pids` waits for the whole content, not just the file (the CK-70 flake)."""

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.pidfile = Path(directory.name) / "step.pids"

    def test_a_file_created_empty_and_filled_later_gives_its_pids(self) -> None:
        self.pidfile.write_text("")
        timer = threading.Timer(0.1, lambda: self.pidfile.write_text("123 456"))
        timer.start()
        self.addCleanup(timer.cancel)
        self.assertEqual(wait_for_pids(self.pidfile, 2, timeout=10.0), [123, 456])

    def test_a_file_that_stays_empty_fails_with_an_assertion(self) -> None:
        self.pidfile.write_text("")
        started = time.monotonic()
        with self.assertRaisesRegex(AssertionError, "did not hold 1 PIDs.*last content: ''"):
            wait_for_pids(self.pidfile, 1, timeout=0.2)
        self.assertLess(time.monotonic() - started, 5.0)

    def test_the_wrong_number_of_pids_keeps_waiting_and_then_fails(self) -> None:
        self.pidfile.write_text("123")
        with self.assertRaisesRegex(AssertionError, "did not hold 2 PIDs.*last content: '123'"):
            wait_for_pids(self.pidfile, 2, timeout=0.2)

    def test_non_ascii_digits_keep_waiting_for_valid_content(self) -> None:
        self.pidfile.write_text("\u00b2")
        timer = threading.Timer(0.1, lambda: self.pidfile.write_text("789"))
        timer.start()
        self.addCleanup(timer.cancel)
        self.assertEqual(wait_for_pids(self.pidfile, 1, timeout=10.0), [789])

    def test_non_numeric_content_is_not_ready(self) -> None:
        self.pidfile.write_text("abc def")
        with self.assertRaisesRegex(AssertionError, "last content: 'abc def'"):
            wait_for_pids(self.pidfile, 2, timeout=0.2)

    def test_the_source_a_generated_driver_embeds_waits_the_same_way(self) -> None:
        """test_08aa's driver runs the helper from its source with only these imports."""
        namespace: dict[str, object] = {}
        # The helper's own source, run as the generated driver runs it.
        exec(
            "import contextlib, time\nfrom pathlib import Path\n"
            + inspect.getsource(wait_for_pids),
            namespace,
        )
        embedded = namespace["wait_for_pids"]
        assert callable(embedded)
        self.pidfile.write_text("abc def")
        with self.assertRaisesRegex(AssertionError, "last content: 'abc def'"):
            embedded(self.pidfile, 2, timeout=0.2)
        self.pidfile.write_text("123")
        with self.assertRaisesRegex(AssertionError, "last content: '123'"):
            embedded(self.pidfile, 2, timeout=0.2)
        self.pidfile.write_text("0 456")
        self.assertEqual(embedded(self.pidfile, 2, timeout=1.0), [0, 456])

    def test_a_missing_file_fails_with_an_assertion(self) -> None:
        with self.assertRaisesRegex(AssertionError, "last content: None"):
            wait_for_pids(self.pidfile, 1, timeout=0.2)


class Slots(CheckFixture):
    def test_07a_slots_are_private_nonblocking_and_reused(self) -> None:
        base = self.copy / "target/ck-full"
        first = check.acquire_slot(base)
        second = check.acquire_slot(base)
        self.assertEqual((first[0], second[0]), (0, 1))
        os.close(first[1])
        third = check.acquire_slot(base)
        self.assertEqual(third[0], 0)  # the lowest free slot is reused
        for _, descriptor in (second, third):
            os.close(descriptor)

    def test_07b_interruption_reaps_the_direct_child_before_the_slot_is_released(self) -> None:
        """SIGINT and SIGTERM during a step, with and without a grandchild. The leader takes a second to
        die after SIGTERM, so cleanup is observably in progress: while the still-running checker has
        not reaped its direct child the slot stays held, and the moment the slot is free the child and
        grandchild are gone from ps (not even as zombies). The interrupt propagates unchanged."""
        for sent in (signal.SIGINT, signal.SIGTERM):
            for with_grandchild in (False, True):
                name = f"{sent.name}-{'gc' if with_grandchild else 'leader'}"
                with self.subTest(name):
                    pidfile = self.base / f"{name}.pids"
                    body = (
                        "import os, signal, subprocess, time\n"
                        "def stop(*_):\n    time.sleep(1.0)\n    os._exit(0)\n"
                        "signal.signal(signal.SIGTERM, stop)\n"
                        f"grandchild = subprocess.Popen(['sleep', '300']).pid if {with_grandchild} else 0\n"
                        f"open({str(pidfile)!r}, 'w').write(f'{{os.getpid()}} {{grandchild}}')\n"
                        "time.sleep(300)\n"
                    )
                    code = self.driver_source_for(
                        self.step_source(body, name=name, levels=("full",))
                    )
                    process = subprocess.Popen(
                        [sys.executable, "-c", code],
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        text=True,
                        env=clean_environment(),
                    )
                    leader, grandchild = wait_for_pids(pidfile, 2)
                    time.sleep(0.2)
                    slot = self.copy / "target/ck-full/0.lock"
                    self.assertFalse(slot_free(slot))
                    started = time.monotonic()
                    process.send_signal(sent)
                    held_while_running = released_after_reap = 0
                    while process.poll() is None and time.monotonic() - started < 30:  # noqa: PLR2004  # polling bound in seconds
                        states = {pid: process_state(pid) for pid in (leader, grandchild) if pid}
                        if slot_free(slot):
                            # Released: the owned child must be gone now. Read the states again
                            # after observing the release; a snapshot taken before it may predate
                            # the reap (the slot can be released between the two observations).
                            after = {pid: process_state(pid) for pid in (leader, grandchild) if pid}
                            self.assertEqual(after.get(leader, ""), "", f"{name}: {after}")
                            self.assertEqual(after.get(grandchild, ""), "", f"{name}: {after}")
                            released_after_reap += 1
                            break
                        if any(state for state in states.values()):
                            held_while_running += 1
                        time.sleep(0.005)
                    _, errors = process.communicate(timeout=60)
                    elapsed = time.monotonic() - started
                    self.assertTrue(released_after_reap or slot_free(slot))
                    expected = {signal.SIGINT: (-signal.SIGINT, 130), signal.SIGTERM: (143,)}[sent]
                    self.assertIn(process.returncode, expected, errors)
                    self.assertNotIn("PermissionError", errors)
                    self.assertNotIn("denied", errors)
                    self.assertLess(elapsed, check.GRACE + 2.0, f"cleanup took {elapsed:.1f}s")
                    for pid in (leader, grandchild):
                        if pid:
                            self.assertEqual(process_state(pid), "")

    def test_07d_the_leaders_returncode_is_set_before_the_slot_descriptor_is_closed(self) -> None:
        """In-process ordering: a driver records the step leader's returncode at the instant check.py
        closes the slot descriptor. It must already be set (the leader was reaped), and the slot is
        held while the step is still running."""
        for sent in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(sent.name):
                started = self.base / f"order-{sent.name}.started"
                body = (
                    "import os, time\n"
                    f"open({str(started)!r}, 'w').write(str(os.getpid()))\n"
                    "time.sleep(300)\n"
                )
                steps = self.step_source(body, name="order", levels=("full",))
                driver = textwrap.dedent(
                    f"""
                    import os, signal, subprocess, sys
                    from pathlib import Path
                    sys.path.insert(0, {str(TOOLS)!r})
                    import check
                    from check import Step
                    spawned, slot_fd = [], []
                    class Tracking(subprocess.Popen):
                        def __init__(self, *a, **k):
                            super().__init__(*a, **k)
                            spawned.append(self)
                    real_acquire, real_close = check.acquire_slot, os.close
                    def acquire(base):
                        slot = real_acquire(base)
                        slot_fd.append(slot[1])
                        return slot
                    def close(fd):
                        if slot_fd and fd == slot_fd[0]:
                            print("ORDER slot-close leader_returncode=%r" % spawned[0].returncode,
                                  file=sys.stderr, flush=True)
                        real_close(fd)
                    check.subprocess.Popen = Tracking
                    check.acquire_slot = acquire
                    check.os.close = close
                    signal.signal(signal.SIGTERM, check.terminate)
                    sys.exit(check.execute(Path({str(self.copy)!r}), Path({str(self.hub)!r}),
                                           'full', steps={steps}))
                    """
                )
                process = subprocess.Popen(
                    [sys.executable, "-c", driver],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    env=clean_environment(),
                )
                deadline = time.monotonic() + 30
                while not started.exists() and time.monotonic() < deadline:
                    time.sleep(0.05)
                time.sleep(0.2)
                self.assertFalse(slot_free(self.copy / "target/ck-full/0.lock"))  # step running
                process.send_signal(sent)
                _, errors = process.communicate(timeout=60)
                orders = [line for line in errors.splitlines() if line.startswith("ORDER ")]
                self.assertEqual(len(orders), 1, errors)
                self.assertNotIn("leader_returncode=None", orders[0])
                self.assertNotIn("PermissionError", errors)

    def test_07c_end_group_reports_real_denials_and_not_zombie_only_groups(self) -> None:
        quick = mock.patch.multiple(check, GRACE=0.2, KILL_PATIENCE=0.2)
        # A live group that cannot be signalled: reported as denied, not reaped, not hidden.
        victim = subprocess.Popen(["sleep", "300"], process_group=0)

        def reap() -> None:
            victim.kill()
            victim.wait()

        self.addCleanup(reap)
        errors = io.StringIO()
        with (
            quick,
            mock.patch.object(os, "killpg", side_effect=PermissionError(1, "denied")),
            contextlib.redirect_stderr(errors),
        ):
            self.assertFalse(check.end_group(victim))
        self.assertIn("denied (EPERM)", errors.getvalue())
        self.assertIn("was not reaped", errors.getvalue())
        # EPERM for a group whose members are all zombies is not a denial.
        gone = mock.Mock(pid=999999)
        gone.poll.return_value = None
        gone.wait.return_value = 0
        errors = io.StringIO()
        with (
            quick,
            mock.patch.object(os, "killpg", side_effect=PermissionError(1, "zombies")),
            mock.patch.object(check, "group_members", return_value=[(999999, "Z")]),
            contextlib.redirect_stderr(errors),
        ):
            self.assertTrue(check.end_group(gone))
        self.assertEqual(errors.getvalue(), "")
        # A group that is already gone (ESRCH) with a reaped child is clean.
        done = subprocess.Popen(
            [sys.executable, "-c", "pass"], process_group=0, env=clean_environment()
        )
        done.wait()
        with quick, contextlib.redirect_stderr(io.StringIO()):
            self.assertTrue(check.end_group(done))

    def driver_source_for(self, steps: str) -> str:
        return textwrap.dedent(
            f"""
            import signal, sys
            from pathlib import Path
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            from check import Step
            signal.signal(signal.SIGTERM, check.terminate)
            sys.exit(check.execute(Path({str(self.copy)!r}), Path({str(self.hub)!r}),
                                   'full', steps={steps}))
            """
        )


if __name__ == "__main__":
    unittest.main()
