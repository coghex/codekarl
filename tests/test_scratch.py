"""CK-654: a test run's temp folder goes with the run (real processes, in a temp folder of the test's own)."""

import contextlib
import io
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from collections.abc import Callable
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check
from gate import lease, scratch

TOOLS = Path(__file__).resolve().parents[1] / "tools"
BOUND = 30.0  # seconds any wait on another process may take before the test fails

# What the step's command and the stand-in cargo do first: leave a file, a folder and a live process.
LITTER = """
import json, os, subprocess, sys, tempfile, time
from pathlib import Path
folder = Path(tempfile.gettempdir())
(folder / "file").write_text("left")
(folder / "directory").mkdir()
(folder / "directory/file").write_text("left")
def report(path, process):
    ready = {"folder": str(folder), "pids": [os.getpid(), process.pid]}
    Path(path + ".part").write_text(json.dumps(ready))
    os.rename(path + ".part", path)
"""
STEP_COMMAND = (
    LITTER
    + """
report(sys.argv[1], subprocess.Popen(["sleep", "60"]))
sys.exit(1)
"""
)
# `cargo test MODE REPORT`. The further process of `survive` writes in the folder once it is told to.
CARGO = (
    LITTER
    + """
mode, path = sys.argv[2:]
if mode == "quick":
    sys.exit(7)
if mode == "nested":
    sys.path.insert(0, os.environ["CK_TEST_TOOLS"])
    from gate import scratch
    inner = "import os, sys; open(os.environ['TMPDIR'] + '/inner', 'w'); print(os.environ['TMPDIR'])"
    status = scratch.run([sys.executable, "-c", inner], cwd=Path.cwd(), env=os.environ)
    print(folder, status, sorted(os.listdir(folder)), flush=True)
    sys.exit(0)
survivor = '''
import os, sys, time
deadline = time.monotonic() + 60
while not os.path.exists(sys.argv[1] + ".go"):
    if time.monotonic() > deadline:
        sys.exit(1)
    time.sleep(0.02)
open(os.environ["TMPDIR"] + "/late", "w").close()
open(sys.argv[1] + ".wrote", "w").close()
'''
report(path, subprocess.Popen([sys.executable, "-c", survivor, path]))
time.sleep(60)
"""
)


