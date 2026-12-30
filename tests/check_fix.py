"""Shared harness and fixtures for the `tools/check.py` test suite."""

import contextlib
import fcntl
import os
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import NoReturn

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import check
import environment

TOOLS = Path(__file__).resolve().parents[1] / "tools"

REPO = Path(__file__).resolve().parents[1]

ALL = ("quick", "fast", "full")

UNITTEST_STEPS = (
    "unittest-map",
    "unittest-batch",
    "unittest-catalog",
    "unittest-check",
    "unittest-lints",
    "unittest-waters",
    "unittest-network",
    "unittest-bootstrap",
    "unittest-lease",
)

OWNER_ONLY_STEPS = ("travel.scale", "methods.year")

RUST_STEPS = (
    "rust.core",
    "rust.app",
    "rust.app-default",
    "metal.isolation",
    "metal.gpu",
    "app.metal-gpu",
    "native.window",
    "app.native-window",
    "render2d.metal-window",
    "metal.window-core",
    "metal.window-scene",
    "metal.window-compat",
    "metal.window-instanced",
    "travel.scale",
    "methods.year",
    "input.core",
    "map.core",
    "sim.core",
    "economy.core",
    "render2d.core",
    "resources.core",
    "glfw.core",
    "glfw.window",
    "vulkan.isolation",
    "vulkan.gpu",
    "vulkan.window",
    "render2d.vulkan-window",
    "vulkan.app",
)

VULKAN_OPTIONAL_STEPS = (
    "glfw.window",
    "vulkan.gpu",
    "vulkan.window",
    "render2d.vulkan-window",
    "vulkan.app",
)

FULL_SPEC_STEPS = {
    "rust.core",
    "rust.app",
    "metal.gpu",
    "app.metal-gpu",
    "native.window",
    "app.native-window",
    "app.ui-witness",
    "render2d.metal-window",
    "metal.window-core",
    "metal.window-scene",
    "metal.window-compat",
    "metal.window-instanced",
}  # the all-features groups

ANALYZER_STEPS = {
    "doc",
    *FULL_SPEC_STEPS,
    "metal.isolation",
    "input.core",
    "vulkan.isolation",
    "render2d.core",
    "render2d.vulkan-window",
    "resources.core",
    "glfw.core",
    "glfw.window",
    "vulkan.gpu",
    "vulkan.window",
    "vulkan.app",
}  # they share the build-script unit

REAL_CHECK_ARGUMENTS = ["--group", *check.REAL_TOOLCHAIN_GROUPS]

BOUND = 10.0  # seconds any handshake with a driver may take before the test fails

RELEASE = (
    "import os, select, sys\n"
    "def emit(*words):\n"
    "    # os.write, never print: a handler (or the wrapper it runs) that prints while the main thread is inside\n"
    "    # print() on the same buffered stdout raises 'reentrant call inside <_io.BufferedWriter>' into the\n"
    "    # interrupted code (CK-89), and one write per line cannot interleave within a line.\n"
    "    os.write(1, (' '.join(map(str, words)) + '\\n').encode())\n"
    "def wait_released():\n"
    "    while not select.select([sys.stdin], [], [], 0.05)[0]:\n"
    "        pass\n"
    "    sys.stdin.readline()\n"
)

TOOLCHAIN_INPUTS = (
    ".cargo",
    ".ck-hub",
    ".ignore",
    "Cargo.lock",
    "Cargo.toml",
    "apps",
    "assets",
    "clippy.toml",
    "crates",
    "pyproject.toml",
    "rust-toolchain.toml",
    "scripts",
    "specs",
    "stubs",
    "tests",
    "tools",
)

SCRATCH = shutil.ignore_patterns("target", ".pijul", ".ruff_cache", "__pycache__", ".git")


