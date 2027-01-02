#!/usr/bin/env python3
"""The same checks run locally and in the acceptance candidate.

One ordered catalog of check groups (`STEPS`); each group has an id, a category (`floor`, `affected` or
`optional`), the path patterns that affect it and the exact commands it runs. Each level selects groups
and runs each selected one once, in order:

- no option: the **full** level, every group. Managers use this at milestone completion.
- `--fast`: every group like full, without the build slot and the full-spec variable; `--quick`: the
  four static floor groups: fmt, Ruff, ShellCheck and the file sizes (the record hook).
- `--changed` and/or `--group ID`: a **planned** level. `--changed` compares the copy with the accepted
  base and selects the floor groups, every affected group a changed path matches and the groups named by
  `--group`; the plan says, for every group, whether it runs and why. An unclaimed changed path or a
  failure to compute the change set selects every affected group. `--plan` prints the plan without running it.
  `--batch` is reserved for the batch manager and requires its inherited CI lock; it lets that manager
  use the same planned recipe as batch evidence.

Only batch validation holds `ci.lock` (through the inherited `CK_CI_LOCK_FD`); manual runs hold no
project lock.
"""

from __future__ import annotations

import argparse
import contextlib
import ctypes
import fcntl
import hashlib
import itertools
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import tomllib
import traceback
from collections.abc import Callable, Iterable, Iterator, Sequence
from dataclasses import dataclass, field, replace
from pathlib import Path
from types import FrameType
from typing import IO, TYPE_CHECKING

from environment import ci_descriptor, configure, signing
from gate import lease
from gate.lease import Handler
from gate.pointer import read_pointer

if TYPE_CHECKING:
    from gate.owned import Container

ROOT = Path(__file__).resolve().parent.parent
LEVELS = ("quick", "fast", "full", "planned")
SLOT_LIMIT = 64
GRACE = 3.0
KILL_PATIENCE = 10.0
POLL = 0.05  # longest a wait on an owned child is allowed to block before the causes are looked at
# One step may take up to 3 hours (catches real hangs on a busy machine).
WATCHDOG = 3 * 60 * 60
OWNER_ONLY_STEPS = ("travel.scale", "methods.year")
# The steps that examine the machine and not the patches: a failure of one exits EX_TEMPFAIL.
DOCTOR_STEPS = ("doctor", "doctor.graphics")
# The largest file a copy may track (CK-644). GitHub refuses one over 100 MB, which stops the owner's mirror.
FILE_SIZE_LIMIT = 95_000_000


def step_watchdog(name: str | None) -> float:
    """The most seconds the named step may take: every timed step uses the 3-hour WATCHDOG."""
    return WATCHDOG


EX_TEMPFAIL = 75  # sysexits.h: a temporary failure, which batch prepare classes as infrastructure


@dataclass(frozen=True)
class Step:
    """One recipe step: the commands it runs (or an action), and the levels that include it."""

    name: str
    levels: tuple[str, ...]
    commands: Callable[[], list[list[str]]] = list
    action: Callable[[], None] | None = None
    full_spec: bool = False  # sets CK_REQUIRE_FULL_SPEC=1 in full runs (no effect until S10)
    analyze: bool = False  # sets CK_NATIVE_ANALYZE=1: the Clang analyzer runs in the build script
    env: tuple[
        tuple[str, str], ...
    ] = ()  # (name, value) pairs this step's commands always run with
    env_remove: tuple[
        str, ...
    ] = ()  # names removed from the inherited environment, even one the caller exported
    description: str = (
        ""  # one line: what the group checks (the plan and the catalog tests show it)
    )
    category: str = "affected"  # floor | affected | optional | full (CATEGORIES)
    paths: tuple[str, ...] = ()  # the patterns of the paths that affect the group (see claims())
    needs: str = "plain"  # plain | gpu | window: what any command the group starts may need (NEEDS)


class StepTimeout(Exception):
    """A step outlived the watchdog; its process group was killed and reaped."""

    def __init__(self, step: str | None, elapsed: float, limit: float) -> None:
        super().__init__(step, elapsed, limit)
        self.step, self.elapsed, self.limit = step, elapsed, limit
        # Whether the step's process group was killed and reaped (None: the step had no group).
        self.cleaned: bool | None = None


class State:
    """How the current run executes its children: environment, descriptors, process groups."""

    def __init__(  # noqa: PLR0913  # explicit arguments; a parameter object would obscure the call sites
        self,
        root: Path,
        hub: Path,
        level: str,
        *,
        batch: bool,
        target: Path | str,
        slot: tuple[int, int] | None = None,
    ) -> None:
        self.root, self.hub, self.level = root, hub, level
        self.batch, self.target, self.slot = batch, Path(target), slot
        # The CI lock, the build slot and every checkpoint lease: all inherited by each step's children.
        self.descriptors = tuple(
            fd
            for fd in (
                ci_descriptor(hub) if batch else None,
                slot[1] if slot else None,
                *lease.descriptors(),
            )
            if fd is not None
        )
        # The current step and its start (the run state only adds the SIGALRM watchdog).
        self.step: str | None = None
        self.step_started: float | None = None

    def environment(self, step: Step | None) -> dict[str, str]:
        env = os.environ.copy()
        # One directory for artifacts and intermediates; the legacy and config forms cannot redirect it.
        env["CARGO_TARGET_DIR"] = env["CARGO_BUILD_BUILD_DIR"] = str(self.target)
        env.pop("CARGO_BUILD_TARGET_DIR", None)
        if not self.batch:
            # Only a batch writes CK-6's chat-inputs record.
            env.pop("CK_CHAT_INPUTS", None)
            env.pop("CK_CI_LOCK_FD", None)
        if self.batch or self.slot is not None:
            # Batch checks and isolated ck-full slots never share or reuse an incremental cache.
            env["CARGO_INCREMENTAL"] = "0"
        if step is not None and step.full_spec and self.level in ("full", "planned"):
            env["CK_REQUIRE_FULL_SPEC"] = "1"
        # The analyzer runs once, in the build-script unit shared by doc, test and build; Clippy's
        # own unit must not see the variable, and neither may a value the caller exported.
        env.pop("CK_NATIVE_ANALYZE", None)
        env.pop("CK_WINDOW_GLFW_FOCUS", None)
        if step is not None and step.analyze:
            env["CK_NATIVE_ANALYZE"] = "1"
        if step is not None:
            for name in step.env_remove:
                env.pop(name, None)
            env.update(step.env)
        if lease.descriptors():
            env[lease.ANNOUNCE] = (
                lease.announcement()
            )  # a Python step adopts the leases it inherits
        return env


_state: State | None = None


class Ownership:
    """Who owns a running child, shared by every `run()` (with or without run state).

    While a child is owned (`owned`), and for the rest of the process once any cause exists, the
    SIGALRM, SIGTERM and SIGINT handlers only append their cause to the append-only `causes` list
    (its first element is the first cause) and SIGKILL the child's group once `group` is known.
    They raise nothing, so no cleanup can be bypassed and no later signal can change the status."""

    def __init__(self) -> None:
        self.owned = False
        self.group: int | None = None
        self.causes: list[str] = []
        self.unended: set[int] = set()  # groups started and not confirmed as ended
        # The leaders of the groups that run side by side (`PythonGroups`, which says when one is in this list). A cause ends those too.
        self.beside: list[subprocess.Popen[bytes]] = []

    def reset(self) -> None:
        """No cause or ownership carries over from an earlier run in this process."""
        self.owned = False
        self.group = None
        self.causes = []
        self.unended = set()
        self.beside = []


_own = Ownership()


def processes() -> list[tuple[int, int, str]]:
    """(pid, process group, state) of every process, from `ps`.

    The same reader as `lease.processes`, row for row (`test_scratch.test_04`). It is repeated here
    because an accepted controller loads this file beside its own, older `gate` (`batch._checker`)."""
    listing = subprocess.run(
        ["ps", "-axo", "pid=,pgid=,stat="], capture_output=True, text=True, check=False
    )
    rows: list[tuple[int, int, str]] = []
    for line in listing.stdout.splitlines():
        match line.split():
            case []:
                pass
            case [pid, group, state] if pid.isdecimal() and group.isdecimal():
                rows.append((int(pid), int(group), state))
            case _:
                raise RuntimeError(f"cannot read this row of ps: {line!r}")
    if listing.returncode or os.getpid() not in [pid for pid, _, _ in rows]:
        raise RuntimeError(f"ps gave no complete list of processes (status {listing.returncode})")
    return rows


def group_members(group: int) -> list[tuple[int, str]]:
    """(pid, state) of every process in the group, from ps (a zombie shows state Z)."""
    return [(pid, state) for pid, member, state in processes() if member == group]


def live_members(group: int) -> list[int]:
    """Group members that are not zombies; a zombie cannot be signalled and is not running."""
    return [pid for pid, state in group_members(group) if not state.startswith("Z")]


def end_group(process: subprocess.Popen[bytes]) -> bool:
    """Kill the step's process group and reap its direct child; True only if both are done.

    The leader is our child, so it stays a zombie until `process.wait` returns its status: every
    return path here has either reaped it that way or reports that it could not. Descendants that
    outlive the leader are signalled until `ps` shows no live member. A signal that is denied for a
    live process is reported, never hidden; EPERM for a group whose members are all zombies is not a
    denial (macOS answers that way), and is recognised from the ps rows, not assumed."""
    group = process.pid
    denied: list[str] = []

    def signal_group(sig: signal.Signals) -> None:
        try:
            os.killpg(group, sig)
        except ProcessLookupError:
            pass  # already gone
        except PermissionError:
            rows = group_members(group)
            if any(not state.startswith("Z") for _, state in rows):
                denied.append(f"{sig.name} denied (EPERM); group members {rows}")

    def reap(timeout: float) -> bool:
        try:
            process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            return False
        return True

    reaped = process.poll() is not None
    if not reaped:
        signal_group(signal.SIGTERM)
        reaped = reap(GRACE)
    if not reaped:
        signal_group(signal.SIGKILL)
        reaped = reap(KILL_PATIENCE)
    for sig, patience in ((signal.SIGTERM, GRACE), (signal.SIGKILL, KILL_PATIENCE)):
        if not live_members(group):
            break
        signal_group(sig)
        deadline = time.monotonic() + patience
        while live_members(group) and time.monotonic() < deadline:
            time.sleep(0.05)
    remaining = live_members(group)
    for message in denied:
        print(f"check: {message}", file=sys.stderr)
    if not reaped:
        print(f"check: step process {group} was not reaped", file=sys.stderr)
    if remaining:
        print(f"check: step processes still running: {remaining}", file=sys.stderr)
    return reaped and not remaining and not denied


def record_cause(own: Ownership, cause: str) -> None:
    """The handlers' whole job while a child is owned: append the cause, kill the group if known."""
    own.causes.append(cause)
    groups = {process.pid for process in own.beside}
    if own.group is not None:
        groups.add(own.group)
    for group in groups:
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.killpg(group, signal.SIGKILL)


def wait_bounded(process: subprocess.Popen[bytes], own: Ownership) -> int:
    """Wait for the owned child in short bounded waits and return its status.

    A signal that arrives after the interpreter's last check but before a blocking syscall starts is
    flagged and not acted on until the syscall returns, so no wait on an owned child is unbounded:
    after every wait of at most POLL seconds the causes are looked at, and the group is killed if one
    exists. A missed signal is therefore acted on within one poll."""
    while True:
        try:
            return process.wait(timeout=POLL)
        except subprocess.TimeoutExpired:
            if own.causes:
                with contextlib.suppress(ProcessLookupError, PermissionError):
                    os.killpg(process.pid, signal.SIGKILL)


def decide(own: Ownership, cleaned: bool | None) -> None:
    """After the group is ended: the first recorded cause decides the status, ahead of the command's
    own exit status and of a cleanup that could not be confirmed. Handlers only append meanwhile.
    After a failure of the groups that run side by side ("failed") its own error goes on."""
    first = own.causes[0] if own.causes else None
    if first == "terminated":
        raise SystemExit(128 + signal.SIGTERM)
    if first == "interrupted":
        raise KeyboardInterrupt
    if first == "expired":
        state = _state
        started = state.step_started if state and state.step_started is not None else None
        elapsed = time.monotonic() - started if started is not None else 0.0
        error = StepTimeout(
            state.step if state else None, elapsed, step_watchdog(state.step if state else None)
        )
        error.cleaned = cleaned
        raise error


def capture(arguments: Sequence[str | Path], cwd: Path | None = None) -> str:
    """Run a command under the same group, watchdog and echo as `run`; return its stdout."""
    with tempfile.TemporaryFile("w+") as output:
        # Outside a check run (`ck doctor`) the tools resolve from the caller's directory, as before.
        run(arguments, stdout=output, cwd=cwd or (None if _state else Path.cwd()))
        output.seek(0)
        return output.read()


def run(
    arguments: Sequence[str | Path],
    step: Step | None = None,
    *,
    cwd: Path | None = None,
    stdout: IO[str] | IO[bytes] | int | None = None,
    stderr: IO[str] | IO[bytes] | int | None = None,
) -> None:
    """Echo and run one command in its own process group, ending that group before returning.

    The command owns its child from just before `Popen` (group not yet known) until the group has
    been reaped, with or without run state (the standalone doctor has none; run state only adds the
    watchdog). While owned, SIGTERM and Ctrl-C (and the watchdog) only record the first cause and
    kill the group; this function reaps the whole group on every exit, and the first cause decides
    what is raised. Nothing is masked: the child starts with the parent's normal signal state."""
    print("+ " + " ".join(map(str, arguments)), flush=True)
    state = _state
    own = _own
    env = state.environment(step) if state else None
    if env is None and lease.descriptors():
        env = {**os.environ, lease.ANNOUNCE: lease.announcement()}
    descriptors = tuple(
        dict.fromkeys([*(state.descriptors if state else ()), *lease.descriptors()])
    )
    if own.causes:
        decide(own, None)  # a cause recorded earlier stops the step before anything is spawned
    previous: dict[int, Handler] = {
        signal.SIGTERM: signal.signal(signal.SIGTERM, terminate),
        signal.SIGINT: signal.signal(signal.SIGINT, interrupt),
    }
    process: subprocess.Popen[bytes] | None = None
    ended, cleaned = False, None
    try:
        own.owned = True
        process = subprocess.Popen(
            arguments,
            cwd=cwd or (state.root if state else ROOT),
            env=env,
            pass_fds=descriptors,
            process_group=0,
            stdout=stdout,
            stderr=stderr,
        )
        own.group = process.pid
        own.unended.add(process.pid)
        if own.causes:  # a signal arrived before the group was known: end it now
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(own.group, signal.SIGKILL)
        code = wait_bounded(process, own)
        cleaned = end_group(process)
        ended = True
        own.group = None  # reaped: a later kill would find no (or someone else's) group
        if not cleaned:
            raise RuntimeError(f"could not end the step's process group {process.pid}; see above")
        if code:
            raise subprocess.CalledProcessError(code, arguments)
    except BaseException:
        # Whenever a child exists, every exit ends and reaps its group first.
        if process is not None and not ended:
            cleaned = end_group(process)
        raise
    finally:
        # State first, decision after: ownership is cleared and only then are the causes tested, so a
        # signal before the clear is in the list when tested, and one after it takes the no-child
        # path, which records its cause before raising. The handlers stay record-only meanwhile.
        if process is not None and cleaned:
            own.unended.discard(process.pid)
        own.group = None
        own.owned = False
        if own.causes:
            # The one exit decision, after the cleanup: the first cause decides (75, 143 or 130) and
            # replaces any exception or return in flight.
            decide(own, cleaned)  # deliberately replaces whatever is in flight
        for number, handler in previous.items():
            signal.signal(number, handler)