def running(pid: int) -> bool:
    """Whether the process is alive (a zombie is not)."""
    state = subprocess.run(
        ["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True, check=False
    ).stdout.strip()
    return bool(state) and not state.startswith("Z")


class TempFolders(unittest.TestCase):
    def setUp(self) -> None:
        # No prefix: the signing agent's socket path below this folder must stay under 104 bytes.
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name)
        self.temp = self.base / "t"
        self.temp.mkdir()
        self.addCleanup(self.stop_own)

    def stop_own(self) -> None:
        """End what a killed or failed run left: processes whose command names this test's folder.

        They are looked up now, by that random name: an ID noted earlier may be another process's."""

        def own() -> list[int]:
            rows = subprocess.run(
                ["ps", "-axww", "-o", "pid=,command="], capture_output=True, text=True, check=True
            ).stdout.splitlines()
            return [int(row.split()[0]) for row in rows if str(self.base) in row]

        for pid in own():
            with contextlib.suppress(ProcessLookupError):
                os.kill(pid, signal.SIGKILL)
        self.wait_for("end of the test's processes", lambda: not own())

    def wait_for(self, what: str, ready: Callable[[], bool]) -> None:
        deadline = time.monotonic() + BOUND
        while not ready():
            if time.monotonic() > deadline:
                self.fail(f"no {what} within {BOUND:g} s")
            time.sleep(0.02)

    def ended(self, pids: list[int]) -> None:
        self.wait_for(f"end of {pids}", lambda: not any(map(running, pids)))

    def test_01_a_failing_step_leaves_nothing(self) -> None:
        older = self.temp / "ckt-12345678"
        older.mkdir()
        (older / "file").write_text("another run's")
        ready = self.base / "ready"
        folders: list[Path] = []

        def action() -> None:
            descriptor, name = tempfile.mkstemp()
            os.close(descriptor)
            folders.append(Path(name).parent)

        step = check.Step(
            "probe",
            check.FAST,
            lambda: [[sys.executable, "-c", STEP_COMMAND, str(ready)]],
            action=action,
        )
        end_group = check.end_group

        def unconfirmed(process: subprocess.Popen[bytes]) -> bool:
            end_group(process)
            check._own.causes.append("terminated")  # the signal decides the status
            return False

        previous = {each: signal.getsignal(each) for each in (signal.SIGTERM, signal.SIGINT)}

        def restore() -> None:
            for number, handler in previous.items():
                signal.signal(number, handler)
            check._own.reset()

        self.addCleanup(restore)
        errors = io.StringIO()
        with (
            mock.patch.dict(os.environ, {"TMPDIR": str(self.temp)}),
            mock.patch.object(tempfile, "tempdir", None),
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(errors),
        ):
            with self.assertRaises(subprocess.CalledProcessError) as failure:
                check.checks(self.base, "fast", steps=[step])
            self.assertEqual(failure.exception.returncode, 1)
            self.assertEqual((os.environ["TMPDIR"], tempfile.tempdir), (str(self.temp), None))
            report = json.loads(ready.read_text())
            self.assertEqual(folders, [Path(report["folder"])])
            self.assertEqual(folders[0].parent, self.temp)
            self.ended(report["pids"])
            self.assertEqual(list(self.temp.iterdir()), [older])
            self.assertEqual((older / "file").read_text(), "another run's")
            self.assertEqual(errors.getvalue(), "")

            # A signal's status does not prove that the group ended: the folder stays and is named.
            with (
                mock.patch.object(check, "end_group", unconfirmed),
                self.assertRaises(SystemExit) as stopped,
            ):
                check.checks(self.base, "fast", steps=[step])
            self.assertEqual(stopped.exception.code, 128 + signal.SIGTERM)
            self.assertEqual((os.environ["TMPDIR"], tempfile.tempdir), (str(self.temp), None))

            # Nor does an answer of `ps` that lists no process.
            blank = subprocess.CompletedProcess([], 0, " \n", "")
            quiet = check.Step("quiet", check.FAST, lambda: [["/usr/bin/true"]])
            check._own.reset()
            with (
                mock.patch.object(subprocess, "run", return_value=blank),
                self.assertRaisesRegex(RuntimeError, "no complete list of processes"),
            ):
                check.checks(self.base, "fast", steps=[quiet])
            self.assertEqual(errors.getvalue().count("left the temp folder "), 2)
        self.assertTrue((folders[1] / "directory/file").is_file())
        self.assertIn(f"left the temp folder {folders[1]}: ", errors.getvalue())

    def make_root(self) -> Path:
        """A copy whose `tools/ck` is the real one, except that it finds the stand-in cargo first."""
        root = self.base / "r"
        (root / "tools").mkdir(parents=True)
        (root / ".tools/signing").mkdir(parents=True)
        (root / "bin").mkdir()
        key = root / ".tools/signing/ed25519"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key)], check=True)
        source = (TOOLS / "ck").read_text()
        rustup = "/opt/homebrew/opt/rustup/bin"
        self.assertEqual(source.count(rustup), 1)
        (root / "tools/ck").write_text(source.replace(rustup, str(root / "bin")))
        shutil.copytree(
            TOOLS / "gate", root / "tools/gate", ignore=shutil.ignore_patterns("__pycache__")
        )
        cargo = root / "bin/cargo"
        cargo.write_text(f"#!{sys.executable}\n{CARGO}")
        cargo.chmod(0o755)
        return root

    def start(self, root: Path, mode: str) -> tuple[subprocess.Popen[str], Path]:
        """`tools/ck cargo test MODE`, and the path of the stand-in's report."""
        ready = self.base / f"ready-{mode}"
        wrapper = subprocess.Popen(
            [sys.executable, "-B", str(root / "tools/ck"), "cargo", "test", mode, str(ready)],
            env={**os.environ, "TMPDIR": str(self.temp), "CK_TEST_TOOLS": str(TOOLS)},
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.addCleanup(self.stop, wrapper)
        return wrapper, ready

    @staticmethod
    def stop(wrapper: subprocess.Popen[str]) -> None:
        """End the wrapper if it still runs (`kill` does nothing once it is reaped)."""
        wrapper.kill()
        wrapper.wait()
        for stream in (wrapper.stdout, wrapper.stderr):
            if stream is not None:
                stream.close()

    def scripted(self, name: str, prelude: str, command: list[str]) -> tuple[str, list[Path]]:
        """Run `scratch.run(command)` after `prelude` in a process that must end with SIGTERM's
        status; return its stderr and what it left in its temp folder."""
        temp = self.base / name
        temp.mkdir()
        driver = (
            f"import os, signal, subprocess, sys\nsys.path.insert(0, {str(TOOLS)!r})\n"
            "from pathlib import Path\nfrom gate import lease, scratch\n"
            + textwrap.dedent(prelude)
            + f"\nscratch.run({command!r}, cwd=Path.cwd(), env=os.environ)\n"
        )
        result = subprocess.run(
            [sys.executable, "-B", "-c", driver],
            env={**os.environ, "TMPDIR": str(temp)},
            capture_output=True,
            text=True,
            timeout=BOUND,
            check=False,
        )
        self.assertEqual(result.returncode, 143, result.stderr)
        return result.stderr, list(temp.iterdir())

    def test_02_the_cargo_runner_removes_only_its_own_folder(self) -> None:
        root = self.make_root()

        for number, status in ((signal.SIGTERM, 143), (signal.SIGINT, 130)):
            with self.subTest(signal=number.name):
                wrapper, ready = self.start(root, number.name)
                self.wait_for("report", ready.exists)
                report = json.loads(ready.read_text())
                self.assertEqual(Path(report["folder"]).parent, self.temp)
                wrapper.send_signal(number)
                _, errors = wrapper.communicate(timeout=BOUND)
                self.assertEqual((wrapper.returncode, errors), (status, ""))
                self.ended(report["pids"])
                self.assertEqual(list(self.temp.iterdir()), [])

        # The outer run's files are still there after the inner run, whose own folder is gone.
        wrapper, _ = self.start(root, "nested")
        output, errors = wrapper.communicate(timeout=BOUND)
        self.assertEqual((wrapper.returncode, errors), (0, ""))
        inner, outer = output.splitlines()
        folder = outer.split()[0]
        self.assertEqual(Path(inner).parent, Path(folder))
        self.assertEqual(outer, f"{folder} 0 ['directory', 'file']")
        self.assertEqual(list(self.temp.iterdir()), [])

        # A killed run keeps its folder, and a later run leaves it alone.
        wrapper, ready = self.start(root, "survive")
        self.wait_for("report", ready.exists)
        report = json.loads(ready.read_text())
        wrapper.kill()
        wrapper.wait(timeout=BOUND)  # its processes live on and hold the pipes
        later, _ = self.start(root, "quick")
        _, errors = later.communicate(timeout=BOUND)
        self.assertEqual((later.returncode, errors), (7, ""))
        Path(f"{ready}.go").touch()
        self.wait_for("late write", Path(f"{ready}.wrote").exists)
        self.assertEqual(
            sorted(path.name for path in Path(report["folder"]).iterdir()),
            ["directory", "file", "late"],
        )

        # SIGTERM's status does not prove that the group ended: the folder stays and is named. First the
        # shutdown itself fails; then the group cannot be probed and `ps` gives no answer.
        shutdown_fails = """
            end_group = lease.end_group
            def unconfirmed(process, group=True):
                end_group(process, group)
                lease._on_terminate(0, None)
                raise RuntimeError("injected")
            lease.end_group = unconfirmed
            """
        no_answer = """
            status, output = {answer!r}
            output = output.replace("SELF", str(os.getpid()))
            killpg = os.killpg
            def denied(group, number):
                if number == 0:
                    raise PermissionError
                killpg(group, number)
            def failed(arguments, **options):
                lease._on_terminate(0, None)
                return subprocess.CompletedProcess(arguments, status, output, "")
            os.killpg, subprocess.run = denied, failed
            lease.GRACE = lease.KILL_WAIT = 0.1
            """
        # Failed, blank, only a header, only some other process, and one row that cannot be read.
        answers = (
            (1, ""),
            (0, " \n"),
            (0, "PID PGID STAT\n"),
            (0, "1 1 Ss\n"),
            (0, "1 1 Ss\nSELF 1 S\n2 ?\n"),
        )
        preludes = [shutdown_fails, *(no_answer.format(answer=answer) for answer in answers)]
        for name, prelude in zip("uvxyzq", preludes, strict=True):
            with self.subTest(unconfirmed=name):
                errors, (left,) = self.scripted(name, prelude, ["/usr/bin/true"])
                self.assertEqual(
                    errors,
                    f"ck: left the temp folder {left}: its processes could not be ended\n",
                )

        # A signal that arrives after the folder is made and before the command starts prevents it.
        marker = self.base / "started"
        late_signal = """
            run = lease._run
            def signalled(*arguments, **options):
                os.kill(os.getpid(), signal.SIGTERM)
                return run(*arguments, **options)
            lease._run = signalled
            """
        self.assertEqual(self.scripted("w", late_signal, ["/usr/bin/touch", str(marker)]), ("", []))
        self.assertFalse(marker.exists())

        # A removal that fails quietly (the parent is read-only) is reported too, and raises nothing.
        parent = self.base / "p"
        parent.mkdir()
        stderr = io.StringIO()
        with (
            mock.patch.object(tempfile, "tempdir", str(parent)),
            contextlib.redirect_stderr(stderr),
        ):
            stuck = scratch.make()
            parent.chmod(0o500)
            self.addCleanup(parent.chmod, 0o700)
            scratch.finish(stuck, ended=True)
        self.assertEqual(
            stderr.getvalue(), f"ck: left the temp folder {stuck.path}: it could not be removed\n"
        )

    def test_03_an_accepted_controller_without_this_gate_loads_check(self) -> None:
        """A batch loads the candidate's check.py beside the accepted `gate`, which is older."""
        accepted = self.base / "accepted"
        shutil.copytree(TOOLS, accepted, ignore=shutil.ignore_patterns("__pycache__", "docs"))
        (accepted / "gate/scratch.py").unlink()
        controller = """
import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from gate import batch, lease
del lease.processes, lease.recording, lease.unended
checker = batch.Manager._checker(Path(sys.argv[2]))
checker.select("full")
checker.plan(checker.STEPS, ["tools/check.py"], (), None)
checker.capture(["/usr/bin/true"])  # `changed_paths` runs its commands this way
"""
        result = subprocess.run(
            [sys.executable, "-B", "-c", controller, str(accepted), str(TOOLS.parent)],
            capture_output=True,
            text=True,
            timeout=BOUND,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_04_both_readers_of_ps_refuse_the_same_lists(self) -> None:
        """Only a whole list that has this process in it shows that a group is gone."""
        own, group = f"{os.getpid()} 1 S+\n", 999_999
        answers = {
            "good": (0, own + "\n7 8 Ss\n"),
            "failed": (1, own),
            "empty": (0, ""),
            "header row": (0, "PID PGID STAT\n" + own),
            "too few fields": (0, own + "7 8\n"),
            "too many fields": (0, own + "7 8 S x\n"),
            "pid is no number": (0, own + "? 8 S\n"),
            "group is no number": (0, own + "7 ? S\n"),
            "pid of the group's row is no number": (0, own + f"? {group} S\n"),
            "caller missing": (0, "7 8 Ss\n"),
        }
        child = mock.Mock(pid=group, **{"poll.return_value": 0})  # its leader is already reaped
        for name, (status, output) in answers.items():
            answer = subprocess.CompletedProcess([], status, output, "")
            with (
                self.subTest(name),
                mock.patch.object(subprocess, "run", return_value=answer),
                mock.patch.object(os, "killpg", side_effect=PermissionError),
            ):
                if name == "good":
                    rows = [(os.getpid(), 1, "S+"), (7, 8, "Ss")]
                    self.assertEqual((lease.processes(), check.processes()), (rows, rows))
                    self.assertFalse(lease.group_alive(group))
                    self.assertTrue(check.end_group(child))
                    continue
                for reader in (lease.processes, check.processes, lambda: check.end_group(child)):
                    self.assertRaises(RuntimeError, reader)
                self.assertTrue(lease.group_alive(group))


if __name__ == "__main__":
    unittest.main()