class Session:
    """A driver process with lossless, bounded line reads and a cleanup that always ends it.

    Every read has a deadline and fails the test with what the driver had printed, so a missed
    handshake can no longer hang the suite; the driver is killed in a cleanup whatever happens."""

    def __init__(
        self,
        test: unittest.TestCase,
        code: str,
        *,
        env: Mapping[str, str] | None = None,
        stdin: bool = False,
    ) -> None:
        self.test = test
        self.seen: list[str] = []
        self.pending = b""
        self.process = subprocess.Popen(
            [sys.executable, "-c", code],
            stdin=subprocess.PIPE if stdin else None,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
            env=env or clean_environment(),
        )
        test.addCleanup(self.close)

    def send(self, number: int) -> None:
        self.process.send_signal(number)

    def read_line(self, seconds: float = BOUND, wanted: str = "a line") -> str:
        stdout = self.process.stdout
        assert stdout is not None
        deadline = time.monotonic() + seconds
        while b"\n" not in self.pending:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([stdout], [], [], left)[0]:
                self.give_up(f"no {wanted} within {seconds:g} s")
            chunk = os.read(stdout.fileno(), 4096)
            if not chunk:
                self.give_up(f"the driver ended before {wanted}")
            self.pending += chunk
        line, _, self.pending = self.pending.partition(b"\n")
        self.seen.append(line.decode().strip())
        return self.seen[-1]

    def until(self, marker: str, seconds: float = BOUND) -> list[str]:
        """Read lines until `marker` has been printed; returns the lines read."""
        lines: list[str] = []
        while not lines or lines[-1] != marker:
            lines.append(self.read_line(seconds, repr(marker)))
        return lines

    def release(self) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(b"\n")
        self.process.stdin.flush()

    def give_up(self, why: str) -> NoReturn:
        self.process.kill()
        try:
            _, errors = self.process.communicate(timeout=3)
        except subprocess.TimeoutExpired:  # the step's own processes still hold the pipes
            errors = b"(not available: the step's processes still hold the pipe)"
        self.test.fail(f"{why}; the driver had printed {self.seen}; stderr: {errors.decode()}")

    def finish(self, seconds: float = 30) -> tuple[str, str]:
        """The driver's remaining stdout and its stderr (both text) once it has ended."""
        try:
            output, errors = self.process.communicate(timeout=seconds)
        except subprocess.TimeoutExpired:
            self.give_up(f"the driver did not end within {seconds:g} s")
        return (self.pending + output).decode(), errors.decode()

    @property
    def returncode(self) -> int | None:
        return self.process.returncode

    def close(self) -> None:
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        for pipe in (self.process.stdin, self.process.stdout, self.process.stderr):
            if pipe:
                pipe.close()


def table(value: object) -> dict[str, object]:
    """A TOML table, checked rather than assumed."""
    assert isinstance(value, dict)
    return value


def names(value: object) -> list[str]:
    """A TOML array of strings, checked rather than assumed."""
    assert isinstance(value, list)
    assert all(isinstance(item, str) for item in value)
    return value


def clean_environment(**extra: str) -> dict[str, str]:
    """The caller's environment with every variable that would make a run a batch removed."""
    env = {
        key: value
        for key, value in os.environ.items()
        if key not in {"CK_CI_LOCK_FD", "CK_CHAT_INPUTS", "CK_REQUIRE_FULL_SPEC"}
        and not key.startswith("CARGO_")
    }
    env.update(extra)
    return env