STACK_ARRAY_LINT = "clippy::large_stack_arrays"
CARGO_BUILD_FAILED = 101
CLIPPY_COMMAND = (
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
)


def _libtest_table_crate(event: dict[str, object], root: Path) -> str | None:
    """Identify the crate for a pinned libtest-table diagnostic at the start of clippy.toml."""
    if event["manifest_path"] == str(root / "crates/economy/Cargo.toml"):
        crate = "ck-economy"
    elif event["manifest_path"] == str(root / "apps/codekarl/Cargo.toml"):
        crate = "codekarl"
    else:
        return None
    target, diagnostic = event["target"], event["message"]
    if not isinstance(target, dict) or not isinstance(diagnostic, dict):
        return None
    spans = diagnostic["spans"]
    if target["kind"] != ["lib"] or not isinstance(spans, list) or len(spans) != 1:
        return None
    span = spans[0]
    if (
        span["file_name"] == str(root / "clippy.toml")
        and span["byte_start"] == span["byte_end"] == 0
        and span["is_primary"] is True
        and span["text"] == []
        and span["expansion"] is None
    ):
        return crate
    return None


def _report_clippy(output: IO[str], stderr: str, root: Path, returncode: int | None) -> bool:
    """Render diagnostics and waive only a completed Cargo run that failed solely on the test table."""
    output.seek(0)
    reports: list[str] = []
    table_errors: dict[str, int] = {}
    finished: list[object] = []
    unexpected = False
    for line in output:
        try:
            event = json.loads(line)
            reason = event["reason"]
            if reason == "build-finished":
                finished.append(event["success"])
            if reason != "compiler-message":
                continue
            diagnostic = event["message"]
            if diagnostic["level"].startswith("error"):
                crate = (
                    _libtest_table_crate(event, root)
                    if (diagnostic["code"] or {}).get("code") == STACK_ARRAY_LINT
                    else None
                )
                if crate is not None and crate not in table_errors:
                    table_errors[crate] = len(reports)
                else:
                    unexpected = True
            rendered = diagnostic["rendered"]
            reports.append(rendered if isinstance(rendered, str) and rendered else line)
        except (ValueError, KeyError, TypeError, AttributeError):
            # Cargo can emit plain text. Preserve it and make any unclassified failure non-waivable.
            reports.append(line)
            unexpected = True

    # Rustc has no source site for the libtest table, and a crate-level expect fails below the cap.
    # Keep the original lint levels and let Cargo check all independent targets before waiving the
    # failures. Cargo's own summaries distinguish lib tests from ordinary libraries. The captured
    # stderr order can differ from the JSON diagnostic order on stdout.
    expected_summaries = sorted(
        f"error: could not compile `{crate}` (lib test) due to 1 previous error\n"
        for crate in table_errors
    )
    waived = (
        returncode == CARGO_BUILD_FAILED
        and sorted(stderr.splitlines(keepends=True)) == expected_summaries
        and len(finished) == 1
        and finished[0] is False
        and bool(table_errors)
        and not unexpected
    )
    if waived:
        for crate, index in table_errors.items():
            reports[index] = f"check: exempted Clippy's compiler-generated {crate} libtest table\n"
        stderr = ""
    print("".join(reports), end="", flush=True)
    print(stderr, end="", file=sys.stderr, flush=True)
    return waived


def check_clippy(cwd: Path | None = None) -> None:
    root = (cwd or (_state.root if _state else ROOT)).resolve()
    with (
        tempfile.TemporaryFile("w+", encoding="utf-8", errors="replace") as output,
        tempfile.TemporaryFile("w+", encoding="utf-8", errors="replace") as errors,
    ):
        failure: subprocess.CalledProcessError | None = None
        try:
            run(CLIPPY_COMMAND, cwd=root, stdout=output, stderr=errors)
        except subprocess.CalledProcessError as error:
            failure = error
        finally:
            errors.seek(0)
            waived = _report_clippy(
                output, errors.read(), root, failure.returncode if failure else None
            )
        if failure and not waived:
            raise failure


INSTALL = "tools/bootstrap"  # installs every tool a recipe step needs; it only adds what is missing
SHELLCHECK_VERSION = (
    "0.11.0"  # `shellcheck --version` reports the program, not the shellcheck-py wheel
)
MYPY_VERSION = (
    "2.4.0"  # the newest release supporting the venv Python; tools/requirements.txt pins it
)
RUSTC_VERSION, PIJUL_VERSION, RUFF_VERSION = "1.91.1", "1.0.0-beta.24", "0.14.0"


def hub_tool(name: str) -> str:
    return str(Path(os.environ["CK_HUB"]) / ".tools/python/bin" / name)


# CK-86: ripgrep is a required tool. Agents search the repository with it, and `.rgignore` hides the archived
# and guide records from that search; `tools/bootstrap` installs it with Homebrew.
RIPGREP_PLACES = ("/opt/homebrew/bin/rg", "/usr/local/bin/rg")


def ripgrep() -> str:
    """The `rg` to run: the one on PATH, else Homebrew's. Raises, naming the installation command, when
    there is none (nothing is silently skipped)."""
    found = shutil.which("rg")
    if found:
        return found
    for place in RIPGREP_PLACES:
        if os.access(place, os.X_OK):
            return place
    raise RuntimeError(
        f"ripgrep (rg) is missing: not on PATH and not in {', '.join(RIPGREP_PLACES)}; "
        f"install it with: {INSTALL}"
    )


def probe(label: str, arguments: Sequence[str | Path], install: str = INSTALL) -> str:
    """A tool's output, or an error naming the installation command (nothing is silently skipped)."""
    try:
        return capture(arguments).strip()
    except (OSError, subprocess.CalledProcessError) as error:
        raise RuntimeError(
            f"{label} is missing or not runnable ({arguments[0]}): {error}; install it with: {install}"
        ) from error


GLFW_MINIMUM = (
    3,
    4,
)  # GLFW 3.4 or any newer 3.x; Homebrew's `glfw` is 3.5.1 at the time of writing
GRAPHICS_INSTALL = (
    "tools/bootstrap installs GLFW (Homebrew `glfw`) and the shader compiler glslc (Homebrew `shaderc`); the "
    "Vulkan loader and the Khronos validation layer come from the LunarG Vulkan SDK for macOS (or: brew "
    "install vulkan-loader vulkan-validationlayers)"
)
# Where `crates/gpu-vulkan/build.rs` looks for `glslc`, after `$VULKAN_SDK/bin` when that variable is set: by
# explicit path, never by PATH alone. The two lists are the same, in the same order (a catalog test compares them).
GLSLC_DIRECTORIES = ("/usr/local/bin", "/opt/homebrew/bin")
VULKAN_LIBRARY_DIRECTORIES = ("/usr/local/lib", "/opt/homebrew/lib")
VULKAN_LAYER_DIRECTORIES = (
    "/usr/local/share/vulkan/explicit_layer.d",
    "/opt/homebrew/share/vulkan/explicit_layer.d",
    "/usr/share/vulkan/explicit_layer.d",
)
VALIDATION_LAYER = "VkLayer_khronos_validation.json"


def glslc_search_directories() -> list[Path]:
    """The directories `build.rs` searches for `glslc`: `$VULKAN_SDK/bin` first when that is set, then the fixed ones."""
    sdk = os.environ.get("VULKAN_SDK")
    return ([Path(sdk) / "bin"] if sdk else []) + [Path(d) for d in GLSLC_DIRECTORIES]


def glslc_doctor() -> None:
    """`glslc` exists in one of the directories the build searches and runs (`glslc --version`). A missing or
    failing one raises, naming expected and found and the install command; it is never skipped."""
    searched = glslc_search_directories()
    expected = f"glslc in {' or '.join(map(str, searched))}"
    found = next((d / "glslc" for d in searched if (d / "glslc").is_file()), None)
    if found is None:
        raise RuntimeError(f"Expected {expected}, found none; {GRAPHICS_INSTALL}")
    # Through `capture`, like every other tool probe: the compiler runs in its own process group, which is ended
    # and reaped on every exit (a normal return, a nonzero exit, SIGTERM or Ctrl-C, the step's watchdog), and the
    # candidate leases are passed on while it lives.
    try:
        output = capture([str(found), "--version"]).strip()
    except (OSError, subprocess.CalledProcessError) as error:
        raise RuntimeError(
            f"Expected {expected}, but {found} does not run ({error}); {GRAPHICS_INSTALL}"
        ) from error
    print(
        f"glslc {output.splitlines()[0] if output else '(no version text)'} ({found})", flush=True
    )


def glfw_keg() -> Path:
    """The Homebrew keg GLFW is linked from: the one rule `crates/window-glfw/build.rs` also follows."""
    return Path(os.environ.get("HOMEBREW_PREFIX", "/opt/homebrew")) / "opt/glfw"


def glfw_header_version(header: Path) -> tuple[int, int, int]:
    """The `GLFW_VERSION_MAJOR/MINOR/REVISION` a `glfw3.h` declares."""
    text = header.read_text()
    found = [
        re.search(rf"^#define GLFW_VERSION_{part}\s+(\d+)", text, re.MULTILINE)
        for part in ("MAJOR", "MINOR", "REVISION")
    ]
    if not all(found):
        raise RuntimeError(f"{header} does not declare GLFW_VERSION_MAJOR/MINOR/REVISION")
    major, minor, revision = (int(match.group(1)) for match in found if match)
    return major, minor, revision


def glfw_runtime_version(library: Path) -> tuple[int, int, int]:
    """What `glfwGetVersion` of the library reports (it needs no initialisation)."""
    glfw = ctypes.CDLL(str(library))
    parts = [ctypes.c_int(0) for _ in range(3)]
    glfw.glfwGetVersion(*(ctypes.byref(part) for part in parts))
    major, minor, revision = (part.value for part in parts)
    return major, minor, revision


def graphics_doctor() -> None:
    """GLFW 3.4 or newer 3.x (library and header agree), the Vulkan loader and the Khronos validation
    layer manifest. A missing piece raises, naming expected and found and the install command; it is never
    skipped. The groups that need them select this check (`doctor.graphics`), and so does the full level."""
    keg = glfw_keg()
    header, library = keg / "include/GLFW/glfw3.h", keg / "lib/libglfw.dylib"
    expected = f"GLFW {GLFW_MINIMUM[0]}.{GLFW_MINIMUM[1]} or newer {GLFW_MINIMUM[0]}.x"
    for needed in (header, library):
        if not needed.exists():
            raise RuntimeError(f"Expected {expected}, found no {needed}; {GRAPHICS_INSTALL}")
    try:
        declared, running = glfw_header_version(header), glfw_runtime_version(library)
    except (OSError, RuntimeError) as error:
        raise RuntimeError(
            f"Expected {expected}, but GLFW cannot be read ({error}); {GRAPHICS_INSTALL}"
        ) from error
    found = ".".join(map(str, running))
    if declared != running or running[0] != GLFW_MINIMUM[0] or running[:2] < GLFW_MINIMUM:
        raise RuntimeError(
            f"Expected {expected}, found the library {found} with a header declaring "
            f"{'.'.join(map(str, declared))} ({keg}); {GRAPHICS_INSTALL}"
        )
    print(f"GLFW {found} ({keg}; expected {expected})", flush=True)
    loader = next(
        (
            Path(d) / "libvulkan.1.dylib"
            for d in VULKAN_LIBRARY_DIRECTORIES
            if (Path(d) / "libvulkan.1.dylib").exists()
        ),
        None,
    )
    if loader is None:
        raise RuntimeError(
            f"Expected the Vulkan loader libvulkan.1.dylib in {' or '.join(VULKAN_LIBRARY_DIRECTORIES)}, "
            f"found none; {GRAPHICS_INSTALL}"
        )
    version = ctypes.c_uint32(0)
    status = ctypes.CDLL(str(loader)).vkEnumerateInstanceVersion(ctypes.byref(version))
    api = (version.value >> 22, (version.value >> 12) & 0x3FF, version.value & 0xFFF)
    if status != 0 or api < (1, 3, 0):
        raise RuntimeError(
            f"Expected a Vulkan loader of 1.3 or newer, found {'.'.join(map(str, api))} "
            f"(status {status}, {loader}); {GRAPHICS_INSTALL}"
        )
    print(
        f"Vulkan loader {'.'.join(map(str, api))} ({loader}; programs load it by this absolute path and "
        "give its vkGetInstanceProcAddr to GLFW)",
        flush=True,
    )
    manifests = [Path(d) / VALIDATION_LAYER for d in VULKAN_LAYER_DIRECTORIES]
    manifest = next((path for path in manifests if path.exists()), None)
    if manifest is None:
        raise RuntimeError(
            f"Expected the Khronos validation layer manifest {VALIDATION_LAYER} in "
            f"{' or '.join(VULKAN_LAYER_DIRECTORIES)}, found none; {GRAPHICS_INSTALL}"
        )
    try:
        name = json.loads(manifest.read_text())["layer"]["name"]
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise RuntimeError(
            f"The validation layer manifest {manifest} cannot be read ({error}); {GRAPHICS_INSTALL}"
        ) from error
    if name != "VK_LAYER_KHRONOS_validation":
        raise RuntimeError(
            f"Expected the layer VK_LAYER_KHRONOS_validation in {manifest}, found {name!r}; {GRAPHICS_INSTALL}"
        )
    print(f"Vulkan validation layer {name} ({manifest})", flush=True)
    glslc_doctor()


def doctor(graphics: bool = True) -> None:
    """The toolchain and environment checks. `graphics` adds GLFW, the Vulkan loader and the validation
    layer (`ck doctor` does; the always-run floor group does not, its own group `doctor.graphics` does)."""
    if graphics:
        graphics_doctor()
    tools: list[tuple[str, list[str], Callable[[str], bool], str]] = [
        ("rustc", ["rustc", "--version"], lambda out: RUSTC_VERSION in out.split(), RUSTC_VERSION),
        ("pijul", ["pijul", "--version"], lambda out: PIJUL_VERSION in out.split(), PIJUL_VERSION),
        (
            "ruff",
            [hub_tool("ruff"), "--version"],
            lambda out: RUFF_VERSION in out.split(),
            RUFF_VERSION,
        ),
        (
            "ShellCheck",
            [hub_tool("shellcheck"), "--version"],
            lambda out: f"version: {SHELLCHECK_VERSION}" in out.splitlines(),
            SHELLCHECK_VERSION,
        ),
        (
            "mypy",
            [hub_tool("mypy"), "--version"],
            lambda out: out.split()[1:2] == [MYPY_VERSION],
            MYPY_VERSION,
        ),
        (
            "ripgrep",
            [ripgrep(), "--version"],
            lambda out: out.startswith("ripgrep "),
            "any version",
        ),
    ]
    for label, arguments, accepted, expected in tools:
        output = probe(label, arguments)
        print(output, flush=True)
        if not accepted(output):
            found = output.splitlines()[0] if output else "no output"
            raise RuntimeError(
                f"Expected {label} {expected}, found {found!r} ({arguments[0]}); "
                f"install it with: {INSTALL}"
            )
    # Xcode is an owner-managed application and is not pinned: its versions are recorded in every
    # log, and the analyzer needs Apple's clang from the selected Xcode.
    print(probe("Xcode", ["xcodebuild", "-version"], "install Xcode and select it"), flush=True)
    clang = probe(
        "Apple clang", ["xcrun", "--sdk", "macosx", "clang", "--version"], "install Xcode"
    )
    print(clang, flush=True)
    if "Apple clang" not in clang:
        raise RuntimeError(
            "Expected Apple clang from Xcode (the Clang static analyzer needs it); install Xcode "
            "and select it with DEVELOPER_DIR or xcode-select"
        )
    print(
        probe(
            "Metal toolchain",
            ["xcrun", "--sdk", "macosx", "metal", "--version"],
            "xcodebuild -downloadComponent MetalToolchain",
        ),
        flush=True,
    )
    print(f"Python {sys.version.split()[0]}", flush=True)
    if sys.version_info < (3, 11):  # noqa: UP036  # runtime guard: the doctor reports an old interpreter
        raise RuntimeError("Python 3.11+ required")


