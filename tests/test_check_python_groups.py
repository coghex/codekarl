"""CK-842: the Python groups of a batch's combined check run side by side. Real processes, with small stand-ins for the groups."""

import fcntl
import json
import os
import signal
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from collections.abc import Sequence
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check
from gate import batch

TOOLS = Path(__file__).resolve().parents[1] / "tools"
AGENT = str(Path.home() / "work/codekarl")
GROUPS = [name for name, _ in check.UNITTEST_GROUPS]
BOUND = 20.0  # seconds any handshake may take before the test fails

# A stand-in for one test module: `CHILD FOLDER NAME ACTION... MODULE`. It writes down its start and its end, and in between does its actions.
CHILD = f"""
import json, os, signal, subprocess, sys, time
from pathlib import Path
folder, name, actions = Path(sys.argv[1]), sys.argv[2], sys.argv[3:-1]
STUBBORN = (
    "import signal, sys, time; from pathlib import Path; "
    "signal.signal(signal.SIGTERM, lambda *_: Path(sys.argv[1]).touch()); "
    "print('ready', flush=True); time.sleep(600)"
)
def event(what):
    line = json.dumps([what, name]) + "\\n"
    descriptor = os.open(folder / "events", os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
    os.write(descriptor, line.encode())
    os.close(descriptor)
def held():
    found = []
    for descriptor in range(3, 64):
        try:
            status = os.fstat(descriptor)
        except OSError:
            continue
        found.append([status.st_dev, status.st_ino])
    return found
print("output of", name, flush=True)
print("errors of", name, file=sys.stderr, flush=True)
helper = None
if "helper" in actions:
    helper = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(600)"]).pid
if "stubborn" in actions:  # it outlives this process, and the first signal that asks it to end
    left = subprocess.Popen([sys.executable, "-c", STUBBORN, folder / "asked"], stdout=subprocess.PIPE)
    left.stdout.readline()
    helper = left.pid
if "calm" in actions:
    signal.signal(signal.SIGTERM, lambda *_: os._exit(0))
(Path(os.environ["TMPDIR"]) / "left").write_text("left behind")
facts = {{"pid": os.getpid(), "helper": helper, "folder": os.environ["TMPDIR"], "held": held()}}
event("start")
(folder / "new").joinpath(name).write_text(json.dumps(facts))
os.rename(folder / "new" / name, folder / "started" / name)
for action in actions:
    word, _, value = action.partition("=")
    if word == "wait":
        deadline = time.monotonic() + {BOUND}
        while not (folder / value).exists():
            if time.monotonic() > deadline:
                sys.exit(f"no {{value}}")
            time.sleep(0.01)
    elif word == "much":
        sys.stderr.write("x" * 300000 + "\\n")
    elif word == "sleep":
        time.sleep(float(value))
    elif word == "exit":
        sys.exit(int(value))
event("end")
(folder / "ended" / name).touch()
"""

# For the driver: the first pause of the loop lasts until the first two commands have both exited.
BOTH_EXITED = """
pause = check.time.sleep
def until_both_exited(seconds):
    check.time.sleep = pause
    leaders = {leader.pid for leader in check._own.beside[:2]}
    while len([1 for pid, _, state in check.processes() if pid in leaders and state[0] == 'Z']) < 2:
        pause(0.02)
check.time.sleep = until_both_exited
"""

# For the driver: at SIGUSR1 the time of every step is over.
TIME_IS_OVER = """
def time_is_over(*_):
    check.step_watchdog = lambda name: 0.0
    signal.raise_signal(signal.SIGALRM)
signal.signal(signal.SIGUSR1, time_is_over)
"""
# In every driver: a signal for a process group that has gone is written down, and fails the test. Its number may be another's by then.
WATCH = """
real_killpg = os.killpg
def killpg(group, number):
    try:
        real_killpg(group, number)
    except ProcessLookupError:
        os.write(2, b"signalled a group that had gone\\n")
        raise
os.killpg = killpg
"""


def clean_environment(**extra: str) -> dict[str, str]:
    """The caller's environment without what would make a run a batch, or let it use the signing agent."""
    batch_only = {"CK_CI_LOCK_FD", "CK_CHAT_INPUTS", "CK_REQUIRE_FULL_SPEC", "CK_SIGNING_ACTIVE"}
    env = {key: value for key, value in os.environ.items() if key not in batch_only}
    return {**env, **extra}


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