class CheckFixture(unittest.TestCase):
    """A fixture hub, copies and a driver that runs `check.execute` with cheap fixture steps."""

    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="ck-check-levels-")
        self.addCleanup(self.temp.cleanup)
        self.base = Path(os.path.realpath(self.temp.name))
        self.hub = self.base / "hub"
        for name in ("checkpoints", "ci"):
            (self.hub / ".pipeline" / name).mkdir(parents=True)
        (self.hub / ".pipeline/ci.lock").touch()
        self.copy = self.base / "copy"
        self.copy.mkdir()

    def driver(  # noqa: PLR0913  # test helper with explicit scenario arguments
        self,
        steps: str,
        level: str = "full",
        root: Path | None = None,
        watchdog: float | None = None,
        prelude: str = "",
        timeout: float = 60,
        env: Mapping[str, str] | None = None,
        pass_fds: Sequence[int] = (),
    ) -> subprocess.CompletedProcess[str]:
        """Run check.execute in a real process; `steps` is Python source for a list of Step.
        `watchdog` shortens the per-step watchdog (test-only: it is a module constant); `prelude`
        is extra Python run in the driver before the steps are built."""
        code = self.build_driver_source(steps, level, root, watchdog, prelude)
        # Never the caller's environment: batch CI runs the suite with CK_CI_LOCK_FD, CK_CHAT_INPUTS
        # and CK_REQUIRE_FULL_SPEC inherited, and a nested check would refuse or change behaviour.
        return subprocess.run(
            [sys.executable, "-c", code],
            check=False,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=env or clean_environment(),
            pass_fds=pass_fds,
        )

    def build_driver_source(
        self,
        steps: str,
        level: str = "full",
        root: Path | None = None,
        watchdog: float | None = None,
        prelude: str = "",
    ) -> str:
        prelude = textwrap.indent(prelude, " " * 12).lstrip()  # multi-line preludes stay aligned
        return textwrap.dedent(
            f"""
            import signal, sys
            from pathlib import Path
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            from check import Step
            {"check.WATCHDOG = " + repr(watchdog) if watchdog is not None else ""}
            {prelude}
            steps = {steps}
            signal.signal(signal.SIGTERM, check.terminate)
            sys.exit(check.execute(Path({str(root or self.copy)!r}), Path({str(self.hub)!r}),
                                   {level!r}, steps=steps))
            """
        )

    def listing(self) -> dict[str, list[str]]:
        return {
            name: sorted(path.name for path in (self.hub / ".pipeline" / name).iterdir())
            for name in ("checkpoints", "ci")
        }

    def step_source(self, body: str, name: str = "probe", levels: Sequence[str] = ALL) -> str:
        """A one-command fixture step that runs `python -c body` with the step's environment."""
        return f"[Step({name!r}, {levels!r}, lambda: [[sys.executable, '-c', {body!r}]])]"


def process_state(pid: int) -> str:
    """The ps state of a pid ('' when it is gone; 'Z' while it is an unreaped zombie)."""
    return subprocess.run(
        ["ps", "-o", "stat=", "-p", str(pid)], check=False, capture_output=True, text=True
    ).stdout.strip()


def process_group_members(group: int) -> list[tuple[int, str]]:
    """The independent `ps` view of a process group, including zombies."""
    output = subprocess.run(
        ["ps", "-axo", "pid=,pgid=,stat="], check=True, capture_output=True, text=True
    ).stdout
    members: list[tuple[int, str]] = []
    for line in output.splitlines():
        try:
            pid, pgid, state = line.split()
        except ValueError:
            continue
        if pgid == str(group):
            members.append((int(pid), state))
    return members


def slot_free(path: Path) -> bool:
    descriptor = os.open(path, os.O_RDWR | os.O_CREAT)
    try:
        fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return False
    finally:
        os.close(descriptor)
    return True


def wait_for_pids(pidfile: Path, count: int, timeout: float = 30.0) -> list[int]:
    """The PIDs a fixture step wrote, once the file holds exactly `count` integers. The writers create
    the file before they write to it, so existence alone can show an empty file."""
    deadline = time.monotonic() + timeout
    content = None
    while True:
        with contextlib.suppress(FileNotFoundError):
            content = pidfile.read_text()
            fields = content.split()
            # ASCII digits only: `isdigit` alone accepts characters such as "²" that `int` rejects.
            if len(fields) == count and all(
                field.isascii() and field.isdigit() for field in fields
            ):
                return [int(field) for field in fields]
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"{pidfile} did not hold {count} PIDs within {timeout} s; last content: {content!r}"
            )
        time.sleep(0.01)


def process_table() -> dict[int, tuple[int, str]]:
    raw = subprocess.check_output(["ps", "-axo", "pid=,ppid=,command="], text=True)
    rows: dict[int, tuple[int, str]] = {}
    for line in raw.splitlines():
        parts = line.strip().split(None, 2)
        if len(parts) == 3:  # noqa: PLR2004  # a ps row has three fields
            rows[int(parts[0])] = (int(parts[1]), parts[2])
    return rows