# ShellCheck discovery (plan section 4.4): the recipe finds shell sources itself and keeps no list.
SHELL_EXCLUDED = (".pipeline/", ".tools/", "target/", "tests/fixtures/legacy/")
SHELL_NAMES = frozenset({"sh", "bash", "dash", "ksh"})
SHELL_GUARD = "tools/bootstrap"  # the discovery must always match this file


ENV_FLAGS = frozenset("0iv")  # macOS env(1): [-0iv] [-C altwd] [-P altpath] [-S string] [-u name]
ENV_OPERANDS = frozenset("CPSu")


def env_utility(words: Iterable[str]) -> str | None:
    """The utility `env` would run, given the words after `env` on a shebang line; ValueError if the
    options cannot be read (the caller fails closed rather than skip the file).

    Follows macOS env: bundled flags (-i -v -0, and a lone `-`), operands of -C, -P and -u (given
    attached or as the next word), -S splitting its string into further words, `--`, and NAME=VALUE
    assignments before the utility."""
    words, options = list(words), True
    while words:
        word = words.pop(0)
        if options and word == "--":
            options = False
        elif options and word == "-":
            continue  # a lone dash is -i
        elif options and word.startswith("-"):
            for position, letter in enumerate(word[1:], start=1):
                if letter in ENV_FLAGS:
                    continue
                if letter not in ENV_OPERANDS:
                    raise ValueError(f"unrecognised env option {word!r}")
                operand = word[position + 1 :] or (words.pop(0) if words else None)
                if operand is None:
                    raise ValueError(f"env option -{letter} has no operand")
                if letter == "S":
                    if any(character in operand for character in "$\\'\""):
                        raise ValueError(f"cannot read the -S string {operand!r}")
                    words[0:0] = operand.split()  # -S: the string is split into further words
                break
        elif "=" in word:
            continue  # NAME=VALUE: an assignment, not the utility
        else:
            return word
    return None


def shell_interpreter(first_line: str) -> str | None:
    """The shell a `#!` line names directly or through env, else None; ValueError if it cannot be read."""
    if not first_line.startswith("#!"):
        return None
    words = first_line[2:].split()
    if not words:
        return None
    command: str | None = words[0]
    if Path(words[0]).name == "env":
        command = env_utility(words[1:])
    name = Path(command).name if command else ""
    return name if name in SHELL_NAMES else None


def shell_sources(root: Path, tracked: Iterable[str]) -> list[str]:
    """The tracked files that are shell: .sh/.bash, or a first line naming sh, bash, dash or ksh."""
    excluded, found = SHELL_EXCLUDED, []
    for name in sorted(tracked):
        path = root / name
        if name.startswith(excluded) or path.is_symlink() or not path.is_file():
            continue
        with path.open("rb") as stream:
            first = stream.readline(512).decode("utf-8", "replace").rstrip("\r\n")
        try:
            interpreter = shell_interpreter(first)
        except (
            ValueError
        ) as error:  # fail closed: a file ShellCheck might have to lint is never skipped
            raise RuntimeError(
                f"{name}: cannot tell whether the shebang {first!r} names a shell ({error})"
            ) from error
        if path.suffix in {".sh", ".bash"} or interpreter:
            found.append(name)
    return found


def shellcheck_commands() -> list[list[str]]:
    """One ShellCheck run over the discovered sources; the coverage guard fails if the bootstrap is missed."""
    root = _state.root if _state else ROOT
    shellcheck = hub_tool("shellcheck")
    if not Path(shellcheck).exists():
        raise RuntimeError(
            f"ShellCheck is not installed ({shellcheck}); install it with: {INSTALL}"
        )
    tracked = capture(["pijul", "list"]).splitlines()
    sources = shell_sources(root, tracked)
    if SHELL_GUARD not in sources:
        raise RuntimeError(
            f"ShellCheck discovery did not match {SHELL_GUARD} (matched: {sources}); "
            "the discovery rules or exclusions are wrong"
        )
    return [[shellcheck, "--severity=style", *sources]]


def check_file_sizes() -> None:
    """Fail on a tracked file that GitHub, where the owner's mirror goes, would refuse for its size."""
    root = _state.root if _state else ROOT
    large = []
    for name in sorted(capture(["pijul", "list"]).splitlines()):
        try:
            status = (root / name).lstat()
        except FileNotFoundError:
            continue  # removed from the copy, not recorded yet
        if stat.S_ISREG(status.st_mode) and status.st_size > FILE_SIZE_LIMIT:
            large.append(f"{name} ({status.st_size:,} bytes)")
    if large:
        raise RuntimeError(
            f"tracked files over {FILE_SIZE_LIMIT:,} bytes; GitHub refuses a file over 100 MB, so split "
            f"or shrink: {', '.join(large)}"
        )


def ruff_commands() -> list[list[str]]:
    ruff = str(Path(os.environ["CK_HUB"]) / ".tools/python/bin/ruff")
    # Bare commands: file discovery (including the extensionless entry points) comes from pyproject.toml.
    return [[ruff, "check"], [ruff, "format", "--check"]]


QUICK, FAST, FULL = ("quick", "fast", "full"), ("fast", "full"), ("full",)
CATEGORIES = ("floor", "affected", "optional", "full")
NEEDS = (
    "plain",
    "gpu",
    "window",
)  # a group's commands need nothing special, the GPU, or a real window
CARGO_FLAGS = ["--all-features", "--locked"]


# The scale acceptance builds as its recipe fixes it: release with the Metal feature, locked. It does not take
# `CARGO_FLAGS`, whose `--all-features` also compiles in the test-only seams and is not the measured build.
SCALE_CARGO_FLAGS = ["--locked", "--features", "metal"]
# CK-162: the same recipe on Vulkan builds in release with the Vulkan feature, locked, and never with `--all-features`.
VULKAN_SCALE_CARGO_FLAGS = ["--locked", "--features", "vulkan"]


def scale_test(package: str, target: str, flags: Sequence[str] = SCALE_CARGO_FLAGS) -> list[str]:
    """The scale harness `target` of `package` in release, as the recipe builds it (`flags`: Metal's by default)."""
    return ["cargo", "test", "--release", "-p", package, "--test", target, *flags]


def cargo_test(selection: Sequence[str], after: Sequence[str] = ()) -> list[str]:
    """`cargo test` over the units `selection` names (`-p`, `--lib`, `--bin`, `--test`, `--doc`), with
    every feature, locked; `after` goes to the test runners (a split runner's `--set`)."""
    return ["cargo", "test", *selection, *CARGO_FLAGS, *(["--", *after] if after else [])]


# The Python test suite runs as several bounded `unittest-<group>` steps instead of one long step. Each
# module is loaded by its own `unittest discover -s tests -p <module>.py` exactly as the single
# `discover` did (same working directory, environment and loader: the test modules import their
# siblings by bare name, which a plain `python -m unittest <module>` could not resolve); a group
# runs its modules one after another. The groups were sized from the per-module times of a quiet
# full run (every group well under 3 minutes); `test_check` carries most of the
# `check` group because `RealToolchain` builds a copy of the workspace, so that group grows with the
# workspace's dependencies, and the groups are regrouped when one nears the target. The guard below
# makes a module in no group, in two groups, or missing a failure before any step runs.
UNITTEST_GROUPS: tuple[tuple[str, tuple[str, ...]], ...] = (
    # CK-351: the production drainage helper is deliberately stdlib-only so its valley-flow rule can
    # be checked whenever either the map scripts or this retained contract changes.
    ("map", ("test_map_drainage", "test_map_weather", "test_map_backdrop", "test_map_materials")),
    (
        "batch",
        (
            "test_batch",
            "test_batch_reviews",
            "test_batch_validation",
            "test_batch_publish",
            "test_batch_docs",
            "test_batch_recovery",
            "test_gate",
            "test_gate_criteria",
            "test_gate_criteria_provenance",
            "test_gate_criteria_policy",
            "test_gate_criteria_gemini",
            "test_gate_criteria_gemini_models",
            "test_gate_criteria_gemini_policy",
            "test_hashing",
            "test_lock_holders",
        ),
    ),
    # CK-84: the catalog tests read Rust sources, native files and manifests of the crates, so they are
    # selected by those inputs (UNITTEST_PATHS) and sit apart from the batch tests, which are not.
    (
        "catalog",
        (
            "test_check_catalog",
            "test_check_catalog_crates",
            "test_check_catalog_metal_and_scale",
            "test_check_catalog_vulkan_and_app",
            "test_check_catalog_guards",
            "test_check_catalog_cli",
        ),
    ),
    (
        "check",
        (
            "test_check",
            "test_check_python_groups",
            "test_check_steps",
            "test_check_slots",
            "test_check_watchdog",
            "test_check_watchdog_signals",
            "test_check_env",
            "test_lint_policy",
            "test_repo_docs_isolation",
            "test_rgignore",
            "test_procscan",
        ),
    ),
    ("lints", ("test_rust_lints",)),
    # CK-348: the Ireland water import tooling (`assets/map/ireland/import_waters.py`) in plain Python, selected by the map
    # data and scripts it reads and by its own test modules (UNITTEST_PATHS).
    (
        "waters",
        (
            "test_map_waters",
            "test_map_waters_cells",
            "test_map_waters_outputs",
            "test_map_waters_sea",
            "test_map_waters_drainage",
        ),
    ),
    (
        "network",
        (
            "test_map_network",
            "test_map_network_storage",
            "test_map_network_commands",
            "test_map_network_ireland",
            "test_map_network_crossings",
            "test_map_network_water",
            "test_map_network_ireland_water",
            "test_map_network_rust_water",
        ),
    ),
    (
        "bootstrap",
        (
            "test_bootstrap",
            "test_pipeline",
            "test_owner_signoff",
            "test_chat",
            "test_chat_ci",
            "test_chat_records",
            "test_chatfix",
            "test_check_tools",
        ),
    ),
    (
        "lease",
        (
            "test_lease",
            "test_scratch",
            "test_gc",
            "test_records",
            "test_pipeline_api",
            "test_rollout",
            "test_cli_retired",
            "test_guide",
            "test_guide_runs",
            "test_guide_validation",
            "test_guide_documents",
        ),
    ),
)


