"""One private temp folder for each test run, removed when the run ends (CK-654).

A run points `TMPDIR` at a new `owned.Container`, so whatever its tests leave goes with the folder.
A run removes only the folder it made itself, and only when every process group it started has
certainly ended: a recorded signal decides the exit status but does not prove that. A killed run
leaves its folder, which macOS clears, because a process of that run may still be using it.
"""

import subprocess
import sys
import tempfile
from collections.abc import Mapping, Sequence
from pathlib import Path

from . import lease, owned

PREFIX = "ckt-"


def make() -> owned.Container:
    """A new, empty folder in the current temp folder."""
    return owned.Container(tempfile.gettempdir(), PREFIX)


def finish(folder: owned.Container, *, ended: bool) -> None:
    """Remove the folder if its processes have `ended`, and say so in one line if it stays.

    Nothing is raised for a folder that stays: the run keeps its own result."""
    reason = "its processes could not be ended"
    try:
        if ended:
            reason = "it could not be removed"
            folder.discard()
    except OSError as error:
        reason += f" ({error})"
    finally:
        folder.close()
    try:
        folder.path.lstat()  # `discard` does not report every failure, so look
    except FileNotFoundError:
        return
    except OSError as error:
        reason += f" ({error})"
    print(f"ck: left the temp folder {folder.path}: {reason}", file=sys.stderr, flush=True)


def run(arguments: Sequence[str], *, cwd: Path, env: Mapping[str, str]) -> int:
    """Run a command with its own temp folder and process group; return its status.

    The input is empty: a background process group cannot read the terminal. Ctrl-C raises
    KeyboardInterrupt and SIGTERM raises SystemExit(143), both after the cleanup."""
    with lease.recording():
        folder = make()
        try:
            return lease.run(
                arguments,
                cwd=cwd,
                env={**env, "TMPDIR": str(folder.path)},
                stdin=subprocess.DEVNULL,
            ).returncode
        finally:
            finish(folder, ended=not lease.unended())