class Rows(unittest.TestCase):
    def test_01_the_rows_hold_every_python_group_once(self) -> None:
        names = [step.name for step in check.STEPS]
        self.assertEqual(check.row_problems(names), [])
        self.assertTrue(check.row_problems([*names, "unittest-new"]))
        self.assertTrue(check.row_problems([name for name in names if name != "unittest-map"]))
        twice = (*check.UNITTEST_ROWS, ("map",))
        with (
            mock.patch.object(check, "UNITTEST_ROWS", twice),
            self.assertRaisesRegex(RuntimeError, "UNITTEST_ROWS names"),
        ):
            check.verify_catalog()

    def test_02_the_groups_that_build_are_the_ones_named(self) -> None:
        """The analyzer's tests wait for the Cargo builds. Under another name they would not."""
        groups = dict(check.UNITTEST_GROUPS)
        self.assertIn(check.ANALYZER_TESTS.removesuffix(".py"), groups["bootstrap"])
        analyzer = check.unittest_step("bootstrap", groups["bootstrap"]).commands()
        self.assertIn(check.ANALYZER_TESTS, [command[-1] for command in analyzer])
        self.assertLessEqual(set(check.CARGO_TEST_STEPS), {step.name for step in check.STEPS})


class Fixture(unittest.TestCase):
    """A hub, a copy, and a driver that runs `check.execute` over stand-ins."""

    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory(prefix="ck-python-groups-")
        self.addCleanup(temporary.cleanup)
        self.base = Path(os.path.realpath(temporary.name))
        self.hub, self.copy = self.base / "hub", self.base / "copy"
        self.scratch, self.marks = self.base / "scratch", self.base / "marks"
        for folder in (self.hub / ".pipeline", self.copy, self.scratch):
            folder.mkdir(parents=True)
        for name in ("new", "started", "ended"):
            (self.marks / name).mkdir(parents=True)
        self.lock = self.hub / ".pipeline/ci.lock"
        self.lock.touch()
        self.descriptor = os.open(self.lock, os.O_RDWR)
        self.addCleanup(os.close, self.descriptor)
        fcntl.flock(self.descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        self.child = self.base / "child.py"
        self.child.write_text(CHILD)
        self.log = self.base / "log"

    def start(
        self,
        steps: Sequence[tuple[str, Sequence[str]]],
        *,
        prelude: str = "",
        in_batch: bool = True,
        agent: str = AGENT,
    ) -> subprocess.Popen[bytes]:
        """Run `check.execute` over stand-ins. A step is its name and its commands; a command is its actions, and may end with a module."""
        made = []
        for name, commands in steps:
            rows = []
            for number, command in enumerate(commands, 1):
                actions = command.split()
                if not actions or not actions[-1].endswith(".py"):
                    actions.append("test_probe.py")
                probe = f"{name.removeprefix('unittest-')}.{number}"
                rows.append(
                    [sys.executable, str(self.child), str(self.marks), probe, *actions]
                    if command != "missing"
                    else [str(self.base / "no-such-program")]
                )
            made.append((name, rows))
        code = textwrap.dedent(
            """
            import os, signal, subprocess, sys
            from pathlib import Path
            sys.path.insert(0, {tools!r})
            import check
            from gate import lease
            lease.acquire(Path({copy!r}))
            {prelude}
            signal.signal(signal.SIGTERM, check.terminate)
            steps = [check.Step(name, check.FAST, lambda rows=rows: rows) for name, rows in {made!r}]
            sys.exit(check.execute(Path({copy!r}), Path({hub!r}), "planned", steps))
            """
        ).format(
            tools=str(TOOLS),
            copy=str(self.copy),
            hub=str(self.hub),
            made=made,
            prelude=WATCH + TIME_IS_OVER + prelude,
        )
        env = clean_environment(CK_SIGNING_ACTIVE=agent, TMPDIR=str(self.scratch))
        descriptors: tuple[int, ...] = ()
        if in_batch:
            descriptors = (self.descriptor,)
            env["CK_CI_LOCK_FD"] = str(self.descriptor)
        with self.log.open("wb") as log:
            process = subprocess.Popen(
                [sys.executable, "-c", code],
                stdout=log,
                stderr=subprocess.STDOUT,
                env=env,
                pass_fds=descriptors,
            )
        self.addCleanup(self.kill, process)
        return process

    def kill(self, process: subprocess.Popen[bytes]) -> None:
        """Whatever a failed test left goes: the driver, and the groups of the stand-ins that still run."""
        if process.poll() is None:
            process.kill()
            process.wait()
        for facts in self.started().values():
            for pid in (facts["pid"], facts["helper"]):
                if isinstance(pid, int) and alive(pid):
                    os.kill(pid, signal.SIGKILL)

    def finish(self, process: subprocess.Popen[bytes]) -> tuple[int, str]:
        status = process.wait(timeout=1.5 * BOUND)
        log = self.log.read_text()
        self.assertNotIn("signalled a group that had gone", log)
        return status, log

    def started(self) -> dict[str, dict[str, object]]:
        return {
            path.name: json.loads(path.read_text()) for path in (self.marks / "started").iterdir()
        }

    def events(self) -> list[tuple[str, str]]:
        rows = (self.marks / "events").read_text().splitlines()
        return [(what, name) for what, name in map(json.loads, rows)]

    def most_at_once(self) -> int:
        running, most = 0, 0
        for what, _ in self.events():
            running += 1 if what == "start" else -1
            most = max(most, running)
        return most

    def wait_for(self, *names: str) -> None:
        deadline = time.monotonic() + BOUND
        while not all((self.marks / name).exists() for name in names):
            if time.monotonic() > deadline:
                self.fail(f"no start of {names}: {self.log.read_text()}")
            time.sleep(0.01)

    def nothing_is_left(self) -> None:
        for name, facts in self.started().items():
            for pid in (facts["pid"], facts["helper"]):
                self.assertFalse(isinstance(pid, int) and alive(pid), f"{name} left process {pid}")
        self.assertEqual(list(self.scratch.iterdir()), [])


class OneAfterAnother(Fixture):
    def test_other_runs_stay_as_they_were(self) -> None:
        steps = [("unittest-check", ["sleep=0.2"]), ("unittest-batch", ["sleep=0.2"])]
        old = "vars(os).pop('waitid', None)"  # macOS before Python 3.13
        for in_batch, agent, prelude in (
            (False, AGENT, ""),
            (True, str(self.hub), ""),
            (True, AGENT, old),
        ):
            with self.subTest(in_batch=in_batch, agent=agent, prelude=prelude):
                (self.marks / "events").unlink(missing_ok=True)
                process = self.start(steps, in_batch=in_batch, agent=agent, prelude=prelude)
                status, log = self.finish(process)
                self.assertEqual(status, 0, log)
                self.assertEqual(self.most_at_once(), 1)
                self.assertNotIn("the Python groups took", log)


@unittest.skipUnless(hasattr(os, "waitid"), "without os.waitid the groups run one after another")
class SideBySide(Fixture):
    def test_01_three_run_at_once_each_in_its_own_folder_and_the_log_reads_in_order(self) -> None:
        together = "wait=started/check.1 wait=started/batch.1 wait=started/map.1"
        commands = {name: [""] for name in GROUPS}
        commands["check"] = commands["batch"] = commands["map"] = [f"{together} much", ""]
        # The analyzer's tests are next while lints still runs, and must wait for it.
        commands["bootstrap"] = ["", "test_check_tools.py"]
        commands["lints"] = ["wait=ended/bootstrap.1 sleep=0.5"]
        steps = [(f"unittest-{name}", commands[name]) for name in GROUPS]
        steps = [("economy.core", [""]), *steps, ("mypy", [""])]
        status, log = self.finish(self.start(steps))
        self.assertEqual(status, 0, log[-3000:])

        events = self.events()
        self.assertEqual(self.most_at_once(), 3)
        self.assertEqual(events[:2], [("start", "economy.core.1"), ("end", "economy.core.1")])
        self.assertEqual(events[-2:], [("start", "mypy.1"), ("end", "mypy.1")])
        self.assertLess(events.index(("end", "lints.1")), events.index(("start", "bootstrap.2")))
        for row in check.UNITTEST_ROWS:
            expected = [f"{name}.{n}" for name in row for n in range(1, len(commands[name]) + 1)]
            seen = [name for what, name in events if what == "start" and name in expected]
            self.assertEqual(seen, expected)

        folders: dict[str, set[object]] = {}
        kept = [[one.st_dev, one.st_ino] for one in (self.lock.stat(), self.copy.stat())]
        for name, facts in self.started().items():
            folders.setdefault(name.rpartition(".")[0], set()).add(facts["folder"])
            held = facts["held"]
            assert isinstance(held, list)
            for each in kept:  # the CI lock and the lease of the copy
                self.assertIn(each, held)
        self.assertEqual({len(found) for found in folders.values()}, {1})
        self.assertEqual(len(set.union(*folders.values())), len(steps))
        self.nothing_is_left()

        order = [
            f"{name.removeprefix('unittest-')}.{n}"
            for name, each in steps
            for n in range(1, len(each) + 1)
        ]
        for word in ("output", "errors"):
            said = [line for line in log.splitlines() if line.startswith(f"{word} of ")]
            self.assertEqual(said, [f"{word} of {name}" for name in order])
        self.assertEqual(log.count("x" * 300000 + "\n"), 3)
        timing = batch.timing_from_log(log, "0" * 64)
        self.assertIsInstance(timing, dict, timing)
        self.assertRegex(log, r"(?m)^check: the Python groups took \d+\.\d s together$")

    def test_02_a_part_of_the_groups_runs_too(self) -> None:
        steps = [("unittest-catalog", [""]), ("unittest-bootstrap", ["test_check_tools.py"])]
        status, log = self.finish(self.start(steps))
        self.assertEqual(status, 0, log)
        self.assertIn("the Python groups took", log)

    def failing(self, how: str) -> list[tuple[str, list[str]]]:
        """Batch goes wrong while check and catalog run, and after map has passed."""
        return [
            ("unittest-map", [""]),
            ("unittest-batch", [f"wait=started/check.1 wait=started/catalog.1 {how}", "", ""]),
            ("unittest-catalog", ["helper sleep=600", ""]),
            # It answers the end with a clean exit, and has not passed all the same.
            ("unittest-check", ["calm helper sleep=600"]),
            ("unittest-lease", [""]),
            ("mypy", [""]),
        ]

    def test_03_a_failure_ends_the_others_and_no_ended_group_counts_as_passed(self) -> None:
        for how, second in (("exit=3", ""), ("", "missing")):
            with self.subTest(how=how, second=second):
                for path in (*self.marks.glob("started/*"), *self.marks.glob("ended/*")):
                    path.unlink()
                steps = self.failing(how)
                steps[1][1][1] = second
                status, log = self.finish(self.start(steps))
                self.assertEqual(status, 1, log)
                started = {"map.1", "batch.1", "catalog.1", "check.1"}
                self.assertEqual(set(self.started()), started)
                self.nothing_is_left()
                self.assertIn("output of catalog.1", log)
                self.assertIn("check: step unittest-map took ", log)
                self.assertEqual(log.count("check: step "), 1)
                if second:
                    self.assertIn("no-such-program", log)
                    continue
                self.assertIn("returned non-zero exit status 3", log)
                self.assertTrue(
                    log.endswith(
                        "check planned: unittest-map ok, unittest-batch FAILED, unittest-catalog cancelled, "
                        "unittest-check cancelled, unittest-lease not run, mypy not run => FAIL\n"
                    ),
                    log,
                )

    def test_04_every_step_has_its_own_time_limit(self) -> None:
        steps = [
            ("unittest-check", [""]),
            ("unittest-lints", ["helper sleep=600"]),
            ("unittest-batch", ["helper sleep=600"]),
            ("mypy", [""]),
        ]
        limits = "check.step_watchdog = lambda name: 2.0 if name == 'unittest-lints' else 900.0"
        status, log = self.finish(self.start(steps, prelude=limits))
        self.assertEqual(status, 75, log)
        self.assertRegex(log, r"check: step unittest-lints exceeded the 2 s watchdog after \d")
        self.assertIn("its process group was killed and reaped", log)
        self.assertIn("unittest-lints TIMEOUT, unittest-batch cancelled, mypy not run => FAIL", log)
        self.nothing_is_left()

    def test_04b_an_alarm_that_comes_late_blames_nobody(self) -> None:
        """It was set for check, which has passed when it comes: right before and right after it is set for the next."""
        stale = (
            "real, fell = check.PythonGroups.arm, []\n"
            "def arm(self):\n"
            "    now = not fell and any(group.took is not None for group in self.groups.values())\n"
            "    if now:\n"
            "        fell.append(1)\n"
            "        signal.raise_signal(signal.SIGALRM)\n"
            "    real(self)\n"
            "    if now: signal.raise_signal(signal.SIGALRM)\n"
            "check.PythonGroups.arm = arm\n"
        )
        steps = [("unittest-check", [""]), ("unittest-batch", ["wait=ended/check.1 sleep=0.3"])]
        status, log = self.finish(self.start(steps, prelude=stale))
        self.assertEqual(status, 0, log)
        self.assertIn("unittest-check ok, unittest-batch ok => PASS", log)

    def test_05_a_signal_ends_them_all(self) -> None:
        during_a_start = (
            "real, made = subprocess.Popen, []\n"
            "def spawn(*arguments, **options):\n"
            "    made.append(real(*arguments, **options))\n"
            "    if len(made) == 3: os.kill(os.getpid(), signal.SIGTERM)\n"
            "    return made[-1]\n"
            "check.subprocess.Popen = spawn"
        )
        names = ("check", "batch", "map")
        steps = [(f"unittest-{name}", ["helper sleep=600", ""]) for name in names]
        for sent, prelude, expected in (
            (signal.SIGTERM, "", (143,)),
            (signal.SIGINT, "", (130, -signal.SIGINT)),
            (None, during_a_start, (143,)),
        ):
            with self.subTest(sent=sent):
                for path in self.marks.glob("started/*"):
                    path.unlink()
                process = self.start(steps, prelude=prelude)
                if sent is not None:
                    self.wait_for(*(f"started/{name}.1" for name in names))
                    process.send_signal(sent)
                status, log = self.finish(process)
                self.assertIn(status, expected, log)
                self.assertNotIn("took", log)
                self.assertNotIn("PASS", log)
                self.assertFalse(any(name.endswith(".2") for name in self.started()))
                self.nothing_is_left()

    def test_06_only_the_folder_of_a_group_that_may_still_run_stays(self) -> None:
        unsure = (
            "check.GRACE = check.KILL_PATIENCE = 0.1\n"
            "real = check.live_members\n"
            "def members(number):\n"
            "    unsure = any(one.pid == number and 'catalog.1' in one.args for one in check._own.beside)\n"
            "    return [number] if unsure else real(number)\n"
            "check.live_members = members\n"
        )
        status, log = self.finish(self.start(self.failing("exit=3"), prelude=unsure))
        self.assertEqual(status, 1, log)
        folder = Path(str(self.started()["catalog.1"]["folder"]))
        self.assertEqual(list(self.scratch.iterdir()), [folder])
        self.assertIn(f"ck: left the temp folder {folder}", log)
        self.assertIn("unittest-batch FAILED, unittest-catalog cancelled", log)

    def test_07_a_failure_seen_together_with_a_pass_comes_first(self) -> None:
        for after in ([], [""]):
            with self.subTest(after=after):
                for path in self.marks.glob("started/*"):
                    path.unlink()
                steps = [
                    ("unittest-check", ["", *after]),
                    ("unittest-batch", ["wait=started/map.1 exit=3"]),
                    ("unittest-map", ["helper sleep=600"]),
                ]
                status, log = self.finish(self.start(steps, prelude=BOTH_EXITED))
                self.assertEqual(status, 1, log)
                self.assertEqual(set(self.started()), {"check.1", "batch.1", "map.1"})
                self.assertIn("unittest-check cancelled, unittest-batch FAILED", log)
                self.assertNotIn("check: step", log)
                self.nothing_is_left()

    def test_08_a_cause_reaches_all_while_the_rest_of_one_is_being_ended(self) -> None:
        # What check left does not end when it is asked to, and the runner would ask for five minutes.
        patient = "check.GRACE = 300.0"
        # Or its end takes until what batch has started is gone.
        blocked = (
            "import json\n"
            "real = check.live_members\n"
            "def lives(pid):\n"
            "    try: os.kill(pid, 0)\n"
            "    except ProcessLookupError: return False\n"
            "    return True\n"
            "def members(number):\n"
            "    if any(one.pid == number and 'check.1' in one.args for one in check._own.beside):\n"
            f"        marks = Path({str(self.marks)!r})\n"
            "        helper = json.loads((marks / 'started/batch.1').read_text())['helper']\n"
            "        (marks / 'asked').touch()\n"
            "        while lives(helper): check.time.sleep(0.02)\n"
            "    return real(number)\n"
            "check.live_members = members\n"
        )
        after_batch = "helper wait=started/batch.1"
        for prelude, check_does, batch_does in (
            (patient, "stubborn", "helper sleep=600"),
            (blocked, after_batch, "helper sleep=600"),
            # Batch itself has passed too, and only what it left still runs.
            (blocked + BOTH_EXITED, after_batch, "helper"),
        ):
            for sent, expected in ((signal.SIGTERM, 143), (signal.SIGUSR1, 75)):  # or a time limit
                with self.subTest(sent=sent, check=check_does, batch=batch_does):
                    for path in (*self.marks.glob("started/*"), *self.marks.glob("asked")):
                        path.unlink()
                    steps = [
                        ("unittest-check", [check_does, ""]),
                        ("unittest-batch", [batch_does, ""]),
                    ]
                    process = self.start(steps, prelude=prelude)
                    self.wait_for("asked", "started/batch.1")
                    process.send_signal(sent)
                    status, log = self.finish(process)
                    self.assertEqual(status, expected, log)
                    self.assertEqual(set(self.started()), {"check.1", "batch.1"})
                    self.assertNotIn("took", log)
                    self.nothing_is_left()

    def test_08b_a_group_that_has_gone_is_signalled_no_more(self) -> None:
        """Both have passed. The signal comes when one of them has just been reaped; `WATCH` sees whom it reaches."""
        at_the_end = (
            "real = check.PythonGroups.end\n"
            "def end(self, group):\n"
            "    now = group.process is not None and WHEN in group.process.args\n"
            "    cleaned = real(self, group)\n"
            "    if now: os.kill(os.getpid(), signal.SIGTERM)\n"
            "    return cleaned\n"
            "check.PythonGroups.end = end\n"
        )
        for when in ("check.1", "batch.1"):
            for left in ("", "helper"):
                with self.subTest(when=when, left=left):
                    for path in self.marks.glob("started/*"):
                        path.unlink()
                    steps = [("unittest-check", [left]), ("unittest-batch", [left])]
                    prelude = f"WHEN = {when!r}\n{at_the_end}{BOTH_EXITED}"
                    status, log = self.finish(self.start(steps, prelude=prelude))
                    self.assertEqual(status, 143, log)
                    self.assertNotIn("PASS", log)
                    self.nothing_is_left()

    def test_08c_no_list_of_processes_leaves_nothing_and_signals_nobody_else(self) -> None:
        """One look at the processes fails while batch is ended: the first, or a later one. Then it is ended again."""
        broken = (
            "real, looks = check.live_members, []\n"
            "def members(number):\n"
            "    if any(one.pid == number and 'batch.1' in one.args for one in check._own.beside):\n"
            "        looks.append(1)\n"
            "        if len(looks) == WHICH: raise RuntimeError('no list of processes')\n"
            "    return real(number)\n"
            "check.live_members = members\n"
        )
        for which in (1, 2, 3):
            with self.subTest(which=which):
                for path in self.marks.glob("started/*"):
                    path.unlink()
                steps = [
                    ("unittest-check", ["helper sleep=600"]),
                    ("unittest-batch", ["helper wait=started/check.1"]),
                ]
                status, log = self.finish(self.start(steps, prelude=f"WHICH = {which}\n{broken}"))
                self.assertEqual(status, 1, log)
                self.assertIn("check: no list of processes", log)
                self.assertIn("unittest-check cancelled, unittest-batch FAILED => FAIL", log)
                self.nothing_is_left()

    def test_09_what_comes_after_a_failure_does_not_replace_it(self) -> None:
        for how, said in (
            ("exit=3", "returned non-zero exit status 3"),
            ("missing", "no-such-program"),
        ):
            for sent in (signal.SIGTERM, signal.SIGINT, signal.SIGUSR1):
                with self.subTest(how=how, sent=sent):
                    for path in (*self.marks.glob("started/*"), *self.marks.glob("asked")):
                        path.unlink()
                    # Check leaves a process that stays when it is asked to end, so the signal comes during the cleanup.
                    first = "wait=started/check.1"
                    failing = [first, how] if how == "missing" else [f"{first} {how}"]
                    steps = [
                        ("unittest-check", ["stubborn sleep=600"]),
                        ("unittest-batch", failing),
                    ]
                    process = self.start(steps, prelude="check.GRACE = 300.0")
                    self.wait_for("asked")
                    process.send_signal(sent)
                    status, log = self.finish(process)
                    self.assertEqual(status, 1, log)
                    self.assertIn(said, log)
                    self.assertNotIn("watchdog after", log)
                    self.nothing_is_left()


if __name__ == "__main__":
    unittest.main()