def unittest_step(group: str, modules: Sequence[str]) -> Step:
    """The step `unittest-<group>`: one `discover` per module, in the group's order."""
    return Step(
        f"unittest-{group}",
        FAST,
        lambda: [
            [
                hub_tool("python")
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
        description=UNITTEST_DESCRIPTIONS.get(group, f"Python tests of the {group} group."),
        paths=UNITTEST_PATHS.get(group, PYTHON_PATHS),
    )


# What each Python test group exercises. The groups run no Rust unit that opens a window or takes the GPU:
# `test_check`'s real-toolchain lease test runs a planned recipe over `rust.core` (REAL_TOOLCHAIN_GROUPS).
UNITTEST_DESCRIPTIONS = {
    "map": "The standard-library production drainage rule for Ireland fertility, selected with map scripts and its retained grid contract.",
    "batch": "Python tests of the batch gate, the gate criteria, hashing and the lock holders.",
    "catalog": "Python tests of the check catalog: group ownership of every test unit, the planner, and the "
    "source scans of the crates (all Rust source directories, the native and Vulkan test files, the manifests).",
    "check": "Python tests of the check runner, its lint policy, the docs isolation and the process scan.",
    "lints": "The workspace lint configuration and the Rust suppression policy.",
    "waters": "Python tests of the Ireland water import tooling: the list, the network, the widths, the cells and the mask.",
    "network": "Python tests of the travel network tool and Ireland network data.",
    "bootstrap": "Python tests of the bootstrap, the pipeline, the owner sign-off, the chat and the tools.",
    "lease": "Python tests of the checkout lease, gc, the records, the pipeline API, roll-outs, the guide and the test runs' temp folders.",
}
PYTHON_PATHS = (
    "tools/",
    "tests/",
    "skills/",
    "stubs/",
    "pijul.toml",
    "pyproject.toml",
    "AGENTS.md",
    "CLAUDE.md",
)
TOOLCHAIN_PATHS = ("Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml", ".cargo/")


def economy_crate_dirs(root: Path = ROOT) -> tuple[str, ...]:
    """Repository-relative directory patterns for on-disk `crates/economy` and `crates/economy-*` crates."""
    crates = root / "crates"
    if not crates.is_dir():
        return ()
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
    return tuple(f"crates/{name}/" for name in names)


def economy_test_packages(root: Path = ROOT) -> tuple[str, ...]:
    """Cargo package names of testable `crates/economy*` crates (excluding `crates/economy-test-support/`)."""
    packages: list[str] = []
    for relative in economy_crate_dirs(root):
        if relative == "crates/economy-test-support/":
            continue
        manifest = tomllib.loads((root / relative / "Cargo.toml").read_text(encoding="utf-8"))
        package = manifest["package"]
        assert isinstance(package, dict) and isinstance(package["name"], str)
        packages.append(package["name"])
    return tuple(packages)


def rust_source_dirs_for(root: Path = ROOT) -> tuple[str, ...]:
    """Workspace Rust crate directory patterns including dynamically discovered `crates/economy*` crates."""
    return (
        "apps/codekarl/",
        "crates/gpu-metal/",
        "crates/gpu-vulkan/",
        "crates/input/",
        "crates/log/",
        "crates/lua/",
        "crates/map/",
        "crates/render-2d/",
        "crates/resources/",
        "crates/runtime/",
        "crates/sim/",
        *economy_crate_dirs(root),
        "crates/characters/",
        "crates/window/",
        "crates/window-cocoa/",
        "crates/window-glfw/",
    )


ECONOMY_CRATE_DIRS = economy_crate_dirs(ROOT)
RUST_SOURCE_DIRS = rust_source_dirs_for(ROOT)
# CK-263: the catalog tests parse these Rust test commands and their cross-file inputs, so edits to
# scanned Rust sources select the inventory test as well as the owning crate groups.
CATALOG_PATHS = (*PYTHON_PATHS, *RUST_SOURCE_DIRS)
GATE_TOOL_PATHS = (
    "tools/check.py",
    "tools/ck",
    "tools/environment.py",
    "tools/launcher.py",
    "tools/pipeline.py",
    "tools/gate/",
    "tools/bootstrap",
    "tools/bootstrap/",
)
GATE_UNITTEST_GROUPS = ("batch", "check", "bootstrap", "lease")
GATE_TEST_PATHS = tuple(
    f"tests/{module}.py"
    for group, modules in UNITTEST_GROUPS
    if group in GATE_UNITTEST_GROUPS
    for module in modules
)
GATE_PATHS = (*GATE_TOOL_PATHS, *GATE_TEST_PATHS)
UNITTEST_PATHS = {
    "batch": GATE_PATHS,
    "catalog": CATALOG_PATHS,
    # CK-351: edits to the production map scripts and the stdlib drainage contract select its retained tests.
    "map": (
        "assets/map/",
        "assets/game/weather.toml",
        "tools/generate_weather.py",
        "tests/test_map_drainage.py",
        "tests/test_map_weather.py",
        "tests/test_map_backdrop.py",
        "tests/test_map_materials.py",
        "crates/map/tests/fixtures/",
        "assets/scenarios/ireland-768/locations.toml",
    ),
    "check": GATE_PATHS,
    # This is a Python tooling test. Rust source changes run the unconditional Clippy floor; they do not
    # select a test group owned by the tools area.
    "lints": (*PYTHON_PATHS, "clippy.toml", "tests/test_rust_lints.py"),
    # `AnalyzerBuild` builds a copy of the workspace's `ck-gpu-metal` offline with the analyzer on, and edits
    # its real bridge source: the crate's files and the toolchain files it builds with are its inputs.
    "bootstrap": GATE_PATHS,
    "lease": GATE_PATHS,
    # CK-348: the tooling under `assets/map/` and its test modules; the tests use no other tool or test file.
    "waters": (
        "assets/map/",
        "tests/map_waters_fix.py",
        "tests/test_map_waters.py",
        "tests/test_map_waters_cells.py",
        "tests/test_map_waters_outputs.py",
        "tests/test_map_waters_sea.py",
        "tests/test_map_waters_drainage.py",
    ),
    "network": (
        "assets/map/",
        "assets/scenarios/ireland-768/",
        "crates/map/tests/network/",
        "tests/map_network_fix.py",
        "tests/test_map_network.py",
        "tests/test_map_network_storage.py",
        "tests/test_map_network_commands.py",
        "tests/test_map_network_ireland.py",
        "tests/test_map_network_crossings.py",
        "tests/test_map_network_water.py",
        "tests/test_map_network_ireland_water.py",
        "tests/test_map_network_rust_water.py",
    ),
}

# The groups the real-toolchain lease test runs (`check.py --group ...`): focus-free, real Cargo work.
REAL_TOOLCHAIN_GROUPS = ("rust.core",)


def discoverable_modules(tests: Path) -> tuple[list[str], list[str]]:
    """The test modules `unittest discover -s tests` loads (default pattern `test*.py`), by name,
    and the packages below `tests` it would also descend into (which the groups cannot name)."""
    modules = sorted(path.stem for path in tests.glob("test*.py") if path.is_file())
    packages = sorted(
        str(path.parent.relative_to(tests)) for path in tests.rglob("__init__.py") if path.is_file()
    )
    return modules, packages


def verify_groups(tests: Path, groups: Sequence[tuple[str, Sequence[str]]] | None = None) -> None:
    """Fail, naming every offending module, unless the groups cover the tests directory exactly."""
    problems = group_problems(tests, groups) if tests.is_dir() else []
    if problems:
        raise RuntimeError("; ".join(problems))


def guard_groups(level: str, steps: Sequence[Step] | None) -> None:
    """The real recipe, fast or full, in a run on a copy: its tests directory must be covered exactly."""
    if steps is None and level in ("fast", "full") and _state is not None:
        verify_catalog()
        verify_groups(_state.root / "tests")


def group_problems(
    tests: Path, groups: Sequence[tuple[str, Sequence[str]]] | None = None
) -> list[str]:
    """What is wrong with the groups for this tests directory, one message per problem: a module in
    no group, a module in two groups, a group naming a module that does not exist, or a package of
    tests the groups cannot select."""
    groups = UNITTEST_GROUPS if groups is None else groups
    modules, packages = discoverable_modules(tests)
    placed: dict[str, list[str]] = {}
    for group, names in groups:
        for name in names:
            placed.setdefault(name, []).append(group)
    problems = [
        f"test module {name} is in no unittest group (add it to UNITTEST_GROUPS in tools/check.py)"
        for name in modules
        if name not in placed
    ]
    problems += [
        f"test module {name} is in more than one unittest group: {', '.join(found)}"
        for name, found in placed.items()
        if len(found) > 1
    ]
    problems += [
        f"unittest group {', '.join(found)} names {name}, which is not a test module in tests/"
        for name, found in placed.items()
        if name not in modules
    ]
    problems += [
        f"tests/{package} is a package: its modules cannot be selected by the unittest groups"
        for package in packages
    ]
    return problems


# The catalog: every check group, in run order. Floor groups always run; affected groups run when a changed
# path matches their patterns (or when the plan fails wide); optional groups only when named. A group's
# `needs` covers every command it starts, nested recipes included. `doc` and `rust.*`/`metal.gpu`/
# `native.window` and `metal.window-*` set `analyze` (they share the build-script unit); Clippy does not.
# The plain core group owns these backend-neutral crates. Changes to dependencies do not select dependents;
# dependency breakage is checked at milestone completion.
NEUTRAL_CRATES = (
    "crates/input/",
    "crates/log/",
    "crates/lua/",
    "crates/runtime/",
    "crates/window/",
)
# Window groups own one crate each. Their test targets may compile support from other crates, but those
# dependencies never cause the dependent window group to be selected.
METAL_WINDOW_FILES = ("crates/gpu-metal/",)
# CK-144: these presenter modules contain only off-screen `readback*` cases, so `metal.gpu` covers them without
# opening a window. Move a module directory to `METAL_WINDOW_FILES` if it gains a window case.
METAL_PRESENTER_GPU_ONLY = (
    "crates/gpu-metal/tests/presenter_instanced/",
    "crates/gpu-metal/tests/presenter_bindless/",
)
# The application owns its manifests, code, tests and shipped configuration inputs.
APP_SOURCE_FILES = (
    "apps/codekarl/Cargo.toml",
    "apps/codekarl/build.rs",
    "apps/codekarl/src/native.rs",
    "apps/codekarl/src/windowed.rs",
)
APP_NATIVE_WINDOW_FILES = (
    *APP_SOURCE_FILES,
    "apps/codekarl/tests/windowed.rs",
    "apps/codekarl/tests/support/colour_settings.lua",
    "apps/codekarl/tests/native/",
    # CK-231's window witness, compiled into `windowed.rs` (and `vulkan_app.rs`) as a support module.
    "apps/codekarl/tests/support/map_modes.rs",
)
VULKAN_APP_FILES = (
    "apps/codekarl/Cargo.toml",
    "apps/codekarl/build.rs",
    "apps/codekarl/src/vulkan.rs",
    "apps/codekarl/src/vulkan/",
    "apps/codekarl/tests/native/",
    "apps/codekarl/tests/support/map_modes.rs",
    "apps/codekarl/tests/vulkan_app.rs",
    "apps/codekarl/tests/vulkan_app/",
)
APP_METAL_GPU_FILES = (
    *APP_SOURCE_FILES,
    "specs/bootstrap.json",
    "apps/codekarl/tests/cli_spec.rs",
    "apps/codekarl/tests/cli_spec/",
)
# Backend availability, feature records and fake compositions reaching the non-Metal metrics clock.
APP_DEFAULT_TESTS = (
    # windowed fake reaches the non-Metal metrics clock.
    "real_supervise_composition_ends_parent_and_spawn_closure_writers_before_finish",
    # asserts the feature record in the default build.
    "a_configuration_without_a_window_backend_runs_headless",
    # asserts the feature record in the default build.
    "headless_wins_over_a_configured_backend_and_checks_no_availability",
    # asserts the feature record in the default build.
    "the_new_command_line_errors_and_the_bare_option_word_rule_are_usage_errors_before_anything_starts",
    # asserts the feature record in the default build.
    "the_checker_accepts_the_expected_output_and_rejects_every_kind_of_difference",
    # asserts the feature record in the default build.
    "an_empty_file_is_the_defaults_with_the_file_named",
    # asserts the feature record in the default build.
    "the_level_filters_records_and_a_category_level_overrides_it",
    # asserts the feature record in the default build.
    "colour_always_wraps_the_level_token_in_ck_logs_escape_codes",
    # asserts the feature record in the default build.
    "a_child_cannot_inherit_an_exposed_pipe_from_a_parallel_test",
    # asserts the feature record in the default build.
    "a_table_is_still_accepted_as_an_inline_table",
    # asserts the feature record in the default build.
    "an_explicit_path_that_looks_like_a_flag_is_still_a_path",
    # compiled backend availability.
    "each_backend_is_available_exactly_with_its_own_feature",
    # real binary rejects unavailable Metal.
    "a_configured_backend_that_is_not_available_is_a_configuration_error",
    # real binary checks Metal and Vulkan availability on override.
    "backend_overrides_the_configuration_and_the_overriding_backend_is_the_one_checked",
    # asserts the feature record in the default build.
    "no_configuration_runs_headless_with_the_mode_record_right_after_the_features",
    # asserts the feature record in the default build.
    "the_default_run_logs_five_timestamped_records_and_exits_cleanly",
    # asserts the feature record in the default build.
    "an_explicit_configuration_without_timestamps_or_colour_gives_the_exact_text",
    # windowed fake reaches the non-Metal metrics clock.
    "a_windowed_composition_gives_the_ui_vm_the_texture_scene_and_frame_apis_and_the_publishing_hook",
    # windowed fake reaches the non-Metal metrics clock.
    "the_windowed_compositions_send_the_legacy_render_quad_through_the_compatibility_lane",
    # windowed fake reaches the non-Metal metrics clock.
    "the_glfw_vulkan_composition_accepts_the_metrics_mark",
)


def app_paths_for(root: Path = ROOT) -> tuple[str, ...]:
    """Path patterns claiming application and dynamically discovered `crates/economy*` edits."""
    return (
        "apps/codekarl/",
        *economy_crate_dirs(root),
        "crates/map/tests/network/",
        "crates/map/tests/fixtures/backdrop/",
        "config/",
        "scripts/",
        "assets/",
        "specs/",
    )


APP_PATHS = app_paths_for(ROOT)


def economy_core_commands(root: Path = ROOT) -> list[list[str]]:
    """Cargo unit and doctest commands for all testable on-disk economy crates and `ck-characters`."""
    packages = economy_test_packages(root)
    return [
        *[cargo_test(["-p", package]) for package in packages],
        cargo_test(["-p", "ck-characters"]),
        *[cargo_test(["-p", package, "--doc"]) for package in packages],
    ]


def _economy_core_paths(econ_dirs: Sequence[str]) -> tuple[str, ...]:
    return (
        *econ_dirs,
        "crates/characters/",
        "assets/game/peoples.toml",
        # CK-361: the genetic data (haplogroup tables and trait rules) loads with the rules and seeds every pop.
        "assets/game/genetics/",
        # CK-362: the personality data loads with the rules; the characters tests build characters from it.
        "assets/game/personality.toml",
        # CK-363: the character event data loads with the rules; the characters tests run the events.
        "assets/game/events/",
        # CK-364: the life-cycle and name data load with the rules; the characters tests run death, births and names.
        "assets/game/lifecycle/",
        # shipped_economy_and_ireland_start_data_are_strictly_valid loads these rules and start.
        "assets/game/economy.toml",
        # CK-456/457: demographic and disease data are exercised by economy and character tests.
        "assets/game/causes.toml",
        "assets/game/diseases.toml",
        "assets/game/weather.toml",  # CK-446: the bog-only fuel witness reads hourly weather rules.
        "assets/scenarios/ireland-768/economy.toml",
    )


# CK-509: the tests of `methods.year` by name: twelve of the `codekarl` library, then six of the economy crates (CK-668, CK-676). Each
# carries `#[ignore]` naming `methods.year`, so `rust.app` and `economy.core` skip it; the group runs them with `--ignored`.
# A test that steps 365 or more simulated days of the shipped game, a shipped scenario, the economy soak or a fixture it builds belongs
# here (a shorter test stays in its group, however long it takes).
YEAR_SCALE_TESTS = (
    "shipped_yearly_monthly_looks_report_passing_moves",
    "the_shipped_game_runs_ten_years_without_an_error",
    "a_year_of_the_shipped_scenario_follows_its_seeded_opening",
    "fixed_seed_and_horizon_produce_byte_identical_csv",
    "ten_year_soak_reports_the_surviving_herds",
    "ten_year_authored_islands_record_death_causes",
    "five_years_of_switching_saved_at_the_named_points_follow_the_unbroken_game_by_both_load_paths",
    "adding_daily_weather_keeps_a_year_of_economy_identical",
    "fixture_stretches_remain_unchanged_through_the_real_daily_and_monthly_systems",
    "the_shipped_scenario_runs_a_year_from_its_seeded_opening",
    "a_year_of_the_shipped_game_with_seeded_herds_and_levels_that_switch",
    "the_shipped_economy_runs_ten_years_with_levels_that_switch_without_an_error",
)
# The one that begins with a real start runs whole days above the opening (CK-914), and DT-1 year-scale witnesses moved to
# `day_lib_a` (CK-924).
ECONOMY_WORLD_YEAR_SCALE_TESTS = ("two_years_of_the_real_start_follow_seeded_opening",)
ECONOMY_WORLD_DAY_LIB_A_YEAR_SCALE_TESTS = (
    "shipped_herd_daily_pause_witness",
    "shipped_herd_starvation_pause_witness",
    "category_labels_do_not_change_production",
)
SWITCHING_YEAR_SCALE_TESTS = (
    "where_no_move_passes_two_years_are_day_for_day_the_build_without_switching",
    "a_five_year_daily_replay_has_deterministic_first_of_month_moves",
)
ECONOMY_YEAR_SCALE_TESTS = ()

_BASE_STEPS = [
    # The doctor comes first: a missing tool is then reported as a fault of the machine, not as a failed check.
    Step(
        "doctor",
        FAST,
        action=lambda: doctor(graphics=False),
        description="The toolchain and environment doctor. Claims the documentation, licence and editor files, "
        "which have no test group of their own.",
        category="floor",
        paths=(
            "docs/",
            "README.md",
            "LICENSE",
            ".gitignore",
            ".ignore",
            ".rgignore",
            ".vscode/",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ),
    ),
    Step(
        "doctor.graphics",
        FAST,
        action=lambda: graphics_doctor(),
        description="GLFW 3.4 or newer 3.x, the Vulkan loader and the Khronos validation layer are installed "
        "(a missing piece fails, naming the install command).",
        paths=("tools/bootstrap", "tools/bootstrap/"),
    ),
    Step(
        "fmt",
        QUICK,
        lambda: [["cargo", "fmt", "--all", "--", "--check"]],
        description="rustfmt over the workspace.",
        category="floor",
    ),
    Step(
        "ruff",
        QUICK,
        ruff_commands,
        description="Ruff lint and format check over the Python tools and tests.",
        category="floor",
    ),
    Step(
        "shellcheck",
        QUICK,
        shellcheck_commands,
        description="ShellCheck over the tracked shell sources.",
        category="floor",
    ),
    Step(
        "file-sizes",
        QUICK,
        action=lambda: check_file_sizes(),
        description="No tracked file is over 95,000,000 bytes: GitHub would refuse it.",
        category="floor",
    ),
    Step(
        "clippy",
        FAST,
        action=check_clippy,
        description="Clippy over every workspace target with all features (compiles all tests, runs none). It is the compile check of the "
        "Vulkan path: ck-gpu-vulkan, ck-window-glfw, the Vulkan render-2d code and the application's Vulkan tests are compiled here, which is "
        "all that runs of them while Vulkan is compile-only.",
        category="floor",
    ),
    Step(
        "doc",
        FAST,
        lambda: [["cargo", "doc", "--workspace", "--no-deps", "--all-features", "--locked"]],
        analyze=True,
        env=(("RUSTDOCFLAGS", "-D warnings"),),  # includes rustdoc::broken_intra_doc_links
        description="rustdoc over the workspace with warnings as errors (compiles, runs no test).",
        category="floor",
    ),
    Step(
        "rust.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-log", "-p", "ck-lua", "-p", "ck-runtime", "-p", "ck-window"])
        ],
        full_spec=True,
        analyze=True,
        description="Every Rust test of the backend-neutral crates (log, lua, runtime, window with its fakes).",
        paths=NEUTRAL_CRATES,
    ),
    Step(
        "rust.app",
        FAST,
        lambda: [
            cargo_test(
                [
                    "-p",
                    "codekarl",
                    # CK-131: the program is the library (its unit tests); the binary is a thin `main` with none.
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
                    # CK-207: the windowless regression for the window tests' output-stream assertions.
                    "--test",
                    "ui_pointer_streams",
                ],
            ),
            cargo_test(["-p", "codekarl", "--test", "cli_spec"], ["--set", "plain"]),
            # Cargo refuses `--doc` beside other target selectors (CK-131: the library has doctests to run).
            cargo_test(["-p", "codekarl", "--doc"]),
        ],
        full_spec=True,
        analyze=True,
        description="The codekarl application's tests without a real window or the GPU, with every feature "
        "(unit and boundary tests over fakes, the CLI spec's plain cases, Lua VMs, modes, signals, runtime).",
        category="full",
        paths=APP_PATHS,
    ),
    # CK-44: the application without its `metal` feature. The CLI spec runner's normal mode shows the
    # skipped Metal case without failing it, so this step must not see CK_REQUIRE_FULL_SPEC, not even
    # one the caller exported (`State.environment` copies the parent environment).
    Step(
        "rust.app-default",
        FAST,
        lambda: [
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
                *APP_DEFAULT_TESTS,
            ],
            ["cargo", "test", "-p", "codekarl", "--test", "cli_spec", "--locked"],
            # CK-162: the application with the `vulkan` feature and no `metal` feature must compile everywhere its
            # sources are (a Linux-only break shows here, on a Mac, as a build error); every target is compiled, none run.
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
        env_remove=("CK_REQUIRE_FULL_SPEC",),
        description="The codekarl application's tests without its `metal` feature (the Metal CLI case is "
        "shown skipped); its real-window test target is empty without the feature; and a build of every "
        "target with the `vulkan` feature alone (CK-162).",
        category="full",
        paths=APP_PATHS,
    ),
    # CK-84: the Metal presenter's static guard. It reads files and opens no window and uses no GPU, so it is
    # its own group, selected by what it reads (the crate and the application's sources), and `metal.gpu`
    # no longer runs it.
    Step(
        "metal.isolation",
        FAST,
        lambda: [cargo_test(["-p", "ck-gpu-metal", "--test", "hook_isolation"])],
        analyze=True,
        description="The Metal presenter's hook isolation: nothing in codekarl's sources names the hidden "
        "constructor or the hooks type, and the native sources hold no volatile access (reads files only).",
        paths=("crates/gpu-metal/",),
    ),
    Step(
        "metal.gpu",
        FAST,
        lambda: [
            cargo_test(
                [
                    "-p",
                    "ck-gpu-metal",
                    "--lib",
                    "--test",
                    "gpu_probe",
                    "--test",
                    "textures",
                    "--test",
                    "shader_debug",
                ]
            ),
            cargo_test(["-p", "ck-gpu-metal", "--doc"]),
            cargo_test(["-p", "ck-gpu-metal", "--test", "presenter"], ["--set", "gpu"]),
        ],
        full_spec=True,
        analyze=True,
        needs="gpu",
        description="The ck-gpu-metal tests that need the GPU but open no window: the GPU probe, readback, "
        "presenter GPU cases and library tests (hook isolation is `metal.isolation`).",
        paths=("crates/gpu-metal/",),
    ),
    Step(
        "app.metal-gpu",
        FAST,
        lambda: [cargo_test(["-p", "codekarl", "--test", "cli_spec"], ["--set", "gpu"])],
        full_spec=True,
        analyze=True,
        needs="gpu",
        description="The codekarl application's `--metal-smoke` CLI case, using the GPU without opening a window.",
        paths=APP_METAL_GPU_FILES,
    ),
    Step(
        "native.window",
        FAST,
        lambda: [cargo_test(["-p", "ck-window-cocoa"])],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The Cocoa backend's native window tests.",
        paths=("crates/window-cocoa/",),
    ),
    Step(
        "app.native-window",
        FAST,
        lambda: [cargo_test(["-p", "codekarl", "--test", "windowed"])],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The codekarl application's native real-window test target.",
        paths=APP_NATIVE_WINDOW_FILES,
    ),
    Step(
        "app.ui-witness",
        (),
        lambda: [
            cargo_test(
                ["-p", "codekarl", "--test", "windowed"],
                [
                    "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window",
                    "a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag",
                ],
            )
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The two shipped UI window witnesses (places list and time bar), each in quiet and typing mode; "
        "a same-plan app.native-window run covers these cases.",
        paths=(
            "scripts/ui/",
            "assets/ui/",
            "apps/codekarl/src/ui_link.rs",
            "apps/codekarl/src/ui_link/",
            "apps/codekarl/src/window_api.rs",
        ),
    ),
    Step(
        "render2d.metal-window",
        FAST,
        lambda: [
            cargo_test(
                [
                    "-p",
                    "ck-render-2d",
                    "--test",
                    "metal_window",
                    # CK-210: scene groups read back off screen through the presenter (the GPU, no window).
                    "--test",
                    "metal_group_readback",
                ]
            )
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="ck-render-2d's Metal backend test target on a real window, and its off-screen group readback.",
        paths=("crates/render-2d/",),
    ),
    # CK-142: the Metal presenter's windowed cases, split by the module they are listed in so that no window group nears the
    # batch timing gate (the single `native.window` took 289 s against the 270 s gate). Each runs one of the presenter's window sets
    # (`--set window-core|window-scene|window-compat|window-instanced`); the checker control runs in every one.
    Step(
        "metal.window-core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-gpu-metal", "--test", "presenter"], ["--set", "window-core"]),
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The Metal presenter's windowed cases of `presenter.rs`, `presenter_quad/` and `presenter_map/` (real windows, "
        "under Metal validation and the Main Thread Checker).",
        paths=("crates/gpu-metal/",),
    ),
    Step(
        "metal.window-scene",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-gpu-metal", "--test", "presenter"], ["--set", "window-scene"]),
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The Metal presenter's windowed scene cases of `presenter_scene/cases.rs` (the "
        "texture driver, tickets, proof and rollback).",
        paths=("crates/gpu-metal/",),
    ),
    # CK-145: `presenter_scene/compat.rs` split out of `metal.window-scene` (128.2 s against the 135 s target) as CK-142 split
    # the presenter's cases: by module, on the same shared path tuple.
    Step(
        "metal.window-compat",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-gpu-metal", "--test", "presenter"], ["--set", "window-compat"]),
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The Metal presenter's windowed compatibility-quad cases of `presenter_scene/compat.rs` "
        "(the first-frame gate, the held replacement image, and their bindless forms).",
        paths=("crates/gpu-metal/",),
    ),
    Step(
        "metal.window-instanced",
        FAST,
        lambda: [
            cargo_test(
                ["-p", "ck-gpu-metal", "--test", "presenter"], ["--set", "window-instanced"]
            ),
        ],
        full_spec=True,
        analyze=True,
        needs="window",
        description="The Metal presenter's windowed instanced-scene cases of `presenter_scene/instanced.rs` "
        "(the checker's start-up contract, batching, the instance buffer and the bindless frames).",
        paths=("crates/gpu-metal/",),
    ),
    Step(
        "travel.scale",
        (),
        lambda: [
            cargo_test(
                ["-p", "codekarl", "--test", "travel_scale"],
                ["--ignored"],
            )
        ],
        category="optional",
        description="Exhaustive Ireland travel reachability from every place. Owner-only (CK-513): it runs only when the owner asks for "
        "it specifically, with `--group travel.scale`; no level runs it.",
        paths=(
            "apps/codekarl/tests/travel_scale.rs",
            "apps/codekarl/src/game/travel.rs",
            "apps/codekarl/src/game/travel/",
            "crates/sim/src/travel.rs",
            "crates/sim/src/travel/",
            "assets/scenarios/ireland-768/",
        ),
    ),
    Step(
        "methods.year",
        (),
        lambda: [
            [
                "cargo",
                "test",
                "-p",
                "codekarl",
                "--lib",
                "--locked",
                "--",
                "--ignored",
                "--nocapture",
                *YEAR_SCALE_TESTS,
            ],
            [
                "cargo",
                "test",
                "-p",
                "ck-economy-world",
                "--test",
                "whole_day",
                "--locked",
                "--",
                "--ignored",
                "--nocapture",
                *ECONOMY_WORLD_YEAR_SCALE_TESTS,
            ],
            [
                "cargo",
                "test",
                "-p",
                "ck-economy-world",
                "--test",
                "day_lib_a",
                "--locked",
                "--",
                "--ignored",
                "--nocapture",
                *ECONOMY_WORLD_DAY_LIB_A_YEAR_SCALE_TESTS,
            ],
            [
                "cargo",
                "test",
                "-p",
                "ck-economy-world",
                "--test",
                "switching_daily",
                "--locked",
                "--",
                "--ignored",
                "--nocapture",
                *SWITCHING_YEAR_SCALE_TESTS,
            ],
        ],
        category="optional",
        description="Year-scale tests, twelve of the codekarl library and six of the economy crates, CK-509: a test that steps "
        "365 or more simulated days of the shipped game, "
        "a shipped scenario, the economy soak or a fixture it builds. The shipped Ireland year's monthly production-method "
        "look, ten years of the shipped game with levels that switch (CK-409), the soak's years and herds, the authored "
        "islands' ten years, the shipped scenario's year in the economy, the game and the seeded opening, and the fixture "
        "years (five switching years saved and loaded, the daily weather year, the stretches year). In the economy crates "
        "(CK-668, CK-676): two years of the shipped-levels fixture and of the herd fixture, fed and unfed, a year of production "
        "with and without category labels, and two and five years of switching. Owner-only "
        "(CK-513): it runs only when the owner asks for it specifically, with `--group methods.year`; no level, planned "
        "check or batch runs it.",
        paths=(
            "apps/codekarl/src/game/setup.rs",
            "apps/codekarl/src/game/setup/",
            *ECONOMY_CRATE_DIRS,
        ),
    ),
    # CK-130: each optional scale group owns one crate. Both stay outside every level and run only when named, as `methods.year` and
    # `travel.scale` do (CK-513: owner-only).
    Step(
        "metal.scale",
        (),
        lambda: [scale_test("ck-render-2d", "scale")],
        env=(("CK_SCALE_RUN", "1"),),
        needs="window",
        category="optional",
        description="The ck-render-2d milestone 5 scale harness (owner-scheduled, measured but not gated).",
        paths=(
            "crates/render-2d/tests/scale.rs",
            "crates/render-2d/tests/scale/",
        ),
    ),
    Step(
        "app.metal-scale",
        (),
        lambda: [scale_test("codekarl", "scale_lua")],
        env=(("CK_SCALE_RUN", "1"),),
        needs="window",
        category="optional",
        description="The codekarl application's milestone 5 Lua scale profile (owner-scheduled, measured but not gated).",
        paths=("apps/codekarl/tests/scale_lua.rs", "config/scale-lua.toml"),
    ),
    # CK-162: the milestone 5.5 scale run on Vulkan (`glfw-vulkan` on MoltenVK), an OPTIONAL group like `metal.scale`: it opens a 1920 x 1080
    # window and holds the GPU for minutes, so it runs only when named (`--group vulkan.scale`), only when the owner has scheduled it, and never
    # in a batch or at any level. The two crate-owned harnesses are separate groups.
    Step(
        "vulkan.scale",
        (),
        lambda: [scale_test("ck-render-2d", "vulkan_scale", VULKAN_SCALE_CARGO_FLAGS)],
        env=(("CK_SCALE_RUN", "1"),),
        needs="window",
        category="optional",
        description="The ck-render-2d milestone 5.5 Vulkan scale harness (owner-scheduled, measured but not gated).",
        paths=(
            "crates/render-2d/tests/vulkan_scale.rs",
            "crates/render-2d/tests/vulkan_scale/",
        ),
    ),
    Step(
        "app.vulkan-scale",
        (),
        lambda: [scale_test("codekarl", "vulkan_scale_lua", VULKAN_SCALE_CARGO_FLAGS)],
        env=(("CK_SCALE_RUN", "1"),),
        needs="window",
        category="optional",
        description="The codekarl application's milestone 5.5 Vulkan Lua scale profile (owner-scheduled, measured but not gated).",
        paths=("apps/codekarl/tests/vulkan_scale_lua.rs", "config/scale-lua-vulkan.toml"),
    ),
    Step(
        "input.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-input", "--lib"]),
            cargo_test(["-p", "ck-input", "--test", "pointer_no_alloc"]),
            cargo_test(["-p", "ck-input", "--doc"]),
        ],
        analyze=True,
        description="The portable physical-key names, binding validation and bounded pure action mapper (no native input, GPU or window).",
        paths=("crates/input/",),
    ),
    Step(
        "map.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-map"]),
            cargo_test(["-p", "ck-map", "--doc"]),
        ],
        description="The backend-neutral map coordinate, camera, reference-colour, river-coverage and preview-tool contract (no GPU or window).",
        paths=(
            "crates/map/",
            # CK-181: Ireland's shipped map data, which `crates/map/tests/ireland.rs` loads and validates: a data-only change selects it.
            "assets/map/",
            # CK-191: scenario files are loaded and validated by `ck-map`.
            "assets/scenarios/",
        ),
    ),
    # CK-190: the simulation core (calendar, scheduler, commands and the real-time clock): integer arithmetic, no GPU, window, Lua or
    # logging dependency, so it is one plain group selected by its own crate.
    Step(
        "sim.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-sim"]),
            cargo_test(["-p", "ck-sim", "--doc"]),
        ],
        description="The backend-neutral simulation core: the Julian calendar, the tick scheduler, command timing and the "
        "real-time clock under a fake time (no GPU or window).",
        paths=("crates/sim/", "assets/game/weather.toml", "assets/game/travel.toml"),
    ),
    # CK-225: the starting economy is backend-neutral and owns only its crate's unit and doc tests.
    Step(
        "economy.core",
        FAST,
        lambda: economy_core_commands(ROOT),
        description="The backend-neutral economy data, starting-state and projection primitives (no map, GPU or window).",
        category="full",
        paths=_economy_core_paths(ECONOMY_CRATE_DIRS),
    ),
    # CK-90: the 2D renderer's core (images, the scene bridge and the `Renderer` over a fake backend). It has no
    # GPU feature and opens no window, so every test target of the crate is one plain group, selected by the
    # crate and by what it builds on (the window crate's `Presenter` and the log crate).
    Step(
        "render2d.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-render-2d", "--lib"]),
            # CK-130: the scale acceptance's pure layer (the frozen scene's geometry, the identity code and the fixtures' bytes).
            cargo_test(["-p", "ck-render-2d", "--test", "scale_pure"]),
            # Cargo refuses `--doc` beside other target selectors.
            cargo_test(["-p", "ck-render-2d", "--doc"]),
        ],
        analyze=True,
        description="Every Rust test of ck-render-2d that needs no window: points to pixels, the scene bridge, "
        "the renderer over a fake backend, the clear-only backend, the re-exports from ck-resources, the Metal "
        "backend's sink conversion, the Vulkan sink side's scene conversion and refusal, and the scale "
        "acceptance's pure geometry and fixtures (no GPU work, no window; the Metal window cases are the "
        "`metal.window-*` groups).",
        paths=("crates/render-2d/",),
    ),
    # CK-105: the resource component (`docs/scene-design.md` §3): PNG decoding under budgets, the assets rule. It is
    # CPU-only with no dependency on a `ck-*` crate, so it is its own plain group, selected by the crate alone (and
    # the toolchain); `render2d.core` lists the crate too, because it builds on it.
    Step(
        "resources.core",
        FAST,
        lambda: [
            cargo_test(
                ["-p", "ck-resources", "--lib", "--test", "decoder", "--test", "allocation"]
            ),
            # Cargo refuses `--doc` beside other target selectors.
            cargo_test(["-p", "ck-resources", "--doc"]),
        ],
        analyze=True,
        description="Every Rust test of ck-resources: PNG decoding and its budgets, the decoder's allocation "
        "envelope and the assets rule (no GPU, no window).",
        paths=("crates/resources/",),
    ),
    # CK-78: the GLFW window backend. Its window tests avoid desktop focus except for the explicit focus cases, so they are their own
    # group, selected only by this crate's paths (never by `crates/window/` or another backend's paths).
    Step(
        "glfw.core",
        FAST,
        lambda: [
            cargo_test(["-p", "ck-window-glfw", "--lib"]),
            cargo_test(["-p", "ck-window-glfw", "--doc"]),
        ],
        analyze=True,
        description="The GLFW backend's tests that open no window: the pending-state logic and the docs.",
        paths=("crates/window-glfw/",),
    ),
    Step(
        "glfw.window",
        (),
        lambda: [cargo_test(["-p", "ck-window-glfw", "--test", "window_glfw"])],
        analyze=True,
        category="optional",
        needs="window",
        description="The GLFW backend's window tests: real windows through GLFW and the Vulkan loader with keyboard and mouse input ignored. Optional (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so this group runs only when named.",
        paths=("crates/window-glfw/",),
    ),
    Step(
        "glfw.window-focus",
        (),
        lambda: [cargo_test(["-p", "ck-window-glfw", "--test", "window_glfw"])],
        env=(("CK_WINDOW_GLFW_FOCUS", "1"),),
        needs="window",
        category="optional",
        description="The GLFW focus cases that take desktop focus; run only when the owner schedules them.",
        paths=("crates/window-glfw/",),
    ),
    # CK-79: the Vulkan presenter. Two groups, each selected only by this crate's own paths: the one without
    # a window needs the GPU (the ledger's logic, the instance, the loader and the off-screen readback); the
    # one with real GLFW windows avoids desktop focus except in explicitly named focus cases. Neither selects `native.window` or `metal.gpu`,
    # and `crates/window-glfw/` selects neither of them.
    # CK-84: the Vulkan presenter's static guard, as `metal.isolation` is the Metal one.
    Step(
        "vulkan.isolation",
        FAST,
        lambda: [cargo_test(["-p", "ck-gpu-vulkan", "--test", "hook_isolation"])],
        analyze=True,
        description="The Vulkan presenter's hook isolation: no test-only name of the library in codekarl's "
        "sources, the library's dependency boundary and its source rules (reads files only).",
        paths=("crates/gpu-vulkan/",),
    ),
    Step(
        "vulkan.gpu",
        (),
        lambda: [
            cargo_test(["-p", "ck-gpu-vulkan", "--lib"]),
            cargo_test(["-p", "ck-gpu-vulkan", "--doc"]),
            cargo_test(["-p", "ck-gpu-vulkan", "--test", "gpu"]),
        ],
        analyze=True,
        category="optional",
        needs="gpu",
        description="The Vulkan presenter's tests that open no window: the ledger's logic, the loader, the "
        "instance, the off-screen readback under validation and the loader's lifetime (the hook isolation "
        "is `vulkan.isolation`). Optional (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so this group runs only when named.",
        paths=("crates/gpu-vulkan/",),
    ),
    Step(
        "vulkan.window",
        (),
        lambda: [cargo_test(["-p", "ck-gpu-vulkan", "--test", "window"])],
        analyze=True,
        category="optional",
        needs="window",
        description="The Vulkan presenter's window tests: real GLFW windows, real presents under validation "
        "and every ledger transition, without taking desktop focus. Optional (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so this group runs only when named.",
        paths=("crates/gpu-vulkan/",),
    ),
    # CK-80: the application's `glfw-vulkan` path end to end. Its binary tests open real GLFW windows without
    # taking desktop focus except in explicitly named focus cases, so they are their own group. The native
    # reverse-override case (`--backend native-metal` over a `glfw-vulkan` configuration) opens the native
    # backend and lives in `windowed.rs`, so `native.window` runs it and this group never does.
    # CK-159 (M5.5-4, part A): the resource path on a real Vulkan window, `ck-render-2d`'s counterpart of its Metal window test
    # (CK-117): a supervisor and a worker over `ck-window-glfw`'s window with the surface's own pixels captured. It opens
    # windows, so it needs the window slot. `render2d.core`'s commands do not run this target.
    Step(
        "render2d.vulkan-window",
        (),
        lambda: [
            cargo_test(
                [
                    "-p",
                    "ck-render-2d",
                    "--test",
                    "vulkan_window",
                    # CK-210: scene groups read back off screen through the scene presenter under validation (the GPU, no window).
                    "--test",
                    "vulkan_group_readback",
                ]
            )
        ],
        analyze=True,
        category="optional",
        needs="window",
        description="`ck-render-2d`'s Vulkan window test, and its off-screen group readback: the real resource path (service, resident driver, ledger, scene "
        "presenter) on a GLFW window under validation, with the surface's pixels captured, and the keyboard filter's isolation "
        "(real windows without taking the desktop's focus). Optional (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so this group runs only when named.",
        paths=("crates/render-2d/",),
    ),
    Step(
        "vulkan.app",
        (),
        lambda: [cargo_test(["-p", "codekarl", "--test", "vulkan_app"])],
        analyze=True,
        category="optional",
        needs="window",
        description="The application's glfw-vulkan path with a real GLFW window and Vulkan under validation, run in "
        "process behind the keyboard filter: close, signal, the backend override, the shipped demonstration "
        "configurations, the common demonstration, the texture lifecycle and the minimised window. Optional (owner decision 2026-11-09): Vulkan is compile-only until a Linux GPU machine is in the test loop, so this group runs only when named.",
        paths=VULKAN_APP_FILES,
    ),
    *(unittest_step(group, modules) for group, modules in UNITTEST_GROUPS),
    # S7: strict mypy over `tools` and `tests` (pyproject.toml); no module is exempt.
    # A failure shows mypy's output.
    Step(
        "mypy",
        FAST,
        lambda: [[hub_tool("mypy")]],
        description="Strict mypy over the tools and tests.",
        category="floor",
    ),
    # RC-1: the Codekarl chat suite runs against the shared chat code (a record only in a batch).
    Step(
        "chat-ci",
        FAST,
        lambda: [[sys.executable, "tools/chat/install.py", "ci"]],
        description="The Codekarl chat suite against the shared chat code.",
        paths=(
            "tools/chat/",
            "tools/ck-chat",
            "skills/ck-chat/",
            "stubs/",
            "tests/chatfix.py",
            "tests/test_chat.py",
            "tests/test_chat_ci.py",
            "tests/test_chat_records.py",
            "tests/test_chatfix.py",
        ),
    ),
]


