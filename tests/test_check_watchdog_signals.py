"""S3: watchdog first-cause precedence, standalone doctor signals and timeouts (part 2)."""

import inspect
import json
import os
import signal
import subprocess
import sys
import textwrap
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import check
from check_fix import (
    BOUND,
    OWNER_ONLY_STEPS,
    TOOLS,
    Session,
    WatchdogBase,
    clean_environment,
    process_state,
    slot_free,
    wait_for_pids,
)


class WatchdogSignals(WatchdogBase):
    """Watchdog first-cause precedence, standalone doctor signals and timeouts."""

    def test_08o_the_first_cause_wins_when_ctrl_c_arrives_during_cleanup(self) -> None:
        for first, second, expected in (
            (signal.SIGTERM, signal.SIGINT, (143,)),
            (signal.SIGALRM, signal.SIGINT, (75,)),
            (signal.SIGINT, signal.SIGTERM, (-signal.SIGINT, 130)),
        ):
            with self.subTest(first=first.name, second=second.name):
                code, output, errors, survivors = self.interrupted_driver(
                    f"{first.name}-{second.name}", self.HOLD, [first, second], hold=True
                )
                self.assertIn(code, expected, output + errors)
                self.assertEqual(survivors, [])

    def test_08p_a_nested_handler_cannot_overwrite_the_first_recorded_cause(self) -> None:
        # Paused AFTER recording: SIGTERM is the first cause, the nested alarm the second.
        code, causes, errors, survivors = self.nested_signals("nested-after", self.PAUSED_AFTER)
        self.assertEqual(causes[:2], ["terminated", "expired"], errors)
        self.assertEqual(code, 143, errors)
        self.assertEqual(survivors, [])
        # Paused BEFORE recording: the nested alarm records first, so it is the first cause.
        code, causes, errors, survivors = self.nested_signals("nested-before", self.PAUSED_BEFORE)
        self.assertEqual(causes[:2], ["expired", "terminated"], errors)
        self.assertEqual(code, 75, errors)
        self.assertEqual(survivors, [])

    def test_08r_the_reviewers_handler_entry_replay_keeps_exit_143_and_leaves_nothing(self) -> None:
        """A real SIGTERM, then the alarm delivered at the very next line run() executes (a trace
        hook, no sleeps): in fix 1 that was the first statement of the exception handler, which
        replaced exit 143 with 75 and left the group alive."""
        prelude = (
            "import os\n"
            "state = {'after_term': False, 'fired': False}\n"
            "real_term = check.terminate\n"
            "def term(signum, frame):\n"
            "    state['after_term'] = True\n"
            "    real_term(signum, frame)\n"
            "check.terminate = term\n"
            "def local(frame, event, arg):\n"
            "    if event == 'line' and state['after_term'] and not state['fired']:\n"
            "        state['fired'] = True\n"
            "        os.kill(os.getpid(), signal.SIGALRM)\n"
            "    return local\n"
            "def tracer(frame, event, arg):\n"
            "    return local if frame.f_code is check.run.__code__ else None\n"
            "sys.settrace(tracer)"
        )
        code, _, errors, survivors = self.interrupted_driver("replay", prelude, [signal.SIGTERM])
        self.assertEqual(code, 143, errors)
        self.assertNotIn("watchdog", errors)
        self.assertEqual(survivors, [])

    def test_08s_a_second_signal_at_the_decision_point_cannot_change_the_first_cause(self) -> None:
        """The reviewer's B4: after the group is reaped, a second, different signal arrives exactly
        where the status is decided. Once a cause is recorded the handlers only append, so the first
        cause decides: SIGTERM first gives 143, the alarm first gives 75."""
        for first, second, expected in (
            (signal.SIGTERM, "SIGALRM", 143),
            (signal.SIGALRM, "SIGTERM", 75),
        ):
            with self.subTest(first=first.name, second=second):
                prelude = (
                    "import os\n"
                    "real_decide = check.decide\n"
                    "fired = []\n"
                    "def decide(state, cleaned):\n"
                    "    if not fired:\n"
                    "        fired.append(1)\n"
                    f"        os.kill(os.getpid(), signal.{second})\n"
                    "    return real_decide(state, cleaned)\n"
                    "check.decide = decide"
                )
                code, _, errors, survivors = self.interrupted_driver(
                    f"decide-{first.name}", prelude, [first]
                )
                self.assertEqual(code, expected, errors)
                self.assertEqual(survivors, [])

    def test_08v_a_late_ctrl_c_while_execute_unwinds_cannot_replace_the_first_cause(self) -> None:
        """The reviewer's last B4 window: after run() raised the first cause, execute() is unwinding.
        A real SIGINT delivered at the line after the build slot is closed (a trace hook) must only
        be recorded: the status stays that of the first cause, and the slot was closed first."""
        prelude = (
            "import inspect, os\n"
            "source, first = inspect.getsourcelines(check.execute)\n"
            "target = next(first + i for i, line in enumerate(source) if line.strip() == '_state = None')\n"
            "fired = []\n"
            "def local(frame, event, arg):\n"
            "    if event == 'line' and frame.f_lineno == target and not fired:\n"
            "        fired.append(1)\n"
            "        try:\n"
            "            os.fstat(frame.f_locals['slot'][1])\n"
            "            closed = False\n"
            "        except OSError:\n"
            "            closed = True\n"
            "        print('SLOT-CLOSED', closed, file=sys.stderr, flush=True)\n"
            "        os.kill(os.getpid(), signal.SIGINT)\n"
            "    return local\n"
            "def tracer(frame, event, arg):\n"
            "    return local if frame.f_code is check.execute.__code__ else None\n"
            "sys.settrace(tracer)"
        )
        for first, expected in ((signal.SIGTERM, 143), (signal.SIGALRM, 75)):
            with self.subTest(first=first.name):
                code, _, errors, survivors = self.interrupted_driver(
                    f"late-{first.name}", prelude, [first], level="full"
                )
                self.assertEqual(code, expected, errors)
                self.assertIn("SLOT-CLOSED True", errors)  # closed before the handlers are touched
                self.assertNotIn("KeyboardInterrupt", errors)
                self.assertEqual(survivors, [])

    def test_08w_a_cause_raised_with_no_child_owned_still_makes_later_signals_only_append(
        self,
    ) -> None:
        """An in-process step (no child) interrupted by SIGTERM: the handler raises the first cause
        (exit 143), and a Ctrl-C landing while that unwinds must not replace it."""
        prelude = (
            "import inspect, os, time\n"
            "source, first = inspect.getsourcelines(check.execute)\n"
            "target = next(first + i for i, line in enumerate(source) if line.strip() == '_state = None')\n"
            "fired = []\n"
            "def local(frame, event, arg):\n"
            "    if event == 'line' and frame.f_lineno == target and not fired:\n"
            "        fired.append(1)\n"
            "        os.kill(os.getpid(), signal.SIGINT)\n"
            "    return local\n"
            "def tracer(frame, event, arg):\n"
            "    return local if frame.f_code is check.execute.__code__ else None\n"
            "sys.settrace(tracer)\n"
            "def act():\n"
            "    print('ACTING', flush=True)\n"
            "    time.sleep(300)"
        )
        code = self.build_driver_source(
            "[Step('act', ('fast',), action=act)]", "fast", watchdog=30.0, prelude=prelude
        )
        session = Session(self, code)
        session.until("ACTING")
        session.send(signal.SIGTERM)
        _, errors = session.finish()
        self.assertEqual(session.returncode, 143, errors)
        self.assertNotIn("KeyboardInterrupt", errors)

    def test_08x_a_pending_cause_governs_exceptional_exits_too(self) -> None:
        """The reviewer's B5: a real signal lands after ownership starts but the spawn itself fails
        (a missing executable). The cause decides (75 or 143), nothing survives, the slot is
        released; with no cause the ordinary error propagates unchanged."""
        for level in ("fast", "full"):
            for signal_name, expected in (("SIGALRM", 75), ("SIGTERM", 143), (None, 1)):
                with self.subTest(level=level, signal=signal_name):
                    send = (
                        f"        os.kill(os.getpid(), signal.{signal_name})\n"
                        if signal_name
                        else "        pass\n"
                    )
                    prelude = (
                        "import os\n"
                        "real = check.subprocess.Popen\n"
                        "class Failing(real):\n"
                        "    def __init__(self, *args, **kwargs):\n"
                        + send
                        + "        super().__init__(*args, **kwargs)\n"
                        "check.subprocess.Popen = Failing"
                    )
                    steps = (
                        "[Step('missing', ('fast', 'full'), lambda: [['/nonexistent/tool-xyz']])]"
                    )
                    result = self.driver(
                        steps, level=level, watchdog=30.0, prelude=prelude, timeout=30
                    )
                    self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                    if signal_name is None:
                        self.assertIn("FileNotFoundError", result.stderr)
                    else:
                        self.assertNotIn("FileNotFoundError", result.stderr)
                    if level == "full":
                        self.assertTrue(slot_free(self.copy / "target/ck-full/0.lock"))

    def test_08y_the_same_single_decision_applies_in_execute(self) -> None:
        """An in-process step records a cause and then fails with an ordinary error: the cause
        decides the exit (75), replacing the error in flight; without a cause the error is kept."""
        for cause, expected in (("expired", 75), ("terminated", 143), (None, 1)):
            with self.subTest(cause=cause):
                record = f"check._own.causes.append({cause!r}); " if cause else ""
                prelude = f"def act():\n    {record}raise ValueError('ordinary error')"
                result = self.driver(
                    "[Step('act', ('fast',), action=act)]",
                    level="fast",
                    watchdog=30.0,
                    prelude=prelude,
                    timeout=30,
                )
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                if cause is None:
                    self.assertIn("ValueError", result.stderr)
                else:
                    self.assertNotIn("ValueError", result.stderr)

    def test_08z_a_cause_recorded_at_the_end_of_run_is_not_skipped_by_the_next_step(self) -> None:
        """The reviewer's B6: a real signal lands after run() found no cause but before it released
        ownership, so the handler only records it. The cause must still decide the exit, and the
        next step must not run."""
        for signal_name, expected in (
            ("SIGALRM", 75),
            ("SIGTERM", 143),
            ("SIGINT", -2),
        ):  # Ctrl-C ends the interpreter by SIGINT
            with self.subTest(signal=signal_name):
                prelude = (
                    "import inspect, os\n"
                    "source, first = inspect.getsourcelines(check.run)\n"
                    "target = next(first + i for i, line in enumerate(source)\n"
                    "              if line.strip().startswith('own.owned = False'))\n"
                    "fired = []\n"
                    "def local(frame, event, arg):\n"
                    "    if event == 'line' and frame.f_lineno == target and not fired:\n"
                    "        fired.append(1)\n"
                    f"        os.kill(os.getpid(), signal.{signal_name})\n"
                    "    return local\n"
                    "def tracer(frame, event, arg):\n"
                    "    return local if frame.f_code is check.run.__code__ else None\n"
                    "sys.settrace(tracer)\n"
                    "def second():\n"
                    "    print('SECOND-RAN', flush=True)"
                )
                steps = (
                    "[Step('one', ('fast',), lambda: [['/usr/bin/true']]),"
                    " Step('two', ('fast',), action=second)]"
                )
                result = self.driver(
                    steps, level="fast", watchdog=30.0, prelude=prelude, timeout=30
                )
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                self.assertNotIn("SECOND-RAN", result.stdout)
                self.assertNotIn("PASS", result.stdout)

    def test_08z2_a_cause_recorded_in_the_last_steps_hand_off_is_not_a_pass(self) -> None:
        """The same hand-off in a single-step run: nothing follows to decide, so checks() decides
        after the last step and the run cannot report PASS."""
        for signal_name, expected in (("SIGALRM", 75), ("SIGTERM", 143)):
            with self.subTest(signal=signal_name):
                prelude = (
                    "import inspect, os\n"
                    "source, first = inspect.getsourcelines(check.run)\n"
                    "target = next(first + i for i, line in enumerate(source)\n"
                    "              if line.strip().startswith('own.owned = False'))\n"
                    "fired = []\n"
                    "def local(frame, event, arg):\n"
                    "    if event == 'line' and frame.f_lineno == target and not fired:\n"
                    "        fired.append(1)\n"
                    f"        os.kill(os.getpid(), signal.{signal_name})\n"
                    "    return local\n"
                    "def tracer(frame, event, arg):\n"
                    "    return local if frame.f_code is check.run.__code__ else None\n"
                    "sys.settrace(tracer)"
                )
                steps = "[Step('only', ('fast',), lambda: [['/usr/bin/true']])]"
                result = self.driver(
                    steps, level="fast", watchdog=30.0, prelude=prelude, timeout=30
                )
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                self.assertNotIn("PASS", result.stdout)

    def test_08aa_an_alarm_that_lands_just_before_the_wait_syscall_is_still_acted_on(self) -> None:
        """The reviewer's wait-entry window, modelled natively: a tiny C shim (compiled here, loaded
        only into the disposable driver) raises the single SIGALRM and then enters waitpid with no
        Python bytecode in between, so the interpreter has flagged the signal but not run its handler.
        An unbounded wait stays blocked with the live child; bounded waits act on it within one poll."""
        source = self.base / "shim.c"
        source.write_text(self.SHIM)
        library = self.base / "shim.dylib"
        subprocess.run(["cc", "-shared", "-o", str(library), str(source)], check=True)
        for level in ("fast", "full"):
            with self.subTest(level=level):
                pidfile = self.base / f"window-{level}.pids"
                self.fixture_pids(pidfile)
                prelude = (
                    "import contextlib, ctypes, os, time\n"
                    "from pathlib import Path\n"
                    # The host side's readiness check, its own source, so both wait the same way.
                    f"{inspect.getsource(wait_for_pids)}"
                    f"lib = ctypes.CDLL({str(library)!r}, use_errno=True)\n"
                    "lib.wait_after_signal.argtypes = [ctypes.c_int] * 3\n"
                    "lib.wait_after_signal.argtypes.append(ctypes.POINTER(ctypes.c_int))\n"
                    "real, fired = os.waitpid, []\n"
                    "def waitpid(pid, flags):\n"
                    "    if fired:\n"
                    "        return real(pid, flags)\n"
                    "    fired.append(1)\n"
                    "    # the step and its child run once both PIDs are written\n"
                    f"    wait_for_pids(Path({str(pidfile)!r}), 2)\n"
                    "    status = ctypes.c_int(0)\n"
                    "    result = lib.wait_after_signal(pid, signal.SIGALRM, flags, ctypes.byref(status))\n"
                    "    if result < 0:\n"
                    "        raise OSError(ctypes.get_errno(), 'waitpid')\n"
                    "    return result, status.value\n"
                    "os.waitpid = waitpid"
                )
                code = self.build_driver_source(
                    self.hanging_step("hang", pidfile), level, watchdog=30.0, prelude=prelude
                )
                session = Session(self, code)
                _, errors = session.finish(seconds=BOUND)  # an unbounded wait fails here
                self.assertEqual(session.returncode, 75, errors)
                self.assertIn("killed and reaped. Exiting 75", errors)
                survivors = [
                    pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)
                ]
                self.assertEqual(survivors, [])

    def test_08t_the_standalone_doctor_interrupted_by_ctrl_c_ends_its_tool_group(self) -> None:
        """The reviewer's B3: `ck doctor` has no run state (no watchdog), yet an interrupted tool and
        its child must still be ended and reaped before the interrupt propagates."""
        pidfile = self.base / "standalone.pids"
        self.fixture_pids(pidfile)
        tools = self.base / "standalone-bin"
        tools.mkdir()
        fake = tools / "rustc"
        fake.write_text(f'#!/bin/bash\nsleep 300 &\necho "$$ $!" > {pidfile}\nwait\n')
        fake.chmod(0o755)
        code = textwrap.dedent(
            f"""
            import sys
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            check.doctor()
            """
        )
        process = subprocess.Popen(
            [sys.executable, "-c", code],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env={
                **clean_environment(),
                "PATH": f"{tools}:{os.environ['PATH']}",
                "CK_HUB": str(self.hub),
            },
        )
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)
        process.send_signal(signal.SIGINT)
        _, errors = process.communicate(timeout=30)
        self.assertIn("KeyboardInterrupt", errors)
        survivors = [pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)]
        self.assertEqual(survivors, [], "the interrupted standalone doctor left its tool running")

    def test_08v_the_glslc_probe_is_an_owned_group_and_leaves_no_descendant(self) -> None:
        """CK-95 review: `glslc --version` goes through `run`/`capture`, so its group is ended and reaped on every
        exit. A fake compiler leaves a sleeping descendant; none may survive a normal return, a nonzero exit, SIGTERM
        or Ctrl-C."""
        # A normal return (the fake prints a version and leaves its child behind).
        session, pidfile = self.glslc_probe_session("glslc-ok", "echo 'shaderc v9'")
        wait_for_pids(pidfile, 2)
        output, errors = session.finish()
        self.assertEqual(session.returncode, 0, errors)
        self.assertIn("glslc shaderc v9", output)
        self.assertEqual(self.survivors_of(pidfile), [], "a normal return left a descendant")
        # A nonzero exit: refused naming the compiler, and nothing survives.
        session, pidfile = self.glslc_probe_session("glslc-fail", "exit 3")
        wait_for_pids(pidfile, 2)
        _, errors = session.finish()
        self.assertNotEqual(session.returncode, 0)
        self.assertIn("does not run", errors)
        self.assertEqual(self.survivors_of(pidfile), [], "a nonzero exit left a descendant")
        # A hang, interrupted by either signal: the first cause decides the exit, and nothing survives.
        for sent, codes in (
            (signal.SIGTERM, (143, -signal.SIGTERM)),
            (signal.SIGINT, (130, -signal.SIGINT)),
        ):
            with self.subTest(sent=sent.name):
                session, pidfile = self.glslc_probe_session(f"glslc-hang-{sent.name}", "wait")
                wait_for_pids(pidfile, 2)
                time.sleep(0.2)
                session.send(sent)
                _, errors = session.finish()
                self.assertIn(session.returncode, codes, errors)
                self.assertEqual(
                    self.survivors_of(pidfile), [], f"{sent.name} left the compiler's descendant"
                )

    def test_08u_a_second_ctrl_c_during_the_standalone_doctors_cleanup_cannot_interrupt_it(
        self,
    ) -> None:
        """No run state, same rule: the first Ctrl-C is recorded and the group killed; a second one
        during the cleanup only appends. The interrupt propagates (exit 130) and nothing survives."""
        session, pidfile = self.standalone_doctor_session("standalone2", self.HOLD_WRAPPERS)
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)
        session.send(signal.SIGINT)
        session.until("CLEANUP-START")
        session.send(signal.SIGINT)  # the second Ctrl-C, during the cleanup
        session.until("HANDLED")
        session.release()
        _, errors = session.finish()
        self.assertIn(session.returncode, (-signal.SIGINT, 130), errors)
        survivors = [pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)]
        self.assertEqual(survivors, [], "the second Ctrl-C interrupted the standalone cleanup")

    def test_08q_a_steps_child_keeps_the_parents_signal_state(self) -> None:
        """The child starts with an empty blocked mask and default SIGTERM/SIGINT handling, and a real
        SIGTERM sent to it ends it with status -15 (nothing is masked or ignored around the spawn)."""
        pidfile, report = self.base / "state.pids", self.base / "state.report"
        self.fixture_pids(pidfile)
        body = (
            "import json, os, signal, time\n"
            "mask = sorted(int(n) for n in signal.pthread_sigmask(signal.SIG_BLOCK, []))\n"
            f"open({str(report)!r}, 'w').write(json.dumps({{'mask': mask,\n"
            "    'term_default': signal.getsignal(signal.SIGTERM) == signal.SIG_DFL,\n"
            "    'int': getattr(signal.getsignal(signal.SIGINT), '__name__', 'other')}))\n"
            f"open({str(pidfile)!r}, 'w').write(str(os.getpid()))\n"
            "time.sleep(300)\n"
        )
        step = self.step_source(body, name="state", levels=("fast",))
        process = subprocess.Popen(
            [sys.executable, "-c", self.build_driver_source(step, "fast", watchdog=30.0)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=clean_environment(),
        )
        (child,) = wait_for_pids(pidfile, 1)
        time.sleep(0.2)
        os.kill(child, signal.SIGTERM)  # straight to the child
        _, errors = process.communicate(timeout=30)
        shown = json.loads(report.read_text())
        self.assertEqual(shown, {"mask": [], "term_default": True, "int": "default_int_handler"})
        self.assertEqual(process.returncode, 1, errors)  # the step's own status, not a signal cause
        self.assertIn("SIGTERM", errors)

    def test_09_quick_runs_have_no_watchdog_and_a_slow_passing_step_is_not_killed(self) -> None:
        slow = self.step_source(
            "import time; time.sleep(1.5)", name="slow", levels=("quick", "fast")
        )
        result = self.driver(slow, level="quick", watchdog=0.3)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        fast = self.driver(slow, level="fast", watchdog=30.0)
        self.assertEqual(fast.returncode, 0, fast.stdout + fast.stderr)
        self.assertRegex(fast.stdout, r"check: step slow took 1\.\d s")

    def test_10_the_watchdog_leaves_ordinary_failures_at_exit_1(self) -> None:
        failing = self.step_source("raise SystemExit(3)", name="bad", levels=("fast",))
        result = self.driver(failing, level="fast", watchdog=30.0)
        self.assertEqual(result.returncode, 1)
        self.assertNotIn("watchdog", result.stderr)

    def test_10b_a_failed_doctor_exits_75_as_a_fault_of_the_machine(self) -> None:
        for name, error, level in (
            ("doctor", "RuntimeError", "planned"),
            ("doctor.graphics", "RuntimeError", "full"),
            ("doctor.graphics", "OSError", "fast"),  # a loader that is there but does not load
        ):
            with self.subTest(name=name, error=error, level=level):
                result = self.failing_action(name, error, level)
                self.assertEqual(result.returncode, 75, result.stdout + result.stderr)
                message, line = result.stderr.splitlines()[-2:]
                self.assertIn("the tool is missing", message)
                self.assertIn(f"step {name} failed", line)
                self.assertIn("a fault of the machine and not of a patch", line)
                self.assertIn(f"check {level}: {name} FAILED => FAIL", result.stdout)

    def test_10c_the_same_error_in_any_other_step_still_exits_1(self) -> None:
        result = self.failing_action("probe", "RuntimeError", "planned")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(result.stderr, "check: the tool is missing\n")

    def test_11_the_production_watchdog_is_fifteen_minutes_and_the_owner_only_groups_have_three_hours(
        self,
    ) -> None:
        # CK-514: every routine step has fifteen minutes; the owner-only groups (CK-513) have a limit of their own.
        self.assertEqual(check.WATCHDOG, 15 * 60)
        self.assertEqual(check.OWNER_WATCHDOG, 3 * 60 * 60)
        self.assertEqual(check.OWNER_ONLY_STEPS, OWNER_ONLY_STEPS)
        for step in check.STEPS:
            expected = check.OWNER_WATCHDOG if step.name in OWNER_ONLY_STEPS else check.WATCHDOG
            self.assertEqual(check.step_watchdog(step.name), expected, step.name)
        self.assertEqual(check.EX_TEMPFAIL, 75)

    def test_12_an_owner_only_step_outlives_the_routine_watchdog_and_a_routine_step_does_not(
        self,
    ) -> None:
        body = "import time; time.sleep(3)"
        owner = self.step_source(body, name="methods.year", levels=("full",))
        result = self.driver(owner, level="full", watchdog=1.0)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        routine = self.step_source(body, name="slow", levels=("full",))
        result = self.driver(routine, level="full", watchdog=1.0)
        self.assertEqual(result.returncode, check.EX_TEMPFAIL, result.stdout + result.stderr)
        self.assertIn("exceeded the 1 s watchdog", result.stderr + result.stdout)


if __name__ == "__main__":
    unittest.main()
