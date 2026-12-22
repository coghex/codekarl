"""Safely retire only unreferenced leftovers from interrupted docs builds."""

from __future__ import annotations

import contextlib
import fcntl
import json
import os
import re
import secrets
import time
from pathlib import Path

from . import lease, pointer, procscan
from .records import load_docs_journal, load_pointer, read_json


def _protected(hub: Path) -> set[Path]:
    current = pointer.read_pointer(hub)
    protected = {Path(current["repo"]).resolve()}
    for pointer_file in pointer.pointer_paths(hub):
        if pointer_file.exists():
            state = load_pointer(read_json(pointer_file), str(pointer_file))
            protected.add(Path(state["repo"]).resolve())
    journal_dir = hub / ".pipeline/docs/journal"
    for journal_file in journal_dir.glob("*.json") if journal_dir.exists() else ():
        journal = load_docs_journal(read_json(journal_file), str(journal_file))
        for field in ("prev", "next"):
            state = load_pointer(json.loads(journal[field]), f"{journal_file}: {field}")
            protected.add(Path(state["repo"]).resolve())
    return protected


def _open_exclusive(path: Path, checkpoints: Path, parent_fd: int, protected: set[Path]) -> int:
    if path.is_symlink() or not path.is_dir() or path.parent != checkpoints:
        raise RuntimeError(f"{path}: not a real checkpoint directory")
    if path.resolve() in protected:
        raise RuntimeError(f"{path}: named by a pointer or journal")
    try:
        fd = os.open(path.name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent_fd)
    except OSError as error:
        raise RuntimeError(f"{path}: exclusive lease unavailable: {error}") from error
    try:
        opened = os.fstat(fd)
        named = os.stat(path.name, dir_fd=parent_fd, follow_symlinks=False)
        if (opened.st_dev, opened.st_ino) != (named.st_dev, named.st_ino):
            raise RuntimeError(f"{path}: directory changed while opening")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BaseException:
        os.close(fd)
        raise
    return fd


def _move_all(hub: Path, parent_fd: int, descriptors: list[tuple[Path, int]]) -> None:
    trash = hub / ".pipeline/trash"
    trash.mkdir(parents=True, exist_ok=True)
    trash_fd = os.open(trash, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        for path, _fd in descriptors:
            destination = f"{time.time_ns()}-checkpoint-{path.name}-{secrets.token_hex(12)}"
            try:
                lease.rename_exclusive_at(parent_fd, path.name, trash_fd, destination)
            except OSError as error:
                raise RuntimeError(f"{path}: no-replace trash move failed: {error}") from error
            print(f"docs: moved orphan {path} to {trash / destination}")
    finally:
        os.close(trash_fd)


def _recheck_names(parent_fd: int, descriptors: list[tuple[Path, int]]) -> None:
    for path, fd in descriptors:
        try:
            named = os.stat(path.name, dir_fd=parent_fd, follow_symlinks=False)
            opened = os.fstat(fd)
        except OSError as error:
            raise RuntimeError(f"{path}: directory recheck failed: {error}") from error
        if (named.st_dev, named.st_ino) != (opened.st_dev, opened.st_ino):
            raise RuntimeError(f"{path}: directory changed before move")


def recover(hub: Path, identifier: str) -> None:
    """Move this entry's eligible orphans after every candidate passes all checks."""
    if re.fullmatch(r"D(?:RES)?[0-9]+", identifier) is None:
        raise RuntimeError(f"invalid docs entry id: {identifier!r}")
    checkpoints = hub / ".pipeline/checkpoints"
    prefix = f".partial-docs-{identifier}-"
    candidates = [checkpoints / f"docs-{identifier}"]
    candidates.extend(
        path
        for path in checkpoints.iterdir()
        if path.name.startswith(prefix) and re.fullmatch(r"[0-9a-f]+", path.name[len(prefix) :])
    )
    candidates = [path for path in candidates if path.exists() or path.is_symlink()]
    if not candidates:
        return
    try:
        protected = _protected(hub)
    except (OSError, RuntimeError, ValueError, KeyError, TypeError) as error:
        raise RuntimeError(
            f"{candidates[0]}: pointer or journal inspection failed: {error}"
        ) from error
    descriptors: list[tuple[Path, int]] = []
    parent_fd = os.open(checkpoints, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        for path in candidates:
            try:
                descriptors.append((path, _open_exclusive(path, checkpoints, parent_fd, protected)))
            except OSError as error:
                raise RuntimeError(f"{path}: exclusive lease unavailable: {error}") from error
        exclusions = {(os.getpid(), fd) for _, fd in descriptors}
        for path, _fd in descriptors:
            try:
                users = procscan.users_of_except_fds(path, exclusions)
            except (OSError, RuntimeError) as error:
                raise RuntimeError(f"{path}: process inspection failed: {error}") from error
            if users:
                raise RuntimeError(f"{path}: process in use: {users[0][0]} {users[0][1]}")
        _recheck_names(parent_fd, descriptors)
        _move_all(hub, parent_fd, descriptors)
    finally:
        for _path, fd in descriptors:
            with contextlib.suppress(OSError):
                os.close(fd)
        os.close(parent_fd)