def build_steps(root: Path = ROOT) -> list[Step]:
    """Construct the check catalog for `root`, discovering `crates/economy*` crates from disk."""
    econ_dirs = economy_crate_dirs(root)
    app_paths = app_paths_for(root)
    catalog_paths = (*PYTHON_PATHS, *rust_source_dirs_for(root))
    year_paths = ("apps/codekarl/src/game/setup.rs", "apps/codekarl/src/game/setup/", *econ_dirs)
    econ_paths = _economy_core_paths(econ_dirs)
    built: list[Step] = []
    for step in _BASE_STEPS:
        if step.name in ("rust.app", "rust.app-default"):
            built.append(replace(step, paths=app_paths))
        elif step.name == "methods.year":
            built.append(replace(step, paths=year_paths))
        elif step.name == "economy.core":

            def _economy_commands() -> list[list[str]]:
                return economy_core_commands(root)

            built.append(
                replace(
                    step,
                    commands=_economy_commands,
                    paths=econ_paths,
                )
            )
        elif step.name == "unittest-catalog":
            built.append(replace(step, paths=catalog_paths))
        else:
            built.append(step)
    return built


STEPS = build_steps(ROOT)


def select(level: str, steps: Sequence[Step] | None = None) -> list[str]:
    """The names of the steps a level runs, in order. A planned level runs the steps it is given."""
    return [
        step.name
        for step in (STEPS if steps is None else steps)
        if level == "planned" or level in step.levels
    ]


