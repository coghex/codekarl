"""S3: watchdog termination, cleanup deadlines and signal-race tests (part 1)."""

import os
import signal
import subprocess
import sys
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_fix import (
    RELEASE,
    WatchdogBase,
    clean_environment,
    process_state,
    slot_free,
    terminate_pids,
    wait_for_pids,
)


class Watchdog(WatchdogBase):
    """The watchdog ends hung steps, doctor probes and reentrant signal races."""

    def test_08_a_hung_step_is_killed_with_its_group_and_check_exits_75(self) -> None:
        for level in ("fast", "full"):
            with self.subTest(level):
                pidfile = self.base / f"{level}.pids"
                self.fixture_pids(pidfile)
                fast = (
                    "[Step('quick-ok', ('fast', 'full'), lambda: [[sys.executable, '-c', 'pass']])]"
                )
                hang = self.hanging_step("hang", pidfile)
                groups = self.base / f"{level}.groups"
                self.addCleanup(self.terminate_groups, groups)
                started = time.monotonic()
                result = self.driver(
                    fast[:-1] + ", " + hang[1:],
                    level=level,
                    watchdog=1.0,
                    timeout=30,
                    prelude=self.process_group_tracker(groups),
                )
                elapsed = time.monotonic() - started
                self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
                self.assertLess(elapsed, 20.0)
                self.assertIn("step hang exceeded the 1 s watchdog after 1.", result.stderr)
                self.assertIn("killed and reaped. Exiting 75", result.stderr)
                self.assertIn("quick-ok ok, hang TIMEOUT", result.stdout)
                self.assertIn("check: step quick-ok took", result.stdout)
                self.assert_no_live_group_members(groups)
                if level == "full":  # the build slot is released after the group is reaped
                    self.assertTrue(slot_free(self.copy / "target/ck-full/0.lock"))

    def test_08b_a_hung_doctor_tool_is_under_the_watchdog(self) -> None:
        """A finite startup allowance precedes the one-second hung-tool watchdog."""
        pidfile = self.base / "doctor.pids"
        self.fixture_pids(pidfile)
        tools = self.base / "bin"
        tools.mkdir()
        fake = tools / "rustc"
        fake.write_text(
            f"#!{sys.executable}\n"
            "import os, signal, subprocess, tempfile\n"
            "from pathlib import Path\n"
            "child = subprocess.Popen(['sleep', '300'])\n"
            f"pidfile = Path({str(pidfile)!r})\n"
            "with tempfile.NamedTemporaryFile('w', dir=pidfile.parent, delete=False) as out:\n"
            "    out.write(f'{os.getpid()} {child.pid}\\n')\n"
            "os.replace(out.name, pidfile)\n"
            "os.kill(os.getppid(), signal.SIGUSR1)\n"
            "child.wait()\n"
        )
        fake.chmod(0o755)
        groups = self.base / "doctor.groups"
        self.addCleanup(self.terminate_groups, groups)
        prelude = (
            "def arm_hung_tool(signum, frame):\n"
            "    print('DOCTOR-TOOL-READY', file=sys.stderr, flush=True)\n"
            "    check.WATCHDOG = 1.0\n"
            "    signal.setitimer(signal.ITIMER_REAL, 1.0)\n"
            "signal.signal(signal.SIGUSR1, arm_hung_tool)\n"
            "check.WATCHDOG = 5.0\n"
            "real_run = check.run\n"
            "def run_with_startup_allowance(arguments, *args, **kwargs):\n"
            "    if str(arguments[0]) == 'rustc':\n"
            "        check.WATCHDOG = 5.0\n"
            "        signal.setitimer(signal.ITIMER_REAL, 5.0)\n"
            "    return real_run(arguments, *args, **kwargs)\n"
            "check.run = run_with_startup_allowance\n" + self.process_group_tracker(groups)
        )
        started = time.monotonic()
        result = self.driver(
            "[Step('doctor', ('fast', 'full'), action=lambda: check.doctor(graphics=False))]",
            level="fast",
            watchdog=1.0,
            timeout=30,
            env={
                **clean_environment(),
                "PATH": f"{tools}:{os.environ['PATH']}",
                "CK_HUB": str(self.hub),
            },
            prelude=prelude,
        )
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertLess(time.monotonic() - started, 20.0)
        self.assertIn("step doctor exceeded the 1 s watchdog", result.stderr)
        self.assertIn("DOCTOR-TOOL-READY", result.stderr)
        (tool_pid, child_pid) = wait_for_pids(pidfile, 2, timeout=5.0)
        self.assertEqual(process_state(tool_pid), "", "the fake rustc survived the watchdog")
        self.assertEqual(process_state(child_pid), "", "the fake rustc child survived the watchdog")
        self.assert_no_live_group_members(groups)

    def test_08b2_the_hung_doctor_survivor_proof_rejects_a_missed_kill(self) -> None:
        """The independent group check fails if a control leaves a hung-tool group alive."""
        groups = self.base / "survivor-control.groups"
        process = subprocess.Popen(["sleep", "300"], process_group=0)
        self.addCleanup(self.terminate_groups, groups)
        groups.write_text(f"{process.pid}\n")
        try:
            with self.assertRaisesRegex(AssertionError, "left step process groups running"):
                self.assert_no_live_group_members(groups)
        finally:
            self.terminate_groups(groups)
            process.wait(timeout=5)
        self.assert_no_live_group_members(groups)

    def test_08c_an_in_process_action_is_under_the_watchdog_too(self) -> None:
        result = self.driver(
            "[Step('action', ('fast',), action=lambda: __import__('time').sleep(30))]",
            level="fast",
            watchdog=0.5,
            timeout=30,
        )
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertIn("step action exceeded the 0 s watchdog", result.stderr)
        self.assertIn("the step was interrupted", result.stderr)

    def test_08d_a_group_that_cannot_be_ended_is_reported_not_claimed_killed(self) -> None:
        pidfile = self.base / "stubborn.pids"
        self.fixture_pids(pidfile)
        groups = self.base / "stubborn.groups"
        self.addCleanup(self.terminate_groups, groups)
        result = self.driver(
            self.hanging_step("hang", pidfile),
            level="fast",
            watchdog=1.0,
            timeout=30,
            prelude=self.process_group_tracker(groups)
            + "\nreal = check.end_group; check.end_group = lambda process: (real(process), False)[1]",
        )
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertIn("could NOT be fully killed or reaped", result.stderr)
        self.assertNotIn("killed and reaped. Exiting", result.stderr)
        self.assert_no_live_group_members(groups)

    def test_08e_a_deadline_during_the_spawn_still_reaps_the_new_child(self) -> None:
        """The alarm lands after the child exists but before run() has recorded it: the expiry is
        deferred, the child is recorded, ended and reaped, and nothing is left running."""
        prelude = (
            "import os\n"
            "real = check.subprocess.Popen\n"
            "fired = []\n"
            "class Late(real):\n"
            "    def __init__(self, *args, **kwargs):\n"
            "        super().__init__(*args, **kwargs)\n"
            "        if not fired and kwargs.get('process_group') is not None:\n"
            "            fired.append(self.pid)\n"
            "            print('SPAWNED', self.pid, file=sys.stderr, flush=True)\n"
            "            os.kill(os.getpid(), signal.SIGALRM)\n"
            "check.subprocess.Popen = Late"
        )
        step = self.step_source("import time; time.sleep(30)", name="spawn", levels=("fast",))
        result = self.driver(step, level="fast", watchdog=30.0, prelude=prelude, timeout=30)
        spawned = [
            int(line.split()[1])
            for line in result.stderr.splitlines()
            if line.startswith("SPAWNED")
        ]
        self.assertEqual(len(spawned), 1, result.stdout + result.stderr)
        self.addCleanup(terminate_pids, spawned)
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertIn("killed and reaped. Exiting 75", result.stderr)
        self.assertEqual(
            process_state(spawned[0]), "", "the child spawned before the alarm survived"
        )

    def test_08f_a_deadline_during_cleanup_stops_the_step_before_the_next_command(self) -> None:
        """The alarm lands while a group is being ended (watchdog held off): the expiry is kept and
        the step's next command never starts, instead of running with the one-shot timer spent."""
        marker = self.base / "second-ran"
        prelude = (
            "import os\n"
            "real = check.end_group\n"
            "calls = []\n"
            "def noisy(process):\n"
            "    if not calls:\n"
            "        calls.append(process.pid)\n"
            "        os.kill(os.getpid(), signal.SIGALRM)\n"
            "    return real(process)\n"
            "check.end_group = noisy\n"
            "popen = check.subprocess.Popen\n"
            "class Counting(popen):\n"
            "    def __init__(self, *args, **kwargs):\n"
            "        if kwargs.get('process_group') is not None:\n"
            "            print('SPAWN', file=sys.stderr, flush=True)\n"
            "        super().__init__(*args, **kwargs)\n"
            "check.subprocess.Popen = Counting"
        )
        second = f"from pathlib import Path; Path({str(marker)!r}).write_text('ran'); import time; time.sleep(30)"
        steps = (
            "[Step('two-commands', ('fast',), lambda: "
            f"[[sys.executable, '-c', 'pass'], [sys.executable, '-c', {second!r}]])]"
        )
        result = self.driver(steps, level="fast", watchdog=30.0, prelude=prelude, timeout=30)
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertFalse(
            marker.exists(), "the second command started after the deadline had passed"
        )
        spawns = [line for line in result.stderr.splitlines() if line == "SPAWN"]
        self.assertEqual(len(spawns), 1, "a command was spawned after the deadline had passed")
        self.assertIn("step two-commands exceeded", result.stderr)
        self.assertIn("two-commands TIMEOUT", result.stdout)

    def test_08g_an_expiry_during_cleanup_beats_a_failing_exit_status(self) -> None:
        """A watchdog expiry is never classified as a patch failure: exit 75, not 1."""
        failing = self.step_source("raise SystemExit(3)", name="failing", levels=("fast",))
        result = self.driver(
            failing,
            level="fast",
            watchdog=30.0,
            prelude=self.expire_during_first_cleanup(),
            timeout=30,
        )
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertIn("failing TIMEOUT", result.stdout)
        self.assertNotIn("returned non-zero exit status", result.stderr)

    def test_08h_an_action_does_not_continue_after_an_expired_cleanup(self) -> None:
        marker = self.base / "action-continued"
        action = f"lambda: (check.run([sys.executable, '-c', 'pass']), Path({str(marker)!r}).write_text('x'))"
        result = self.driver(
            f"[Step('action', ('fast',), action={action})]",
            level="fast",
            watchdog=30.0,
            prelude=self.expire_during_first_cleanup(),
            timeout=30,
        )
        self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
        self.assertFalse(marker.exists(), "the action kept running after the expired cleanup")

    def test_08i_an_expiry_beats_an_unconfirmed_cleanup_and_the_report_stays_truthful(self) -> None:
        """The alarm lands during cleanup that then reports failure (a real child is reaped, the
        result is forced to False): the expiry still wins over the RuntimeError and the exit
        status, and the message says the group could not be confirmed ended."""
        prelude = (
            "import os\n"
            "real = check.end_group\n"
            "def unconfirmed(process):\n"
            "    os.kill(os.getpid(), signal.SIGALRM)\n"
            "    real(process)\n"
            "    return False\n"
            "check.end_group = unconfirmed"
        )
        for code in (0, 3):
            with self.subTest(exit=code):
                step = self.step_source(f"raise SystemExit({code})", name="s", levels=("fast",))
                result = self.driver(step, level="fast", watchdog=30.0, prelude=prelude, timeout=30)
                self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
                self.assertIn("s TIMEOUT", result.stdout)
                self.assertIn("could NOT be fully killed or reaped", result.stderr)
                self.assertNotIn("could not end the step's process group", result.stderr)

    def test_08j_a_deadline_just_before_the_normal_cleanup_still_ends_the_group(self) -> None:
        """The alarm lands after the step's process exited cleanly but before the normal-path
        cleanup begins (the unprotected boundary): the leftover descendant is still ended, and in a
        full run the build slot is released only after it is gone."""
        prelude = (
            "import os\n"
            "real = check.end_group\n"
            "fired = []\n"
            "def early(process):\n"
            "    if not fired:\n"
            "        fired.append(1)\n"
            "        os.kill(os.getpid(), signal.SIGALRM)\n"
            "    return real(process)\n"
            "check.end_group = early"
        )
        for level in ("fast", "full"):
            with self.subTest(level):
                pidfile = self.base / f"boundary-{level}.pids"
                self.fixture_pids(pidfile)
                body = (
                    "import subprocess, time\n"
                    "child = subprocess.Popen(['sleep', '300'])\n"
                    f"open({str(pidfile)!r}, 'w').write(f'{{child.pid}}')\n"
                )
                step = self.step_source(body, name="boundary", levels=("fast", "full"))
                code = self.build_driver_source(step, level, watchdog=30.0, prelude=prelude)
                process = subprocess.Popen(
                    [sys.executable, "-c", code],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    env=clean_environment(),
                )
                slot = self.copy / "target/ck-full/0.lock"
                deadline = time.monotonic() + 30
                (child,) = wait_for_pids(pidfile, 1)
                released_with_child_alive = False
                while process.poll() is None and time.monotonic() < deadline:
                    if level == "full" and slot_free(slot):
                        # Released: the leftover descendant must already be gone (re-read after).
                        released_with_child_alive = bool(process_state(child))
                        break
                    time.sleep(0.005)
                _, errors = process.communicate(timeout=30)
                self.assertEqual(process.returncode, 75, errors)
                self.assertIn("killed and reaped. Exiting 75", errors)
                self.assertEqual(process_state(child), "", "the leftover descendant survived")
                self.assertFalse(released_with_child_alive, "the slot was released before the reap")

    def test_08k_sigterm_then_the_alarm_exits_143_and_nothing_survives(self) -> None:
        """The first cause wins: a real SIGTERM, then the watchdog alarm delivered from inside the
        SIGTERM handler's own wake-up. Neither handler raises while the child is owned."""
        prelude = (
            "import os\n"
            "real_term = check.terminate\n"
            "def term(signum, frame):\n"
            "    real_term(signum, frame)\n"
            "    os.kill(os.getpid(), signal.SIGALRM)\n"
            "check.terminate = term"
        )
        code, _, errors, survivors = self.interrupted_driver(
            "term-alarm", prelude, [signal.SIGTERM]
        )
        self.assertEqual(code, 143, errors)
        self.assertNotIn("watchdog", errors)
        self.assertEqual(survivors, [])

    def test_08l_the_alarm_then_sigterm_exits_75_and_nothing_survives(self) -> None:
        code, output, errors, survivors = self.interrupted_driver(
            "alarm-term", self.HOLD, [signal.SIGALRM, signal.SIGTERM], hold=True
        )
        self.assertEqual(code, 75, output + errors)
        self.assertIn("step hang exceeded", errors)
        self.assertEqual(survivors, [])

    def test_08m_two_sigterms_exit_143_and_nothing_survives(self) -> None:
        code, output, errors, survivors = self.interrupted_driver(
            "term-term", self.HOLD, [signal.SIGTERM, signal.SIGTERM], hold=True
        )
        self.assertEqual(code, 143, output + errors)
        self.assertEqual(survivors, [])

    def test_08n_repeated_ctrl_c_is_the_interrupt_and_nothing_survives(self) -> None:
        code, output, errors, survivors = self.interrupted_driver(
            "int-int", self.HOLD, [signal.SIGINT, signal.SIGINT], hold=True
        )
        self.assertIn(code, (-signal.SIGINT, 130), output + errors)
        self.assertEqual(survivors, [])

    def test_08n2_the_real_hold_wrappers_survive_a_second_signal_inside_the_drivers_own_print(
        self,
    ) -> None:
        """`HOLD`, as `test_08n` and `test_08o` use it: a signal lands inside a buffered driver print (SIGINT or
        SIGTERM, the two handler wrappers it has), the handler wrapper still writes its line, the trigger is
        entered once, and the first cause decides the exit."""
        for first, hit, codes in (
            (signal.SIGINT, signal.SIGINT, (-signal.SIGINT, 130)),
            (signal.SIGINT, signal.SIGTERM, (-signal.SIGINT, 130)),
            (signal.SIGTERM, signal.SIGTERM, (143,)),
            (signal.SIGTERM, signal.SIGINT, (143,)),
        ):
            with self.subTest(first=first.name, hit=hit.name):
                prelude = self.HOLD + self.REENTRANT_STDOUT + self.reentrant_trigger(hit.name)
                session, pidfile = self.reentrant_driver(f"reentrant-hold-{first}-{hit}", prelude)
                lines = self.drive(
                    session,
                    pidfile,
                    [("send", first), ("until", "CLEANUP-START"), ("release", None)],
                )
                self.assertEqual(lines.count("TRIGGERED"), 1, lines)
                self.assertEqual(
                    lines.count("HANDLED"), 2, lines
                )  # the test's signal and the one inside the print
                self.assertIn(session.returncode, codes, lines)
                self.assertEqual(self.survivors_of(pidfile), [])

    def test_08n3_negative_control_the_accepted_printing_wrappers_lose_the_race_deterministically(
        self,
    ) -> None:
        """The same trigger over the OLD wrappers (print from the handler): the handler's print raises inside
        the interrupted print, the trigger is torn out before it reaches the cleanup wrapper, and run()'s
        exception path enters it a second time (`TRIGGERED` twice, the second Ctrl-C's `HANDLED` missing),
        the flake's signature. check.py itself ran its handler to completion and still exits with the
        interrupt's status. Proves the trigger really reproduces the race, so the tests above bind to it."""
        prelude = (
            RELEASE
            + "import sys\n"
            + self.OLD_PRINTING_WRAPPERS
            + self.REENTRANT_STDOUT
            + self.reentrant_trigger("SIGINT")
        )
        session, pidfile = self.reentrant_driver("reentrant-old", prelude)
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)
        session.send(signal.SIGINT)
        session.until("CLEANUP-START")
        session.release()
        output, errors = session.finish()
        lines = session.seen + output.splitlines()
        self.assertEqual(lines.count("TRIGGERED"), 2, lines)
        self.assertEqual(lines.count("HANDLED"), 1, lines)
        self.assertIn(session.returncode, (-signal.SIGINT, 130), errors)
        self.assertEqual(self.survivors_of(pidfile), [])

    def test_08n4_the_real_nested_wrappers_survive_a_signal_inside_the_drivers_own_print(
        self,
    ) -> None:
        """`NESTED`, as `test_08p` uses it: a recorded cause is reported by the record wrapper, which runs in
        the handler. SIGTERM is the first cause (from the test), SIGINT the second (inside the print): both
        causes are reported, the trigger is entered once, and the first cause decides the exit."""
        prelude = (
            (self.NESTED % "real_term(signum, frame)")
            + self.REENTRANT_STDOUT
            + self.reentrant_trigger("SIGINT")
        )
        session, pidfile = self.reentrant_driver("reentrant-nested", prelude)
        lines = self.drive(
            session,
            pidfile,
            [("send", signal.SIGTERM), ("until", "CLEANUP-START"), ("release", None)],
        )
        self.assertEqual(lines.count("TRIGGERED"), 1, lines)
        self.assertEqual(
            [line for line in lines if line.startswith("CAUSE")],
            ["CAUSE terminated", "CAUSE interrupted"],
        )
        self.assertEqual(session.returncode, 143, lines)
        self.assertEqual(self.survivors_of(pidfile), [])

    def test_08n5_the_real_paused_handler_bodies_survive_a_signal_inside_the_drivers_own_print(
        self,
    ) -> None:
        """The two SIGTERM handler bodies `test_08p` pauses in: a second SIGTERM lands inside the driver's
        print, runs the paused body again (a `PAUSED` line each time) and the trigger is entered once."""
        for name, body in (("after", self.PAUSED_AFTER), ("before", self.PAUSED_BEFORE)):
            with self.subTest(name):
                prelude = (
                    (self.NESTED % body) + self.REENTRANT_STDOUT + self.reentrant_trigger("SIGTERM")
                )
                session, pidfile = self.reentrant_driver(f"reentrant-paused-{name}", prelude)
                lines = self.drive(
                    session,
                    pidfile,
                    [
                        ("send", signal.SIGTERM),
                        ("until", "PAUSED"),  # the test's SIGTERM, paused in the handler
                        ("release", None),
                        (
                            "until",
                            "PAUSED",
                        ),  # the one inside the print, paused in the handler again
                        ("release", None),
                        ("until", "CLEANUP-START"),
                        ("release", None),
                    ],
                )
                self.assertEqual(lines.count("TRIGGERED"), 1, lines)
                self.assertEqual(lines.count("PAUSED"), 2, lines)
                self.assertEqual(session.returncode, 143, lines)
                self.assertEqual(self.survivors_of(pidfile), [])

    def test_08n6_the_real_standalone_doctor_wrappers_survive_a_signal_inside_the_drivers_own_print(
        self,
    ) -> None:
        """`test_08u`'s wrappers (`HOLD_WRAPPERS`) around the standalone doctor, with no run state: SIGINT
        first, then either signal inside the print."""
        for hit in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(hit=hit.name):
                wrappers = (
                    self.HOLD_WRAPPERS + self.REENTRANT_STDOUT + self.reentrant_trigger(hit.name)
                )
                session, pidfile = self.standalone_doctor_session(
                    f"reentrant-doctor-{hit}", wrappers
                )
                lines = self.drive(
                    session,
                    pidfile,
                    [("send", signal.SIGINT), ("until", "CLEANUP-START"), ("release", None)],
                )
                self.assertEqual(lines.count("TRIGGERED"), 1, lines)
                self.assertEqual(lines.count("HANDLED"), 2, lines)
                self.assertIn(session.returncode, (-signal.SIGINT, 130), lines)
                self.assertEqual(self.survivors_of(pidfile), [])


if __name__ == "__main__":
    unittest.main()