def descendants(root_pid: int) -> dict[int, str]:
    rows = process_table()
    found: dict[int, str] = {}
    queue = [root_pid]
    while queue:
        parent = queue.pop()
        for pid, (ppid, command) in rows.items():
            if ppid == parent and pid not in found:
                found[pid] = command
                queue.append(pid)
    return found


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def observe_orphaned_slot(
    slot_is_free: Callable[[], bool], living_orphans: Callable[[], list[int]]
) -> tuple[list[int], bool]:
    """One observation of the slot an orphaned toolchain holds: `(violation, finished)`.

    The property is that the slot is never free while an orphan that inherited its descriptor
    lives. The slot is observed FIRST and the processes SECOND: a slot seen free followed by a
    process still alive means the process was alive throughout, so the slot really was free
    while it lived (`violation` names it); a slot seen held proves nothing, whatever lives or
    has just exited after it. Observing the processes first would call a normal exit between the
    two observations a violation: the slot is then correctly free while `living` still names
    the dead process. `finished` is a free slot with no orphan living.
    """
    free = slot_is_free()
    living = living_orphans()
    return (living if free else []), free and not living


def write_hub_marker(source: Path, copy: Path) -> None:
    """Give `copy` a `.ck-hub` marker naming the hub `source` resolves to (CK-37): a worker copy's
    marker is passed through, the root (the hub, with no marker) names itself."""
    (copy / ".ck-hub").write_text(f"{environment.hub_for(source)}\n")