# ---------------------------------------------------------------------------------------------------
# The catalog's rules and the planner (modelled on the owner's moskophoros validation)
# ---------------------------------------------------------------------------------------------------

GROUP_ID = re.compile(r"[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*)*")


def pattern_problem(pattern: object) -> str | None:
    """Why `pattern` is not a valid path pattern, or None. A pattern ending in `/` names a directory and
    claims everything beneath it; any other names exactly one file. There are no wildcards."""
    if not isinstance(pattern, str) or not pattern:
        return "must be a non-empty string"
    if pattern != pattern.strip():
        return "has leading or trailing whitespace"
    if pattern.startswith("/"):
        return "must be relative to the repository root"
    if any(character in pattern for character in "\\*?["):
        return "must not contain a backslash or a wildcard (* ? [)"
    if any(segment in ("", ".", "..") for segment in pattern.removesuffix("/").split("/")):
        return "has an empty, `.` or `..` segment"
    return None


def claims(pattern: str, path: str) -> bool:
    """Whether `pattern` claims the repository-relative `path` (case-sensitive, `/` separators)."""
    return path.startswith(pattern) if pattern.endswith("/") else path == pattern


def is_directory_entry(entry: str) -> bool:
    """A changed-path entry that names a directory (an untracked one), not a file: it ends in `/`."""
    return entry.endswith("/")


def touches(pattern: str, entry: str) -> bool:
    """Whether a changed-path entry touches `pattern`'s paths. A file entry is claimed by the pattern. A
    directory entry (a new, untracked directory whose files are not listed) touches a pattern that lies
    inside it (`crates/` touches `crates/gpu-metal/`) and one that contains it (`crates/gpu-vulkan/`
    touches `crates/`), so a group is never missed because its files were not enumerated."""
    if not is_directory_entry(entry):
        return claims(pattern, entry)
    return pattern.startswith(entry) or (pattern.endswith("/") and entry.startswith(pattern))


ECONOMY_ANCHOR_PATTERNS = frozenset(
    (
        "apps/codekarl/",
        "apps/codekarl/src/game/setup.rs",
        "crates/characters/",
        "assets/game/economy.toml",
    )
)


def is_economy_crate_entry(entry: str) -> bool:
    """Whether `entry` names or lies beneath `crates/economy/` or `crates/economy-<suffix>/`."""
    if not entry.startswith("crates/"):
        return False
    crate, slash, _ = entry.removeprefix("crates/").partition("/")
    if not slash:
        return False
    return crate == "economy" or (crate.startswith("economy-") and len(crate) > len("economy-"))


def claims_economy_crates(patterns: Iterable[str]) -> bool:
    """Whether a pattern set owns `crates/economy*` crates (even when absent from disk)."""
    return any(
        pattern in ECONOMY_ANCHOR_PATTERNS or is_economy_crate_entry(pattern)
        for pattern in patterns
    )


def is_claimed(steps: Sequence[Step], entry: str) -> bool:
    """Whether some group claims the entry. A directory entry is claimed only when it lies wholly inside
    one group's directory pattern; otherwise it may hold files no group has agreed to cover."""
    patterns = [pattern for step in steps for pattern in step.paths]
    if is_economy_crate_entry(entry) and claims_economy_crates(patterns):
        return True
    if not is_directory_entry(entry):
        return any(claims(pattern, entry) for pattern in patterns)
    return any(pattern.endswith("/") and entry.startswith(pattern) for pattern in patterns)


def catalog_problems(steps: Sequence[Step]) -> list[str]:
    """What is wrong with a catalog, one message per problem: an invalid or repeated id, an unknown
    category or need, a missing description, an affected group without paths, an invalid pattern."""
    problems: list[str] = []
    seen: set[str] = set()
    for step in steps:
        name = step.name
        if not GROUP_ID.fullmatch(name):
            problems.append(
                f"group {name!r}: the id must be lower-case words (letters, digits, -, .)"
            )
        if name in seen:
            problems.append(f"group {name}: the id is used twice")
        seen.add(name)
        if not step.description.strip():
            problems.append(f"group {name}: it has no description")
        if step.category not in CATEGORIES:
            problems.append(f"group {name}: category {step.category!r} is not one of {CATEGORIES}")
        if step.needs not in NEEDS:
            problems.append(f"group {name}: needs {step.needs!r} is not one of {NEEDS}")
        if step.category == "affected" and not step.paths:
            problems.append(f"group {name}: an affected group needs path patterns")
        problems += [
            f"group {name}: pattern {pattern!r} {why}"
            for pattern in step.paths
            if (why := pattern_problem(pattern))
        ]
    return problems


def verify_catalog(steps: Sequence[Step] | None = None) -> None:
    """Fail, naming every problem, unless the catalog is valid."""
    problems = catalog_problems(STEPS if steps is None else steps)
    if steps is None:
        problems += row_problems([step.name for step in STEPS])
    if problems:
        raise RuntimeError("the check catalog is invalid: " + "; ".join(problems))


@dataclass(frozen=True)
class Choice:
    """One group of a plan: whether it runs, and why."""

    step: Step
    selected: bool
    why: str


@dataclass(frozen=True)
class Plan:
    """The groups a planned check runs and, for every group, the reason."""

    choices: tuple[Choice, ...]

    def steps(self) -> list[Step]:
        return [choice.step for choice in self.choices if choice.selected]

    def lines(self) -> list[str]:
        return [
            f"check: plan: {'run ' if choice.selected else 'skip'} {choice.step.name} "
            f"[{choice.step.category}]: {choice.why}"
            for choice in self.choices
        ]

    def evidence(
        self, changed: Sequence[str] | None, failure: str | None = None
    ) -> dict[str, object]:
        return {
            "changed_paths": None if changed is None else list(changed),
            "failure": failure,
            "selection": [
                {"name": choice.step.name, "selected": choice.selected, "why": choice.why}
                for choice in self.choices
            ],
        }


def abbreviate(items: Sequence[str], limit: int) -> str:
    """The first `limit` items, comma-separated, and how many more there were."""
    more = len(items) - limit
    return ", ".join(items[:limit]) + (f" and {more} more" if more > 0 else "")


def matched(step: Step, changed: Sequence[str]) -> tuple[bool, str]:
    """Whether a changed path matches one of the group's patterns, and the reason either way."""
    hits = [(path, pattern) for path in changed for pattern in step.paths if touches(pattern, path)]
    if not hits and claims_economy_crates(step.paths):
        economy_hits = [path for path in changed if is_economy_crate_entry(path)]
        if economy_hits:
            hits = [(path, "crates/economy*/") for path in economy_hits]
    if not hits:
        return False, "no changed path matches its patterns"
    path, pattern = hits[0]
    more = f" (and {len(hits) - 1} more)" if len(hits) > 1 else ""
    return True, f"changed path {path} matches {pattern}{more}"


def choose(
    step: Step, changed: Sequence[str] | None, requested: Sequence[str], wide: str
) -> Choice:
    """Whether one group runs in a plan, and why (`wide` is the fail-wide reason, empty when none)."""
    if step.category == "floor":
        selected, why = True, "floor: always runs"
    elif step.name in requested:
        selected, why = True, "requested by name"
    elif step.category == "optional":
        selected, why = False, "optional: runs only when requested by name"
    elif step.category == "full":
        selected, why = False, "full only: not selected by path (runs in full or with --group)"
    elif wide:
        selected, why = True, wide
    elif changed is None:
        selected, why = False, "no change set was asked for (--changed) and it was not requested"
    else:
        selected, why = matched(step, changed)
    return Choice(step, selected, why)


def plan(
    steps: Sequence[Step],
    changed: Sequence[str] | None,
    requested: Sequence[str] = (),
    failure: str | None = None,
) -> Plan:
    """Choose the groups of a planned check. Floor groups always run, optional ones only when named,
    affected ones when named or when a changed path matches. `changed` is None when no change set was
    asked for (only the named groups run); `failure` is why asking failed. A changed path that no group
    claims, and a failure to compute the change set, select every affected group (fail wide). An entry
    ending in `/` is an untracked directory whose files are not listed (see `touches` and `is_claimed`)."""
    names = [step.name for step in steps]
    unknown = [name for name in requested if name not in names]
    if unknown:
        raise ValueError(f"unknown group {', '.join(unknown)}; the groups are {', '.join(names)}")
    wide = ""
    if failure is not None:
        wide = f"fail wide: the change set could not be computed ({failure})"
    elif changed is not None:
        unclaimed = [path for path in changed if not is_claimed(steps, path)]
        if unclaimed:
            shown = abbreviate(unclaimed, 3)
            wide = f"fail wide: {shown} is claimed by no group"
    choices = [choose(step, changed, requested, wide) for step in steps]
    selected = {choice.step.name for choice in choices if choice.selected}
    if "app.native-window" in selected:
        choices = [
            Choice(choice.step, False, "covered by app.native-window")
            if choice.step.name == "app.ui-witness"
            else choice
            for choice in choices
        ]
    return Plan(tuple(choices))


class ChangeSetError(RuntimeError):
    """The copy could not be compared with its accepted base."""


def changed_paths(root: Path, hub: Path) -> list[str]:
    """The paths where the copy differs from the accepted base (the hub's accepted pointer), sorted: edits,
    additions, deletions, mode changes and, for a move, both its old and its new path. It covers recorded
    patches the pointer does not hold yet and unrecorded changes alike, because it compares the files. An
    untracked directory (a new crate before `pijul add`) is reported as the directory itself, with a
    trailing `/`: it is neither walked nor matched against ignore rules, so no unreadable folder and no
    rule Pijul reads differently can hide a file (the planner treats such an entry conservatively; see
    `plan`). Anything that stops the comparison raises ChangeSetError: an unreadable pointer, a failed
    `pijul`, a symbolic link. It is never read as 'nothing changed'. (A copy older than the accepted base
    also shows the paths accepted since; it widens the plan, never narrows it.)"""
    try:
        base = {
            name: (entry["sha256"], entry["executable"])
            for name, entry in read_pointer(hub)["fingerprint"]["files"].items()
        }
        status = json.loads(capture(["pijul", "status", "--output-format", "json"], cwd=root))
        names = set(capture(["pijul", "list"], cwd=root).splitlines())
        names |= {str(change["path"]) for change in status["changes"]}
        directories: list[str] = []
        for untracked in (str(name) for name in status["untracked"]):
            path = root / untracked
            if path.is_symlink():
                raise ChangeSetError(f"{untracked} is a symbolic link")
            if path.is_dir():
                # Not walked, and no ignore rule is evaluated: the directory itself is the change.
                directories.append(untracked.rstrip("/") + "/")
            else:
                names.add(untracked)
        current: dict[str, tuple[str, bool]] = {}
        for name in sorted(names):
            path = root / name
            if path.is_symlink():
                raise ChangeSetError(f"{name} is a symbolic link")
            if path.is_file():
                current[name] = (
                    hashlib.sha256(path.read_bytes()).hexdigest(),
                    bool(path.stat().st_mode & 0o111),
                )
    except ChangeSetError:
        raise
    except (
        OSError,
        KeyError,
        TypeError,
        ValueError,
        RuntimeError,
        subprocess.CalledProcessError,
    ) as error:
        raise ChangeSetError(f"{type(error).__name__}: {error}") from error
    return sorted(
        [name for name in base.keys() | current.keys() if base.get(name) != current.get(name)]
        + directories
    )


def planned(root: Path, hub: Path, changed: bool, requested: Sequence[str]) -> Plan:
    """The plan of a planned check, printed. The tests directory and the catalog are verified first."""
    verify_catalog()
    verify_groups(root / "tests")
    paths: list[str] | None = None
    failure: str | None = None
    if changed:
        try:
            paths = changed_paths(root, hub)
        except ChangeSetError as error:
            failure = str(error)
    chosen = plan(STEPS, paths, requested, failure)
    if paths is not None:
        shown = abbreviate(paths, 10)
        print(f"check: change set: {len(paths)} path(s){': ' + shown if paths else ''}", flush=True)
    print(
        "check: plan-data: "
        + json.dumps(chosen.evidence(paths, failure), sort_keys=True, separators=(",", ":")),
        flush=True,
    )
    for line in chosen.lines():
        print(line, flush=True)
    return chosen


@contextlib.contextmanager
def watchdog(enabled: bool, seconds: float | None = None) -> Iterator[None]:
    """Raise StepTimeout in the main thread when the current step outlives `seconds` (WATCHDOG for a routine step)."""
    if not enabled:
        yield
        return
    seconds = WATCHDOG if seconds is None else seconds

    def fire(signum: int, frame: FrameType | None) -> None:
        if _own.owned or _own.causes:
            record_cause(_own, "expired")  # the first cause decides the exit status; see run()
            return
        _own.causes.append("expired")  # no child to end, but later signals now only append
        state = _state
        started = state.step_started if state and state.step_started is not None else None
        elapsed = time.monotonic() - started if started is not None else 0.0
        raise StepTimeout(state.step if state else None, elapsed, seconds)

    previous = signal.signal(signal.SIGALRM, fire)
    signal.setitimer(signal.ITIMER_REAL, seconds)
    try:
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        if not _own.causes:  # with a cause recorded the record-only handler stays installed
            signal.signal(signal.SIGALRM, previous)


@contextlib.contextmanager
def step_folder() -> Iterator[None]:
    """Give one step its own temp folder, for its commands and its in-process action (CK-654).

    Signals are only recorded while the folder is made or removed, as while a child is owned; the
    recorded cause then ends the run in `checks` or `execute`."""
    # Imported only here: an accepted controller loads this file beside a `gate` that may not have it.
    from gate import scratch  # noqa: PLC0415  # see above

    variable, cached = os.environ.get("TMPDIR"), tempfile.tempdir
    folder = None
    _own.owned = True
    try:
        folder = scratch.make()
        os.environ["TMPDIR"] = tempfile.tempdir = str(folder.path)
        _own.owned = False
        if _own.causes:
            decide(_own, None)
        yield
    finally:
        _own.owned = True
        tempfile.tempdir = cached
        if variable is None:
            os.environ.pop("TMPDIR", None)
        else:
            os.environ["TMPDIR"] = variable
        if folder is not None:
            scratch.finish(folder, ended=not (_own.unended or lease.unended()))
        _own.owned = False


# The Python groups of a batch's combined check run three at a time (CK-842): these rows at once, each from left to right. By the times of
# batch 37 a row takes about five minutes. The build of the analyzer's fixtures waits for the groups that build with Cargo.
UNITTEST_ROWS = (
    ("check", "lints", "network"),
    ("batch", "lease"),
    ("map", "catalog", "waters", "bootstrap"),
)
CARGO_TEST_STEPS = ("unittest-check", "unittest-lints")
ANALYZER_TESTS = "test_check_tools.py"


def row_problems(names: Sequence[str]) -> list[str]:
    """What is wrong with the rows for a catalog of these group names: each of its Python groups must be in them exactly once."""
    rows = sorted(f"unittest-{group}" for row in UNITTEST_ROWS for group in row)
    groups = sorted(name for name in names if name.startswith("unittest-"))
    if rows == groups:
        return []
    return [f"UNITTEST_ROWS names {', '.join(rows)}; the Python groups are {', '.join(groups)}"]


def python_block(level: str, steps: Sequence[Step]) -> list[Step]:
    """The steps that run side by side: the Python groups of a batch's combined check, next to each other in the recipe.

    None in a manual run or on an older Python, and none unless the tests find the signing agent of this run (`environment.signing`): each of them would then set up
    the key itself, under a lock that does not wait."""
    agent = os.environ.get("CK_SIGNING_ACTIVE")
    if (
        _state is None
        or not _state.batch
        or level not in ("full", "planned")
        or agent != str(Path.home() / "work/codekarl")
        or not hasattr(os, "waitid")  # macOS has it from Python 3.13 on; see `exit_code`
    ):
        return []
    names = {f"unittest-{group}" for row in UNITTEST_ROWS for group in row}
    selected = [step for step in steps if level == "planned" or level in step.levels]
    rest = itertools.dropwhile(lambda step: step.name not in names, selected)
    return list(itertools.takewhile(lambda step: step.name in names and not step.action, rest))


def exit_code(pid: int) -> int | None:
    """The exit code of a child, or None while it runs. The child is not reaped, so its number stays its own."""
    waitid = getattr(os, "waitid", None)
    if waitid is None:
        raise RuntimeError("this Python cannot look at a child without reaping it")
    seen = waitid(os.P_PID, pid, os.WEXITED | os.WNOWAIT | os.WNOHANG)
    if seen is None:
        return None
    return int(seen.si_status) if seen.si_code == os.CLD_EXITED else -int(seen.si_status)


@dataclass(eq=False)
class PythonGroup:
    """One Python group that has been started: its commands run one after another in its own temp folder."""

    step: Step
    started: float
    folder: Container | None = None
    commands: list[list[str]] | None = None  # those still to start
    process: subprocess.Popen[bytes] | None = None
    exited: bool = False  # whether `look` has seen this process exit with 0
    # Each command that was started, with its output and its errors.
    said: list[tuple[list[str], IO[bytes], IO[bytes]]] = field(default_factory=list)
    unended: bool = False  # whether a process group of it is not confirmed as ended
    took: float | None = None  # the seconds of a group that passed