def terminate_pids(pids: Sequence[int]) -> None:
    """Independent of the code under test: end these processes (bounded) and fail if any survives."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        for pid in pids:
            if process_state(pid):
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, sig)
        end = time.monotonic() + 5.0
        while time.monotonic() < end and any(process_state(pid) for pid in pids):
            time.sleep(0.05)
    survivors = [pid for pid in pids if process_state(pid)]
    if survivors:
        raise AssertionError(f"fixture processes survived SIGKILL: {survivors}")


class WatchdogBase(CheckFixture):
    """Shared process-group and signal-driver helpers for watchdog tests."""

    def process_group_tracker(self, path: Path) -> str:
        """Record every step process group in the driver, independently of fixture PID files."""
        return (
            "real_popen = check.subprocess.Popen\n"
            "class TrackedPopen(real_popen):\n"
            "    def __init__(self, *args, **kwargs):\n"
            "        super().__init__(*args, **kwargs)\n"
            "        if kwargs.get('process_group') == 0:\n"
            f"            with open({str(path)!r}, 'a') as groups:\n"
            "                groups.write(f'{self.pid}\\n')\n"
            "                groups.flush()\n"
            "check.subprocess.Popen = TrackedPopen"
        )

    def group_ids(self, path: Path) -> list[int]:
        if not path.exists():
            return []
        return [int(field) for field in path.read_text().split()]

    def live_group_members(self, path: Path) -> dict[int, list[int]]:
        return {
            group: [pid for pid, state in process_group_members(group) if not state.startswith("Z")]
            for group in self.group_ids(path)
        }

    def assert_no_live_group_members(self, path: Path) -> None:
        survivors = {group: pids for group, pids in self.live_group_members(path).items() if pids}
        self.assertEqual(survivors, {}, "the watchdog left step process groups running")

    def terminate_groups(self, path: Path) -> None:
        """Independent bounded cleanup for a negative control or an assertion failure."""
        groups = self.group_ids(path)
        for sent in (signal.SIGTERM, signal.SIGKILL):
            for group in groups:
                if any(not state.startswith("Z") for _, state in process_group_members(group)):
                    with contextlib.suppress(ProcessLookupError):
                        os.killpg(group, sent)
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline and any(
                not state.startswith("Z")
                for group in groups
                for _, state in process_group_members(group)
            ):
                time.sleep(0.05)
        survivors = self.live_group_members(path)
        survivors = {group: pids for group, pids in survivors.items() if pids}
        if survivors:
            raise AssertionError(f"fixture process groups survived SIGKILL: {survivors}")

    def hanging_step(
        self, name: str, pidfile: Path, levels: Sequence[str] = ("fast", "full")
    ) -> str:
        body = (
            "import os, subprocess, tempfile, time\n"
            "child = subprocess.Popen(['sleep', '300'])\n"
            f"pidfile = {str(pidfile)!r}\n"
            "with tempfile.NamedTemporaryFile('w', dir=os.path.dirname(pidfile), delete=False) as out:\n"
            "    out.write(f'{os.getpid()} {child.pid}\\n')\n"
            "os.replace(out.name, pidfile)\n"
            "time.sleep(300)\n"
        )
        return self.step_source(body, name=name, levels=levels)

    def fixture_pids(self, pidfile: Path) -> None:
        """Register an independent cleanup for the step's processes, whatever the code under test does."""
        self.addCleanup(
            lambda: terminate_pids(list(map(int, pidfile.read_text().split())))
            if pidfile.exists()
            else None
        )

    def expire_during_first_cleanup(self) -> str:
        return (
            "import os\n"
            "real = check.end_group\n"
            "calls = []\n"
            "def noisy(process):\n"
            "    if not calls:\n"
            "        calls.append(process.pid)\n"
            "        os.kill(os.getpid(), signal.SIGALRM)\n"
            "    return real(process)\n"
            "check.end_group = noisy"
        )

    def interrupted_driver(
        self,
        name: str,
        prelude: str,
        signals: Sequence[int],
        hold: bool = False,
        level: str = "fast",
    ) -> tuple[int | None, str, str, list[int]]:
        """A driver whose step hangs; `signals` are sent in order once the step runs. With `hold`,
        the cleanup waits (on a pipe, not a sleep) until every signal's handler has run."""
        pidfile = self.base / f"{name}.pids"
        self.fixture_pids(pidfile)
        code = self.build_driver_source(
            self.hanging_step("hang", pidfile), level, watchdog=30.0, prelude=prelude
        )
        session = Session(self, code, stdin=True)
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)  # the step's process is running; it only has to exist
        if hold:
            session.send(signals[0])
            session.until("CLEANUP-START")  # printed once the cleanup starts
            for number in signals[1:]:
                session.send(number)
            wanted = sum(1 for number in signals[1:] if number != signal.SIGALRM)
            for _ in range(wanted):  # one HANDLED line per SIGTERM or SIGINT sent after the first
                session.until("HANDLED")
            session.release()
        else:
            for number in signals:
                session.send(number)
        output, errors = session.finish()
        survivors = [pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)]
        return session.returncode, output, errors, survivors

    HOLD_WRAPPERS = (
        "import os\n"
        "real_end = check.end_group\n"
        "def held(process):\n"
        "    emit('CLEANUP-START')\n"
        "    wait_released()\n"
        "    return real_end(process)\n"
        "check.end_group = held\n"
        "real_term, real_int = check.terminate, check.interrupt\n"
        "def term(signum, frame):\n"
        "    real_term(signum, frame)\n"
        "    emit('HANDLED')\n"
        "def intr(signum, frame):\n"
        "    real_int(signum, frame)\n"
        "    emit('HANDLED')\n"
        "check.terminate, check.interrupt = term, intr\n"
    )

    HOLD = RELEASE + HOLD_WRAPPERS

    REENTRANT_STDOUT = (
        "import io, signal\n"
        "armed = []\n"
        "class Raw(io.RawIOBase):\n"
        "    def writable(self):\n"
        "        return True\n"
        "    def write(self, data):\n"
        "        if armed:\n"
        "            os.kill(os.getpid(), armed.pop())  # lands inside this buffered write\n"
        "        return os.write(1, bytes(data))\n"
        "sys.stdout = io.TextIOWrapper(io.BufferedWriter(Raw()), line_buffering=True)\n"
    )

    @staticmethod
    def reentrant_trigger(signal_name: str) -> str:
        """Layered over whatever `end_group` wrappers are installed: on its first entry it arms the signal and
        prints, so the signal lands inside this driver print, in the main thread, while the installed signal
        handlers (the wrappers under test) run. `TRIGGERED` counts the entries: a second one means the first
        was torn out of its print by an exception from the handler."""
        return (
            "fired = []\n"
            "inner = check.end_group\n"
            "def trigger(process):\n"
            "    emit('TRIGGERED')\n"
            "    if not fired:\n"
            "        fired.append(1)\n"
            f"        armed.append(signal.{signal_name})\n"
            "    print('IN-PRINT', flush=True)\n"
            "    return inner(process)\n"
            "check.end_group = trigger\n"
        )

    def drive(
        self, session: Session, pidfile: Path, script: Sequence[tuple[str, object]]
    ) -> list[str]:
        """Plays `script` ((`send`, signal), (`until`, marker) or (`release`, None)) against a session whose
        step has started, then returns every line the driver wrote."""
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)
        for action, argument in script:
            if action == "send":
                assert isinstance(argument, int)
                session.send(argument)
            elif action == "until":
                assert isinstance(argument, str)
                session.until(argument)
            else:
                session.release()
        output, _errors = session.finish()
        return session.seen + output.splitlines()

    def survivors_of(self, pidfile: Path) -> list[int]:
        return [pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)]

    def reentrant_driver(self, name: str, prelude: str) -> tuple[Session, Path]:
        pidfile = self.base / f"{name}.pids"
        self.fixture_pids(pidfile)
        code = self.build_driver_source(
            self.hanging_step("hang", pidfile), "fast", watchdog=30.0, prelude=prelude
        )
        return Session(self, code, stdin=True), pidfile

    OLD_PRINTING_WRAPPERS = (
        "import os\n"
        "real_end = check.end_group\n"
        "def held(process):\n"
        "    print('CLEANUP-START', flush=True)\n"
        "    wait_released()\n"
        "    return real_end(process)\n"
        "check.end_group = held\n"
        "real_int = check.interrupt\n"
        "def intr(signum, frame):\n"
        "    real_int(signum, frame)\n"
        "    print('HANDLED', flush=True)\n"
        "check.interrupt = intr\n"
    )

    NESTED = RELEASE + (
        "import os\n"
        "real_record = check.record_cause\n"
        "def record(state, cause):\n"
        "    real_record(state, cause)\n"
        "    emit('CAUSE', cause)\n"
        "check.record_cause = record\n"
        "real_term = check.terminate\n"
        "def term(signum, frame):\n"
        "    %s\n"
        "check.terminate = term\n"
        "real_end = check.end_group\n"
        "def held(process):\n"
        "    emit('CLEANUP-START')\n"
        "    wait_released()\n"
        "    return real_end(process)\n"
        "check.end_group = held\n"
    )

    PAUSED_AFTER = "real_term(signum, frame); emit('PAUSED'); wait_released()"

    PAUSED_BEFORE = "emit('PAUSED'); wait_released(); real_term(signum, frame)"

    def nested_signals(self, name: str, body: str) -> tuple[int | None, list[str], str, list[int]]:
        """SIGTERM enters a paused handler; SIGALRM is delivered while it is paused. Returns the
        driver's exit code and the order in which causes were recorded."""
        pidfile = self.base / f"{name}.pids"
        self.fixture_pids(pidfile)
        code = self.build_driver_source(
            self.hanging_step("hang", pidfile), "fast", watchdog=30.0, prelude=self.NESTED % body
        )
        session = Session(self, code, stdin=True)
        wait_for_pids(pidfile, 2)
        time.sleep(0.2)

        def read_until(marker: str) -> None:
            session.until(marker)

        session.send(signal.SIGTERM)
        read_until("PAUSED")
        session.send(signal.SIGALRM)  # delivered while the first handler is paused
        read_until("CAUSE expired")
        session.release()  # release the paused SIGTERM handler
        read_until("CLEANUP-START")
        session.release()  # release the cleanup
        _, errors = session.finish()
        causes = [line.split()[1] for line in session.seen if line.startswith("CAUSE")]
        survivors = [pid for pid in map(int, pidfile.read_text().split()) if process_state(pid)]
        return session.returncode, causes, errors, survivors

    SHIM = (
        "#include <signal.h>\n#include <sys/wait.h>\n#include <unistd.h>\n"
        "int wait_after_signal(int pid, int sig, int flags, int *status) {\n"
        "    kill(getpid(), sig);  /* the C-level handler only flags it; no Python runs before the wait */\n"
        "    return waitpid(pid, status, flags);\n"
        "}\n"
    )

    def standalone_doctor_session(self, name: str, wrappers: str) -> tuple[Session, Path]:
        """A driver running `check.doctor()` (no run state) over a fake `rustc` that hangs, with `wrappers`
        (Python source needing `check`, `RELEASE`'s helpers) installed first. Returns it with its pidfile."""
        pidfile = self.base / f"{name}.pids"
        self.fixture_pids(pidfile)
        tools = self.base / f"{name}-bin"
        tools.mkdir()
        fake = tools / "rustc"
        fake.write_text(f'#!/bin/bash\nsleep 300 &\necho "$$ $!" > {pidfile}\nwait\n')
        fake.chmod(0o755)
        # The doctor runs `glslc --version` (owned, and instant) before the toolchain probe: the wrappers are
        # about the probe the fake `rustc` hangs in, so they act only on a process whose program is `rustc`.
        only_the_rustc_probe = (
            "wrapped_end = check.end_group\n"
            "def only_the_rustc_probe(process):\n"
            "    if os.path.basename(str(process.args[0])) != 'rustc':\n"
            "        return unwrapped_end(process)\n"
            "    return wrapped_end(process)\n"
            "check.end_group = only_the_rustc_probe\n"
        )
        code = (
            RELEASE
            + textwrap.dedent(
                f"""
            import sys
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            unwrapped_end = check.end_group
            """
            )
            + wrappers
            + only_the_rustc_probe
            + "\ncheck.doctor()\n"
        )
        session = Session(
            self,
            code,
            stdin=True,
            env={
                **clean_environment(),
                "PATH": f"{tools}:{os.environ['PATH']}",
                "CK_HUB": str(self.hub),
            },
        )
        return session, pidfile

    def glslc_probe_session(self, name: str, fake_body: str) -> tuple[Session, Path]:
        """A driver running `check.glslc_doctor()` (no run state) over a fake `glslc` whose script is
        `fake_body`; it writes its own pid and its background child's to the pidfile (`$PIDFILE`)."""
        pidfile = self.base / f"{name}.pids"
        self.fixture_pids(pidfile)
        tools = self.base / f"{name}-bin"
        tools.mkdir()
        fake = tools / "glslc"
        fake.write_text(
            f'#!/bin/bash\nPIDFILE={pidfile}\nsleep 300 &\necho "$$ $!" > $PIDFILE\n{fake_body}\n'
        )
        fake.chmod(0o755)
        code = (
            RELEASE
            + textwrap.dedent(
                f"""
            import sys
            sys.path.insert(0, {str(TOOLS)!r})
            import check
            os.environ.pop('VULKAN_SDK', None)
            check.GLSLC_DIRECTORIES = ({str(tools)!r},)
            """
            )
            + "\ncheck.glslc_doctor()\nemit('DONE')\n"
        )
        session = Session(
            self,
            code,
            stdin=True,
            env={**clean_environment(), "CK_HUB": str(self.hub)},
        )
        return session, pidfile

    def failing_action(self, name: str, error: str, level: str) -> subprocess.CompletedProcess[str]:
        """Run a step of this name whose action raises `error`, at `level`."""
        return self.driver(
            f"[Step({name!r}, ({level!r},), action=broken)]",
            level=level,
            prelude=f"def broken():\n    raise {error}('the tool is missing')",
        )