class PythonGroups:
    """Runs the Python groups of a batch side by side, with the rules of `run`, `watchdog` and `step_folder`.

    This process owns every group it starts. Signals and the alarm record their cause and kill every group (`record_cause`). The first failure
    or cause starts nothing more, lets no other step pass, and ends every process group before the run goes on to its own end.

    A process group is signalled only while its leader is in `_own.beside`, and its number is ours for all that time, because the leader is
    reaped last. `spawn` puts it there. `look` sees that the leader has exited without reaping it. `end` ends what is left and, once nothing in
    the group lives, takes the leader out and reaps it. A group that cannot be ended stays there, not reaped."""

    def __init__(self, state: State, steps: Sequence[Step], results: list[tuple[str, str]]) -> None:
        self.state, self.steps, self.results = state, steps, results
        self.groups: dict[str, PythonGroup] = {}
        self.failed: str | None = None  # the step that was being looked at when an error was raised

    def run(self) -> None:
        began, cleaned = time.monotonic(), None
        print(
            "check: the Python groups run side by side; what they say follows when all have ended",
            flush=True,
        )
        _own.owned = True
        previous = signal.signal(signal.SIGALRM, self.expire)
        try:
            try:
                self.work()
                self.failed = None
            except Exception:
                _own.causes.append("failed")  # what comes later no longer changes the result
                raise
            finally:
                cleaned = self.stop()
        finally:
            if (
                not _own.causes
            ):  # with a cause recorded the record-only handler stays, as in `watchdog`
                signal.signal(signal.SIGALRM, previous)
            try:
                self.report()
            finally:
                _own.owned = False
                if _own.causes:
                    decide(_own, cleaned)  # as in `run`: the first cause replaces what is in flight
        print(
            f"check: the Python groups took {time.monotonic() - began:.1f} s together", flush=True
        )

    def work(self) -> None:
        named = {step.name: step for step in self.steps}
        rows = [
            [named[name] for group in row if (name := f"unittest-{group}") in named]
            for row in UNITTEST_ROWS
        ]
        while any(rows):
            for row in filter(None, rows):
                self.look()
                if _own.causes:
                    return
                self.failed = row[0].name
                group = self.groups.get(row[0].name) or self.begin(row[0])
                self.advance(group)
                if _own.causes:
                    return
                if group.took is not None:
                    row.pop(0)
            time.sleep(POLL)

    def late(self, now: float) -> list[PythonGroup]:
        """The running steps whose time is over at `now`, the one that should have ended first in front."""
        running = [group for group in self.groups.values() if group.took is None]
        ends = [(group.started + step_watchdog(group.step.name), group) for group in running]
        return [group for end, group in sorted(ends, key=lambda row: row[0]) if end <= now]

    def arm(self) -> None:
        """Set the alarm for the first time limit of a running step."""
        running = [group for group in self.groups.values() if group.took is None]
        ends = [group.started + step_watchdog(group.step.name) for group in running]
        left = max(min(ends) - time.monotonic(), 0.001) if ends else 0  # 0 stops the alarm
        signal.setitimer(signal.ITIMER_REAL, left)

    def expire(self, signum: int, frame: FrameType | None) -> None:
        """SIGALRM. The time limits say whose time is over, and not the alarm: it may come from a step that has passed meanwhile."""
        late = self.late(time.monotonic())
        if late and not _own.causes:
            # Written only here, for `decide` and `report`.
            self.state.step, self.state.step_started = late[0].step.name, late[0].started
        if late or _own.causes:
            record_cause(_own, "expired")
        else:
            self.arm()

    def begin(self, step: Step) -> PythonGroup:
        # Imported only here, as in `step_folder`.
        from gate import scratch  # noqa: PLC0415  # see above

        group = self.groups[step.name] = PythonGroup(step, time.monotonic())
        self.arm()
        group.folder = scratch.make()
        group.commands = step.commands()
        return group

    def look(self) -> None:
        """Look at every running command, and raise if one has failed. This comes right before anything starts or passes."""
        for name, group in self.groups.items():
            if group.process is None or group.exited:
                continue
            code = exit_code(group.process.pid)
            if code:
                self.failed = name
                raise subprocess.CalledProcessError(code, group.said[-1][0])
            group.exited = code == 0

    def advance(self, group: PythonGroup) -> None:
        """Take a step as far as it goes now: end a command that has passed, then start the next one or finish the step."""
        if group.process is not None:
            if not group.exited:  # as `look` has just found it
                return
            number = group.process.pid
            if not self.end(group):
                raise RuntimeError(f"could not end the step's process group {number}; see above")
        if not group.commands:
            self.clear(group)
        self.look()  # again: the end of a command can take a while
        if _own.causes:
            return
        if not group.commands:
            group.took = time.monotonic() - group.started
            self.arm()
        elif not self.must_wait(group.commands[0]):
            self.spawn(group, group.commands.pop(0))

    def must_wait(self, arguments: Sequence[str]) -> bool:
        """The analyzer's fixtures are not built while a selected group that builds with Cargo has not passed."""
        return arguments[-1] == ANALYZER_TESTS and any(
            step.name in CARGO_TEST_STEPS
            and (step.name not in self.groups or self.groups[step.name].took is None)
            for step in self.steps
        )

    def spawn(self, group: PythonGroup, arguments: list[str]) -> None:
        # The output goes to files: nobody reads a pipe while the command runs.
        output, errors = tempfile.TemporaryFile(), tempfile.TemporaryFile()  # noqa: SIM115  # closed in `report`
        group.said.append((arguments, output, errors))
        group.process = subprocess.Popen(
            arguments,
            cwd=self.state.root,
            env={
                **self.state.environment(group.step),
                "TMPDIR": str(group.folder and group.folder.path),
            },
            pass_fds=tuple(dict.fromkeys([*self.state.descriptors, *lease.descriptors()])),
            process_group=0,
            stdout=output,
            stderr=errors,
        )
        group.unended = True
        _own.beside.append(group.process)
        _own.unended.add(group.process.pid)

    def end(self, group: PythonGroup) -> bool:
        """End the process group of a step's command, then reap its leader. True only if both are done.

        `end_group` reaps first. Here every look at the group and every signal comes before that (see the class)."""
        process = group.process
        if process is None:
            return True
        for sig, patience in ((signal.SIGTERM, GRACE), (signal.SIGKILL, KILL_PATIENCE)):
            if not live_members(process.pid):
                break
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(process.pid, sig)
            deadline = time.monotonic() + patience
            while live_members(process.pid) and time.monotonic() < deadline:
                time.sleep(POLL)
        if remaining := live_members(process.pid):
            print(f"check: step processes still running: {remaining}", file=sys.stderr)
            return False
        _own.beside.remove(process)  # nothing signals this number from here on
        process.wait()  # at once: the leader has exited
        group.process, group.exited, group.unended = None, False, False
        _own.unended.discard(process.pid)
        return True

    def clear(self, group: PythonGroup) -> None:
        """Remove a step's temp folder, unless a process of that step may still use it."""
        from gate import scratch  # noqa: PLC0415  # as in `step_folder`

        folder, group.folder = group.folder, None
        if folder is not None:
            scratch.finish(folder, ended=not (group.unended or lease.unended()))

    def stop(self) -> bool | None:
        """End what still runs and clear up. True if every process group is confirmed as ended, None if there was none."""
        signal.setitimer(signal.ITIMER_REAL, 0)
        ask = signal.SIGTERM if _own.causes[:1] == ["failed"] else signal.SIGKILL
        alive = [group for group in self.groups.values() if group.process is not None]
        for process in _own.beside:  # all at once first, so that they end side by side too
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(process.pid, ask)
        cleaned = True
        for group in alive:
            try:
                cleaned = self.end(group) and cleaned
            except (OSError, RuntimeError) as error:  # the others must still be ended
                print(f"check: could not end {group.step.name}: {error}", file=sys.stderr)
                cleaned = False
        for group in self.groups.values():
            self.clear(group)
        return cleaned if alive else None

    def report(self) -> None:
        """Print what each command said, in the order of the recipe, and record how each step ended."""
        expired = _own.causes[0] == "expired" if _own.causes else False
        blamed = self.state.step if expired else self.failed
        for step in self.steps:
            group = self.groups.get(step.name)
            if group is None:
                continue
            for arguments, output, errors in group.said:
                print("+ " + " ".join(arguments), flush=True)
                for held, stream in ((output, sys.stdout), (errors, sys.stderr)):
                    with held:
                        held.seek(0)
                        shutil.copyfileobj(held, stream.buffer)
                    stream.flush()
            if group.took is not None and step.name != blamed:
                self.results.append((step.name, "ok"))
                print(f"check: step {step.name} took {group.took:.1f} s", flush=True)
            elif step.name != blamed:
                self.results.append((step.name, "cancelled"))
        if blamed is not None:
            self.results.append((blamed, "TIMEOUT" if expired else "FAILED"))


def checks(  # noqa: PLR0912  # linear workflow, kept whole
    hub: Path,
    level: str | bool,
    results: list[tuple[str, str]] | None = None,
    steps: Sequence[Step] | None = None,
) -> None:
    """Run the level's steps once each, in order. `level` may also be the legacy quick flag."""
    level = "quick" if level is True else "full" if level is False else level
    guard_groups(level, steps)  # before any step runs
    block = python_block(level, steps or STEPS)
    for step in steps or STEPS:
        if level != "planned" and level not in step.levels:
            continue
        if _own.causes:
            decide(_own, None)  # a recorded cause ends the run: no later step starts
        if step in block:
            if step is block[0] and _state is not None:
                PythonGroups(_state, block, [] if results is None else results).run()
            continue
        started = time.monotonic()
        timed = level in ("fast", "full", "planned") and _state is not None
        if _state is not None:
            _state.step, _state.step_started = step.name, started
        try:
            # Fast and full runs put every part of each step (its commands and its in-process
            # actions) under the watchdog; quick runs do not.
            with step_folder(), watchdog(timed, step_watchdog(step.name)):
                if step.action is not None:
                    step.action()
                for arguments in step.commands():
                    run(arguments, step=step)
        except StepTimeout:
            if results is not None:
                results.append((step.name, "TIMEOUT"))
            raise
        except BaseException:
            if results is not None:
                results.append((step.name, "FAILED"))
            raise
        if results is not None:
            results.append((step.name, "ok"))
        print(f"check: step {step.name} took {time.monotonic() - started:.1f} s", flush=True)
    if _own.causes:
        decide(_own, None)  # a cause recorded in the last step's hand-off is not a PASS


def acquire_slot(base: Path) -> tuple[int, int]:
    """Take the lowest `<n>.lock` under `base` without waiting; the lock is private to the copy.

    The descriptor is inheritable: every step's child keeps the slot until it exits."""
    base.mkdir(parents=True, exist_ok=True)
    for number in range(SLOT_LIMIT):
        descriptor = os.open(base / f"{number}.lock", os.O_RDWR | os.O_CREAT, 0o644)
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            os.close(descriptor)
            continue
        os.set_inheritable(descriptor, True)
        return number, descriptor
    raise RuntimeError(f"No free build slot under {base}")


def summary(
    level: str, results: Sequence[tuple[str, str]], planned: Sequence[str], ok: bool
) -> str:
    done = dict(results)
    parts = [f"{name} {done.get(name, 'not run')}" for name in planned]
    return f"check {level}: {', '.join(parts)} => {'PASS' if ok else 'FAIL'}"


def failed_doctor(results: Sequence[tuple[str, str]]) -> str | None:
    """The doctor step whose failure ended the run, if one did (a run stops at its first failure)."""
    name, outcome = results[-1] if results else ("", "")
    return name if outcome == "FAILED" and name in DOCTOR_STEPS else None


def execute(root: Path, hub: Path, level: str, steps: Sequence[Step] | None = None) -> int:  # noqa: PLR0912,PLR0915  # linear workflow, kept whole
    """Run one level on `root`; returns the exit code. Batch iff a valid CK_CI_LOCK_FD is inherited."""
    global _state  # noqa: PLW0603  # the run's State, read by run() and reset when the run ends
    planned = select(level, steps)
    # What the run actually uses, for the batch gate to read back from the log (CK-38): the recipe
    # level, the per-step watchdog and the steps that will run.
    print(f"check: recipe {level}; watchdog {WATCHDOG:g} s; steps {','.join(planned)}", flush=True)
    batch = False
    if "CK_CI_LOCK_FD" in os.environ:
        if ci_descriptor(hub) is None:
            print(
                f"check: inherited CK_CI_LOCK_FD does not name {hub / '.pipeline/ci.lock'}; "
                "restart the command as: tools/ck check",
                file=sys.stderr,
            )
            return 1
        batch = True
    print(
        f"check: {'batch' if batch else 'manual'} run; project lock held: "
        f"{'ci.lock, inherited as CK_CI_LOCK_FD' if batch else 'none'}",
        flush=True,
    )
    slot: tuple[int, int] | None = None
    if not batch and level in ("full", "planned"):
        slot = acquire_slot(root / "target/ck-full")
        target = root / "target/ck-full" / str(slot[0])
        print(f"check: build slot {slot[0]} ({target})", flush=True)
    else:
        target = root / "target"
    _state = State(root, hub, level, batch=batch, target=target, slot=slot)
    _own.reset()
    results: list[tuple[str, str]] = []
    code = 1
    # SIGTERM and Ctrl-C end the owned child's group instead of raising while a step owns one.
    previous: dict[int, Handler] = {
        signal.SIGTERM: signal.signal(signal.SIGTERM, terminate),
        signal.SIGINT: signal.signal(signal.SIGINT, interrupt),
    }
    try:
        checks(hub, level, results, steps)
        ok = True
    except StepTimeout as error:
        if error.cleaned is None:
            ended = "the step was interrupted"
        elif error.cleaned:
            ended = "its process group was killed and reaped"
        else:
            ended = "its process group could NOT be fully killed or reaped (see above)"
        print(
            f"check: step {error.step} exceeded the {error.limit:.0f} s watchdog after "
            f"{error.elapsed:.1f} s; {ended}. Exiting {EX_TEMPFAIL} "
            "(an infrastructure failure, not a patch failure)",
            file=sys.stderr,
        )
        ok = False
        code = EX_TEMPFAIL
    except subprocess.CalledProcessError as error:
        print(f"check: {error}", file=sys.stderr)
        ok = False
    except RuntimeError as error:
        print(f"check: {error}", file=sys.stderr)
        ok = False
    except BaseException as error:
        if not _own.causes or _own.causes[0] == "failed":
            if not (isinstance(error, Exception) and failed_doctor(results)):
                raise
            traceback.print_exc()  # a doctor's unforeseen error, such as a library that does not load
        ok = False  # a recorded cause decides below and replaces what was in flight
    finally:
        if slot is not None:
            os.close(slot[1])  # the build slot is released first, once the step's group is reaped
        _state = None
        # The same single decision as run(): a recorded cause decides the exit and replaces whatever
        # is in flight, with the record-only handlers still installed until the process exits.
        if _own.causes:
            first = _own.causes[0]
            if first == "terminated":
                raise SystemExit(128 + signal.SIGTERM)  # replaces what is in flight
            if first == "interrupted":
                raise KeyboardInterrupt  # replaces what is in flight
            if first == "expired":
                ok, code = False, EX_TEMPFAIL  # the watchdog's code replaces what is in flight
        else:
            for number, handler in previous.items():
                signal.signal(number, handler)  # last, and only without a cause
    doctor_step = failed_doctor(results)
    if doctor_step and not _own.causes:
        print(
            f"check: step {doctor_step} failed: this is a fault of the machine and not of a patch; mend it and "
            "run again (where a patch changed a pinned tool version or the doctor itself, that patch is the "
            f"cause). Exiting {EX_TEMPFAIL}",
            file=sys.stderr,
        )
        code = EX_TEMPFAIL
    print(summary(level, results, planned, ok), flush=True)
    return 0 if ok else code


def terminate(signum: int, frame: FrameType | None) -> None:
    if _own.owned or _own.causes:
        record_cause(_own, "terminated")  # the first cause decides the exit status; see run()
        return
    _own.causes.append("terminated")  # nothing to end, but later signals now only append
    raise SystemExit(128 + signum)


def interrupt(signum: int, frame: FrameType | None) -> None:
    """SIGINT (Ctrl-C): like `terminate`; with no child owned it is the usual KeyboardInterrupt."""
    if _own.owned or _own.causes:
        record_cause(_own, "interrupted")  # the first cause decides the exit status; see run()
        return
    _own.causes.append("interrupted")  # nothing to end, but later signals now only append
    raise KeyboardInterrupt


def enroll() -> bool:
    """Lease this checkout as the first action, before any subprocess (plan 10.4: candidates self-enroll).

    Every step's children inherit the descriptor, so a collector sees the checkout as in use for as
    long as any of them lives, including after this process and the batch controller have gone."""
    try:
        lease.acquire(ROOT)
    except lease.LeaseUnavailable as error:
        print(f"check: cannot lease this checkout ({error}); no step was run", file=sys.stderr)
        return False
    print(f"check: candidate lease held on {ROOT}", flush=True)
    return True


def main() -> int:
    if not enroll():
        return 1
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--quick", action="store_true", help="the static floor groups only")
    group.add_argument("--fast", action="store_true", help="every group, without full-spec mode")
    parser.add_argument(
        "--changed",
        action="store_true",
        help="a planned check: the floor groups and the groups the copy's changes affect",
    )
    parser.add_argument(
        "--batch",
        action="store_true",
        help="internal: planned evidence under the batch manager's CI lock",
    )
    parser.add_argument(
        "--group",
        action="append",
        default=[],
        metavar="ID",
        help="run this group too (a planned check; repeatable)",
    )
    parser.add_argument("--plan", action="store_true", help="print the plan and run nothing")
    args = parser.parse_args()
    is_planned = args.changed or bool(args.group)
    if is_planned and (args.quick or args.fast):
        parser.error("--changed and --group select a planned check; --quick and --fast do not mix")
    if args.plan and not is_planned:
        parser.error("--plan needs --changed or --group")
    if args.batch and not is_planned:
        parser.error("--batch requires --changed or --group")
    if args.batch and "CK_CI_LOCK_FD" not in os.environ:
        parser.error("--batch requires the batch manager's CI lock")
    if "CK_CI_LOCK_FD" in os.environ and is_planned and not args.batch:
        parser.error("a planned check under the CI lock must be started by the batch manager")
    level = "planned" if is_planned else "quick" if args.quick else "fast" if args.fast else "full"
    hub = configure(ROOT)
    signal.signal(signal.SIGTERM, terminate)
    steps: Sequence[Step] | None = None
    if is_planned:
        try:
            chosen = planned(ROOT, hub, args.changed, args.group)
        except ValueError as error:
            parser.error(str(error))
        if args.plan:
            return 0
        steps = chosen.steps()
    if level == "quick":
        return execute(ROOT, hub, level)
    with signing(hub):
        return execute(ROOT, hub, level, steps)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, subprocess.CalledProcessError) as error:
        print(f"check: {error}", file=sys.stderr)
        sys.exit(1)
