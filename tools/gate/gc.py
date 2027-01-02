"""`ck gc`: a dry run and `--apply` (plan section 10).

GC removes only state whose writers and readers are enrolled in the lease protocol, plus trash:
superseded lease-capable checkpoints, their build output, idle worker-copy build output, and trash
left by an interrupted run. Captures, records, worker source and evidence, pre-protocol checkpoints
and their build output, the legacy `.pipeline/target` cache, and everything outside the closed list
are never removed; the dry run reports them with the rule that keeps them.

Every candidate has two objects: the *lease object* (the checkpoint directory, locked
`LOCK_EX | LOCK_NB`) and the *deletion object* (the directory renamed into trash while that lock
is held). Paths come from directory listings only and are validated again before use.
"""

from __future__ import annotations

import contextlib
import errno
import fcntl
import json
import os
import re
import shutil
import stat
import sys
import time
import tomllib
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from . import lease, locks, meta, owned, pointer, procscan
from .records import AcceptedPointer, RecordError, is_manifest_v2, load_manifest

NS = 10**9
WINDOW_NS = 7 * 24 * 3600 * NS  # checkpoints created in the last 7 days are kept (rule 8)
NEWEST = 3  # and so are the 3 newest of each kind
TERMINAL = ("published", "failed", "rejected", "cancelled")
BATCH_KINDS = ("combined", "split")
SCHEMA = 2
WORKER_IDLE_NS = 3600 * NS
LEGACY_WORKER_IDLE_NS = 6 * 3600 * NS
CARGO_LEASE_MARKER = b"WORKER_CARGO_LEASE = 1"
LAUNCHER_LIMIT = 64 * 1024
CHANGE_PREFIX = re.compile(r"[A-Z2-7]{2}")
CHANGE_FILE = re.compile(r"[A-Z2-7]{51}\.change")
Scope = Literal["all", "workers"]
WORKER_NAME = re.compile(r"[a-z0-9_-]+")

# The closed list of checkpoint names GC recognizes; anything else is never touched.
PATTERNS = (
    ("docs", re.compile(r"docs-D(?P<ns>\d+)")),
    ("combined", re.compile(r"(?P<bid>\d+)-combined")),
    ("split", re.compile(r"(?P<bid>\d+)-split-(?:\d+|final)")),
    ("bootstrap", re.compile(r"bootstrap-(?P<bid>\d+)")),
    ("restore", re.compile(r"restore-(?P<bid>\d+)-.+-(?P<ns>\d+)")),
    ("legacy", re.compile(r"(?P<ns>\d+)-[0-9a-f]{8}")),
)
TRASH_NAME = re.compile(r"\d+-(?:checkpoint|target)-.+")

# The dry run's promise is about gc itself. `tools/ck` verifies the current checkpoint with Pijul
# before any controller runs, and that verification (not gc, which runs no Pijul command) can
# rewrite the checkpoint's `.pijul/pristine/db`; the first line says so rather than over-promise.
DRY_RUN_TITLE = (
    "gc dry run: gc itself deletes and writes nothing and runs no Pijul command "
    "(the tools/ck entry's own verification of the current checkpoint, which runs before gc, "
    "may rewrite that checkpoint's .pijul/pristine/db)"
)

# A seam for tests at the planning and rename boundaries.
HOOK: Callable[[str], None] | None = None


def _point(stage: str) -> None:
    if HOOK is not None:
        HOOK(stage)


def _now() -> int:
    return time.time_ns()


def _same_device(first: Path, second: Path) -> bool:
    return first.stat().st_dev == second.stat().st_dev


@dataclass
class Item:
    """One thing the plan reports: a candidate, or something kept and the rule that keeps it."""

    kind: str  # checkpoint, target, trash, legacy-target, capture, record-files, worker
    path: Path
    size: int
    status: str  # candidate, in-use, protected, report-only, refused, info
    reason: str
    name: str = ""
    lease_path: Path | None = None  # the lease object, for candidates
    finished: bool = False  # a worker candidate whose idle age was skipped


@dataclass
class Plan:
    items: list[Item] = field(default_factory=list)
    recovery: list[str] = field(
        default_factory=list
    )  # each: the condition and its recovery command
    pointer_problem: str | None = None
    current: Path | None = None
    current_id: tuple[int, int] | None = None

    def candidates(self) -> list[Item]:
        return [item for item in self.items if item.status == "candidate"]


def classify(name: str) -> tuple[str, int, str | None] | None:
    """(kind, creation time in ns, batch id) of a checkpoint directory name, or None."""
    for kind, pattern in PATTERNS:
        match = pattern.fullmatch(name)
        if match:
            fields = match.groupdict()
            bid = fields.get("bid")
            created = fields.get("ns") or bid
            if created is None:  # unreachable: every pattern names a time or a batch id
                return None
            return kind, int(created), bid if kind in BATCH_KINDS else None
    return None


def tree_size(path: Path) -> int:
    """Bytes in a tree by `lstat` (symlinks are counted, never followed)."""
    total = 0
    pending = [path]
    while pending:
        current = pending.pop()
        try:
            with os.scandir(current) as entries:
                for entry in entries:
                    info = entry.stat(follow_symlinks=False)
                    total += info.st_size
                    if stat.S_ISDIR(info.st_mode):
                        pending.append(Path(entry.path))
        except OSError:
            continue
    return total


def latest_mtime(path: Path) -> int:
    """Latest lstat mtime in a tree; unlike a size estimate, any unreadable entry fails closed."""
    latest = path.lstat().st_mtime_ns
    pending = [path]
    while pending:
        current = pending.pop()
        with os.scandir(current) as entries:
            for entry in entries:
                info = entry.stat(follow_symlinks=False)
                latest = max(latest, info.st_mtime_ns)
                if stat.S_ISDIR(info.st_mode):
                    pending.append(Path(entry.path))
    return latest


def _cargo_capable(copy: Path) -> bool:
    """Read the copy's own small launcher without following a symlink or opening a pipe."""
    flags = os.O_RDONLY | os.O_NOFOLLOW
    try:
        tools = os.open(copy / "tools", flags | os.O_DIRECTORY)
        try:
            descriptor = os.open("ck", flags | os.O_NONBLOCK, dir_fd=tools)
            with os.fdopen(descriptor, "rb") as launcher:
                return stat.S_ISREG(os.fstat(launcher.fileno()).st_mode) and (
                    CARGO_LEASE_MARKER in launcher.read(LAUNCHER_LIMIT).splitlines()
                )
        finally:
            os.close(tools)
    except OSError:
        return False


def _read_regular(path: Path) -> bytes:
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, "rb") as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise ValueError(f"not a regular file: {path}")
        return stream.read()


def _copy_changes(repo: Path) -> frozenset[str]:
    """Read patch names from real Pijul directories without invoking Pijul."""
    pijul = repo / ".pijul"
    changes = pijul / "changes"
    if not _is_real_directory(pijul) or not _is_real_directory(changes):
        raise ValueError(f"cannot read patch names in {repo}")
    hashes: set[str] = set()
    with os.scandir(changes) as prefixes:
        for prefix in prefixes:
            if not CHANGE_PREFIX.fullmatch(prefix.name):
                continue
            if not prefix.is_dir(follow_symlinks=False):
                raise ValueError(f"not a real patch directory: {prefix.path}")
            with os.scandir(prefix.path) as files:
                for file in files:
                    if CHANGE_FILE.fullmatch(file.name):
                        if not file.is_file(follow_symlinks=False):
                            raise ValueError(f"not a real patch file: {file.path}")
                        hashes.add(prefix.name + file.name.removesuffix(".change"))
    return frozenset(hashes)


@dataclass
class WorkerRecords:
    accepted: set[str]
    dead: set[str] = field(default_factory=set)
    live: set[str] = field(default_factory=set)
    captures: dict[tuple[str, ...], frozenset[str]] = field(default_factory=dict)

    def finished(self, copy: Path, checkpoints: Path) -> bool:
        try:
            patches = _copy_changes(copy)
            config = tomllib.loads(_read_regular(copy / ".pijul/config.toml").decode())
            remote = config.get("default_remote")
            if not isinstance(remote, str) or not remote:
                return False
            origin = (copy / remote).resolve()
            if not _is_real_directory(checkpoints) or checkpoints.resolve() not in origin.parents:
                return False
            try:
                origin.lstat()
            except FileNotFoundError:
                own = self.captures.get(tuple(sorted(patches)), frozenset())
            else:
                own = patches - _copy_changes(origin)
        except (OSError, ValueError, RuntimeError):
            return False
        return bool(own) and (
            patches <= self.accepted
            or (own <= (self.accepted | self.dead) and own.isdisjoint(self.live))
        )


def _worker_records(hub: Path, store: meta.Store, state: AcceptedPointer) -> WorkerRecords | None:
    """Snapshot the gate records once. Uncertain metadata cannot give a zero-wait candidate."""
    records = WorkerRecords(set(state["fingerprint"]["hashes"]))
    accepted = set(state["submissions"])
    shared_hashes: dict[str, str] = {}
    try:
        # A missing event directory is normal. An unreadable or linked directory is uncertain.
        with contextlib.suppress(FileNotFoundError):
            os.close(os.open(store.repo / "events", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW))
        dead = {
            event["submission"]
            for event in store.read_events()
            if event["kind"] in ("withdrawn", "supersession")
        }
        queue = hub / ".pipeline/queue"
        try:
            queue_info = queue.lstat()
        except FileNotFoundError:
            return records
        if not stat.S_ISDIR(queue_info.st_mode):
            return None
        for path in queue.iterdir():
            if path.suffix != ".json":
                continue
            manifest = load_manifest(json.loads(_read_regular(path)), str(path))
            if not is_manifest_v2(manifest):
                continue
            identifier = manifest["id"]
            if identifier != path.stem:
                return None
            patches = frozenset(manifest["hashes"])
            fingerprint = frozenset(manifest["fingerprint"]["hashes"])
            if not patches <= fingerprint:
                return None
            if not patches:
                continue
            if identifier in dead:
                records.dead.update(patches)
            elif identifier not in accepted:
                records.live.update(patches)
            # Conflicting claims for the same fingerprint cannot establish a copy's own patches.
            # Each cumulative fingerprint shares most hash names with every other one.
            key = tuple(sorted(shared_hashes.setdefault(change, change) for change in fingerprint))
            prior = records.captures.setdefault(key, patches)
            if prior != patches:
                records.captures[key] = frozenset()
    except (OSError, ValueError, KeyError, RecordError):
        return None
    return records


def _idle_rule(capable: bool) -> tuple[int, str]:
    return (
        (WORKER_IDLE_NS, "one-hour idle window")
        if capable
        else (LEGACY_WORKER_IDLE_NS, "six-hour idle window")
    )


def _worker_targets(  # noqa: PLR0912,PLR0915  # each keep/refusal path records its reason
    hub: Path, plan: Plan, now: int, records: WorkerRecords | None
) -> None:
    """Add idle worker `target/` directories, keeping every copy on any uncertain scan."""
    workers = hub / ".pipeline/workers"
    if not workers.exists() and not workers.is_symlink():
        return
    if not _is_real_directory(workers):
        plan.items.append(
            Item("worker-target", workers, 0, "refused", "workers/ is not a real directory")
        )
        return
    try:
        copies = sorted(workers.iterdir())
    except OSError as error:
        plan.items.append(
            Item("worker-target", workers, 0, "refused", f"cannot read workers/: {error.strerror}")
        )
        return

    observed: dict[int, list[Path]] | None = None
    scan_error: str | None = None
    for copy in copies:
        if not _is_real_directory(copy):
            if copy.is_symlink():
                plan.items.append(
                    Item("worker-target", copy, 0, "refused", "worker copy is a symlink")
                )
            continue
        if not WORKER_NAME.fullmatch(copy.name):
            continue
        target = copy / "target"
        if not target.exists() and not target.is_symlink():
            continue
        if not _is_real_directory(target):
            plan.items.append(
                Item(
                    "worker-target",
                    target,
                    0,
                    "refused",
                    "target/ is not a real directory",
                    copy.name,
                )
            )
            continue
        size = tree_size(target)
        if observed is None and scan_error is None:
            try:
                observed = procscan.open_paths()
            except (OSError, RuntimeError, ValueError) as error:
                scan_error = str(error)
        if scan_error is not None:
            plan.items.append(
                Item(
                    "worker-target",
                    target,
                    size,
                    "in-use",
                    f"process scan failed; kept: {scan_error}",
                    copy.name,
                )
            )
            continue
        assert observed is not None
        try:
            users = procscan.users_of(copy, observed)
        except (OSError, RuntimeError, ValueError) as error:
            plan.items.append(
                Item(
                    "worker-target",
                    target,
                    size,
                    "in-use",
                    f"process path scan failed; kept: {error}",
                    copy.name,
                )
            )
            continue
        if users:
            pid, path = users[0]
            plan.items.append(
                Item(
                    "worker-target",
                    target,
                    size,
                    "in-use",
                    f"pid {pid} has cwd/open file {path} inside the copy",
                    copy.name,
                )
            )
            continue
        capable = _cargo_capable(copy)
        finished = (
            capable
            and records is not None
            and records.finished(copy, hub / ".pipeline/checkpoints")
        )
        idle_ns, window = _idle_rule(capable)
        if not finished:
            try:
                modified = latest_mtime(target)
            except OSError as error:
                plan.items.append(
                    Item(
                        "worker-target",
                        target,
                        size,
                        "in-use",
                        f"cannot read target mtimes; kept: {error}",
                        copy.name,
                    )
                )
                continue
            if now - modified < idle_ns:
                plan.items.append(
                    Item(
                        "worker-target",
                        target,
                        size,
                        "protected",
                        f"target/ modified within the {window}",
                        copy.name,
                    )
                )
                continue
        why = _lease_state(copy, lease.held())
        if why:
            plan.items.append(Item("worker-target", target, size, "in-use", why, copy.name))
            continue
        plan.items.append(
            Item(
                "worker-target",
                target,
                size,
                "candidate",
                "finished worker-copy build output (cache heuristic), process-free"
                if finished
                else f"worker-copy build output, process-free and past the {window}",
                copy.name,
                lease_path=copy,
                finished=finished,
            )
        )


def _identity(path: Path, *, follow: bool = False) -> tuple[int, int]:
    """(device, inode) of a path; `follow` resolves a symlink, which a listing entry never does."""
    info = path.stat() if follow else path.lstat()
    return info.st_dev, info.st_ino


def _is_real_directory(path: Path) -> bool:
    try:
        return stat.S_ISDIR(os.lstat(path).st_mode)
    except OSError:
        return False


def _parse(path: Path, plan: Plan) -> dict[str, object] | None:
    """A protecting record, or None after naming it as a recovery condition when it cannot be used:
    it cannot be read or parsed, or it is valid JSON that is not an object (a protecting record is
    always one, so a list or null is as unusable as a syntax error)."""
    try:
        value = json.loads(path.read_bytes())
    except (OSError, ValueError) as error:
        plan.recovery.append(
            f"a record that defines the protected set does not parse: {path} ({error}); "
            "repair or restore it, then rerun"
        )
        return None
    if not isinstance(value, dict):
        plan.recovery.append(
            f"a record that defines the protected set has an unexpected shape: {path} "
            f"(a JSON {type(value).__name__}, expected an object); repair or restore it, then rerun"
        )
        return None
    return value


def _batches(hub: Path, plan: Plan) -> tuple[set[str], set[str]]:
    """(non-terminal batch ids, all batch ids), noting recovery conditions as they are found."""
    open_batches: set[str] = set()
    known: set[str] = set()
    root = hub / ".pipeline/batches"
    for directory in sorted(root.iterdir()) if root.is_dir() else []:
        if not _is_real_directory(directory):
            continue
        known.add(directory.name)
        present = {
            name for name in (*TERMINAL, "publishing") if (directory / f"{name}.json").exists()
        }
        for name in sorted(present):
            _parse(directory / f"{name}.json", plan)
        if not present & set(TERMINAL):
            open_batches.add(directory.name)
            if (directory / "frozen.json").exists():
                _parse(directory / "frozen.json", plan)
        if "publishing" in present and "published" not in present:
            plan.recovery.append(
                f"batch {directory.name} has publishing.json but no published.json; "
                f"finish it with `tools/ck batch publish {directory.name}`"
            )
    return open_batches, known


def _bootstrap(hub: Path, plan: Plan) -> None:
    root = hub / ".pipeline/bootstrap"
    for directory in sorted(root.iterdir()) if root.is_dir() else []:
        if not _is_real_directory(directory):
            continue
        done = [name for name in ("published", "restored") if (directory / f"{name}.json").exists()]
        for name in done:
            _parse(directory / f"{name}.json", plan)
        if not done:
            plan.recovery.append(
                f"bootstrap {directory.name} has neither published.json nor restored.json; "
                "rerun the bootstrap publish recovery (plan section 11.7)"
            )


def _journal(hub: Path, plan: Plan) -> None:
    """A journal record is settled when every entry it names is recorded as published."""
    docs = hub / ".pipeline/docs"
    journal_dir = docs / "journal"
    for path in sorted(journal_dir.glob("*.json")) if journal_dir.is_dir() else []:
        journal = _parse(path, plan)
        if journal is None:
            continue
        entries = journal.get("entries", [])
        if not isinstance(entries, list) or not all(isinstance(item, str) for item in entries):
            plan.recovery.append(
                f"a record that defines the protected set has an unexpected shape: {path} "
                "(`entries` must be a list of entry ids); repair or restore it, then rerun"
            )
            continue
        settled = bool(entries)
        broken = False
        for identifier in entries:
            entry_path = docs / f"{identifier}.json"
            entry = _parse(entry_path, plan) if entry_path.exists() else None
            broken = broken or (entry_path.exists() and entry is None)
            settled = settled and entry is not None and entry.get("state") == "published"
        if not settled and not broken:
            plan.recovery.append(
                f"docs journal record {path.name} has entries that are not all published; "
                "finish it with `tools/ck docs flush`"
            )


def _lease_state(path: Path, own: list[tuple[int, Path]]) -> str | None:
    """None if the exclusive lease is free right now, else why not ('in use' or 'in use by this gc').

    The probe takes and drops `LOCK_EX | LOCK_NB` on a descriptor of its own; it writes nothing."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError as error:
        return f"cannot open the lease object ({error.strerror})"
    try:
        identity = os.fstat(descriptor)
        for _held, held_path in own:
            with contextlib.suppress(OSError):
                held = Path(held_path).stat()
                if (held.st_dev, held.st_ino) == (identity.st_dev, identity.st_ino):
                    return "in use by this gc"
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return "in use"
        fcntl.flock(descriptor, fcntl.LOCK_UN)
        return None
    finally:
        os.close(descriptor)


def _snapshot(hub: Path) -> tuple[Plan, AcceptedPointer | None, set[str], set[str]]:
    """Read the pointer and recovery markers while state.lock and meta.lock are held."""
    plan = Plan()
    state = None
    try:
        state = pointer.read_pointer(hub)
        if state.get("schema") != SCHEMA:
            raise RuntimeError(
                f"gc requires a schema-{SCHEMA} pointer, found {state.get('schema')!r}"
            )
        plan.current = Path(state["repo"])
        # Identify the current checkpoint by inode even when the hub was reached through a symlink.
        plan.current_id = _identity(plan.current, follow=True)
    except (RuntimeError, KeyError, ValueError, OSError, AttributeError, TypeError) as error:
        state = None
        plan.pointer_problem = str(error)
        plan.recovery.append(
            f"the pointer cannot be used ({error}); gc plans nothing for removal until it is repaired"
        )
    open_batches, known_batches = _batches(hub, plan)
    _bootstrap(hub, plan)
    _journal(hub, plan)
    return plan, state, open_batches, known_batches


def _checkpoint_targets(  # noqa: PLR0912,PLR0915  # checkpoint and target rules are ordered
    hub: Path, plan: Plan, open_batches: set[str], known_batches: set[str]
) -> None:
    checkpoints = hub / ".pipeline/checkpoints"
    own = lease.held()
    now = _now()
    current_id = plan.current_id
    entries = sorted(checkpoints.iterdir()) if checkpoints.is_dir() else []
    directories = [path for path in entries if path.name != "target"]
    record_files = [
        path for path in directories if not _is_real_directory(path) and not path.is_symlink()
    ]
    by_kind: dict[str, list[int]] = {}
    for path in directories:
        parsed = classify(path.name)
        if parsed and _is_real_directory(path):
            by_kind.setdefault(parsed[0], []).append(parsed[1])
    newest = {kind: set(sorted(values, reverse=True)[:NEWEST]) for kind, values in by_kind.items()}

    for path in directories:
        if not _is_real_directory(path):
            if path.is_symlink() and classify(path.name):
                plan.items.append(
                    Item(
                        "checkpoint",
                        path,
                        0,
                        "refused",
                        "a symlink, not a checkpoint directory",
                        path.name,
                    )
                )
            continue
        parsed = classify(path.name)
        if parsed is None:
            plan.items.append(
                Item(
                    "checkpoint",
                    path,
                    0,
                    "protected",
                    "name outside the checkpoint patterns: never touched (path safety)",
                    path.name,
                )
            )
            continue
        kind, created, bid = parsed
        capable = (path / "tools/gate/lease.py").is_file() and not (
            path / "tools/gate/lease.py"
        ).is_symlink()
        in_batch = bid in open_batches if bid else False
        batch_unknown = kind in BATCH_KINDS and bid not in known_batches

        source_reason = None
        if plan.pointer_problem:
            source_reason = (
                "protected",
                "the pointer is unusable, so nothing can be proved superseded",
            )
        elif _identity(path) == current_id:
            source_reason = ("protected", "rule 1: the current pointer's repository")
        elif in_batch:
            source_reason = ("protected", f"rule 2: checkpoint of non-terminal batch {bid}")
        elif kind == "bootstrap":
            source_reason = (
                "protected",
                "rule 6: the bootstrap checkpoint predates the lease protocol",
            )
        elif not capable:
            source_reason = (
                "report-only",
                "rule 7: published before the lease protocol; source is kept",
            )
        elif batch_unknown:
            source_reason = ("protected", f"no record of batch {bid}: kept")
        elif now - created < WINDOW_NS or created in newest.get(kind, set()):
            source_reason = (
                "protected",
                "rule 8: inside the retention window or among the 3 newest of its kind",
            )
        size = 0
        if source_reason:
            plan.items.append(Item("checkpoint", path, size, *source_reason, name=path.name))
        else:
            why = _lease_state(path, own)
            if why:
                plan.items.append(Item("checkpoint", path, size, "in-use", why, path.name))
            else:
                plan.items.append(
                    Item(
                        "checkpoint",
                        path,
                        size,
                        "candidate",
                        f"superseded {kind} checkpoint, terminal, unleased, outside the window",
                        path.name,
                        lease_path=path,
                    )
                )
                continue  # its target/ goes with it

        target = path / "target"
        if not target.exists() and not target.is_symlink():
            continue
        if not _is_real_directory(target):
            plan.items.append(
                Item(
                    "target",
                    target,
                    0,
                    "refused",
                    "target/ is not a real directory (symlink)",
                    path.name,
                )
            )
            continue
        size = 0
        if plan.pointer_problem:
            plan.items.append(
                Item("target", target, size, "protected", "the pointer is unusable", path.name)
            )
        elif in_batch:
            plan.items.append(
                Item(
                    "target",
                    target,
                    size,
                    "protected",
                    f"rule 2: non-terminal batch {bid}",
                    path.name,
                )
            )
        elif kind == "bootstrap" or not capable:
            plan.items.append(
                Item(
                    "target",
                    target,
                    size,
                    "report-only",
                    "rule 7: built before the lease protocol; no lease can show its writers are gone",
                    path.name,
                )
            )
        elif batch_unknown:
            plan.items.append(
                Item(
                    "target",
                    target,
                    size,
                    "protected",
                    f"no record of batch {bid}: kept",
                    path.name,
                )
            )
        else:
            why = _lease_state(
                path, own
            )  # the lease object is the checkpoint, never target/ itself
            if why:
                reason = why + (
                    " (rule 1: the current checkpoint)" if _identity(path) == current_id else ""
                )
                plan.items.append(Item("target", target, size, "in-use", reason, path.name))
            else:
                plan.items.append(
                    Item(
                        "target",
                        target,
                        size,
                        "candidate",
                        "build output of a lease-capable checkpoint; unleased",
                        path.name,
                        lease_path=path,
                    )
                )

    if record_files:
        plan.items.append(
            Item(
                "record-files",
                checkpoints,
                sum(os.lstat(path).st_size for path in record_files),
                "protected",
                f"records (logs, receipts' JSON, chat inputs): {len(record_files)} files, never removed",
            )
        )


def _other_items(hub: Path, plan: Plan) -> None:
    pipeline_dir = hub / ".pipeline"
    legacy = pipeline_dir / "target"
    if _is_real_directory(legacy):
        plan.items.append(
            Item(
                "legacy-target",
                legacy,
                tree_size(legacy),
                "report-only",
                "rule 7: the legacy build cache predates the lease protocol",
            )
        )
    for root, label in (
        (pipeline_dir / "submissions", "code capture"),
        (pipeline_dir / "docs/captures", "docs capture"),
    ):
        for capture in sorted(root.iterdir()) if root.is_dir() else []:
            if _is_real_directory(capture):
                plan.items.append(
                    Item(
                        "capture",
                        capture,
                        tree_size(capture),
                        "protected",
                        f"rule 3: {label}, never removed",
                    )
                )
    trash = pipeline_dir / "trash"
    for entry in sorted(trash.iterdir()) if _is_real_directory(trash) else []:
        plan.items.append(
            Item(
                "trash",
                entry,
                tree_size(entry) if _is_real_directory(entry) else 0,
                "candidate",
                "left by an interrupted --apply; no reader can reach it",
                entry.name,
                lease_path=None,
            )
        )


def human(size: float) -> str:
    for unit in ("B", "KiB", "MiB"):
        if size < 1024:  # noqa: PLR2004  # one binary kilo
            return f"{size:.0f} {unit}" if unit == "B" else f"{size:.1f} {unit}"
        size /= 1024
    return f"{size:.1f} GiB"


def render(plan: Plan, title: str) -> list[str]:
    lines = [title]
    if plan.pointer_problem:
        lines.append(f"pointer state: {plan.pointer_problem} (this is why nothing is a candidate)")
    order = {"candidate": 0, "in-use": 1, "refused": 2, "report-only": 3, "protected": 4}
    for item in sorted(plan.items, key=lambda i: (order[i.status], str(i.path))):
        lines.append(
            f"{item.status.upper():11} {item.kind:13} {human(item.size):>10}  {item.path}  -- {item.reason}"
        )
    candidates = plan.candidates()
    lines.append(
        f"summary: {len(candidates)} candidate(s), {human(sum(i.size for i in candidates))} reclaimable; "
        f"{sum(1 for i in plan.items if i.status == 'in-use')} in use; "
        f"{sum(1 for i in plan.items if i.status in ('report-only', 'protected'))} kept by rule"
    )
    for condition in plan.recovery:
        lines.append(f"RECOVERY CONDITION: {condition}")
    return lines


def _unsafe(path: Path, hub: Path) -> str | None:
    """Why a path cannot be used, or None: a real directory (no symlink) inside the hub's .pipeline."""
    root = Path(os.path.realpath(hub / ".pipeline"))
    try:
        resolved = Path(os.path.realpath(path))
    except OSError as error:
        return f"cannot resolve the path ({error.strerror})"
    if root not in resolved.parents:
        return "the path resolves outside the hub's .pipeline"
    if not _is_real_directory(path):
        return "not a real directory (a symlink or a file)"
    return None


def _precheck(item: Item, hub: Path, trash: Path, current_id: tuple[int, int] | None) -> str | None:  # noqa: PLR0911  # one explicit refusal per safety condition
    """Why a candidate must not be moved (names, real directories, location, device), or None."""
    checkpoints = hub / ".pipeline/checkpoints"
    lease_path = item.lease_path
    if item.kind == "worker-target":
        workers = hub / ".pipeline/workers"
        if (
            lease_path is None
            or lease_path.parent != workers
            or not WORKER_NAME.fullmatch(lease_path.name)
            or item.path != lease_path / "target"
            or not _is_real_directory(workers)
        ):
            return "the name does not identify a worker copy's target/"
        problem = _unsafe(lease_path, hub) or _unsafe(item.path, hub)
        if problem:
            return problem
        if not _same_device(trash, workers):
            return "trash is on another device, so the rename would not be atomic"
        return None
    if lease_path is None or lease_path.parent != checkpoints or classify(lease_path.name) is None:
        return "the name does not match a checkpoint pattern"
    problem = _unsafe(lease_path, hub) or (
        _unsafe(item.path, hub) if item.kind == "target" else None
    )
    if problem:
        return problem
    if item.kind == "target" and item.path != lease_path / "target":
        return "target/ is not inside its checkpoint"
    if item.kind == "checkpoint" and (current_id is None or _identity(lease_path) == current_id):
        return "this is the current pointer's repository (or the pointer is unknown)"
    if not _same_device(trash, checkpoints):
        return "trash is on another device, so the rename would not be atomic"
    return None


Stamp = tuple[int, int, int, int] | None


def _stamp(path: Path) -> Stamp:
    try:
        info = path.lstat()
    except FileNotFoundError:
        return None
    return info.st_dev, info.st_ino, info.st_mtime_ns, info.st_ctime_ns


def _changed(watched: dict[Path, Stamp]) -> set[Path]:
    changed = set()
    for path, before in watched.items():
        try:
            if _stamp(path) != before:
                changed.add(path)
        except OSError:
            changed.add(path)
    return changed


def _worker_record_paths(hub: Path, store: meta.Store) -> tuple[Path, ...]:
    pipeline_dir = hub / ".pipeline"
    return (
        *pointer.pointer_paths(hub),
        pipeline_dir / "gate.json",
        pipeline_dir / "queue",
        store.repo / "events",
    )


@dataclass
class WorkerSnapshot:
    watched: dict[Path, Stamp]
    records: WorkerRecords | None

    @classmethod
    def read(cls, hub: Path, store: meta.Store) -> WorkerSnapshot:
        """Read queue and events unlocked, after remembering their directory identities."""
        try:
            watched = {path: _stamp(path) for path in _worker_record_paths(hub, store)}
            state = pointer.read_pointer(hub)
        except (OSError, ValueError, RuntimeError):
            return cls({}, None)
        return cls(watched, _worker_records(hub, store, state))

    def confirm(self, state: AcceptedPointer | None) -> WorkerRecords | None:
        """Under the locks, use the optimistic metadata only with its unchanged base."""
        return self.records if state is not None and not _changed(self.watched) else None


class QueueChanged(RuntimeError):
    """A queue update without a recovery change allows one fresh sweep."""


@dataclass
class RenameBoundary:
    """Watch atomic gate records and active publication directories after a clean snapshot."""

    watched: dict[Path, Stamp]
    queue: Path
    events: Path

    @classmethod
    def capture(cls, hub: Path, store: meta.Store, open_batches: set[str]) -> RenameBoundary:
        pipeline_dir = hub / ".pipeline"
        paths = [
            *_worker_record_paths(hub, store),
            pipeline_dir / "batches",
            pipeline_dir / "bootstrap",
            pipeline_dir / "docs",
            pipeline_dir / "docs/journal",
            *(pipeline_dir / "batches" / bid for bid in sorted(open_batches)),
        ]
        return cls(
            {path: _stamp(path) for path in paths}, pipeline_dir / "queue", store.repo / "events"
        )

    def require_unchanged(self) -> None:
        changed = _changed(self.watched)
        if changed:
            paths = ", ".join(str(path) for path in sorted(changed))
            message = f"gc --apply stopped: gate state changed after planning ({paths})"
            if self.queue in changed and changed <= {self.queue, self.events}:
                raise QueueChanged(message)
            raise RuntimeError(message + "; rerun")


@dataclass
class WorkerSweep:
    store: meta.Store
    records: WorkerRecords | None
    boundary: RenameBoundary

    def enter_boundary(self, stack: contextlib.ExitStack) -> bool:
        """Skip rather than wait with a possibly stale process observation."""
        try:
            stack.enter_context(
                locks.acquire(locks.state_path(self.store.hub), "state", blocking=False)
            )
            stack.enter_context(
                locks.acquire(locks.meta_path(self.store.repo), "meta", blocking=False)
            )
        except RuntimeError as error:
            if isinstance(error.__cause__, BlockingIOError):
                return False
            raise
        self.boundary.require_unchanged()
        return True


def _to_trash(  # noqa: PLR0911,PLR0912,PLR0915,PLR0913  # one outcome per refusal, in rule order
    item: Item,
    hub: Path,
    trash: Path,
    current_id: tuple[int, int] | None,
    *,
    moved: set[str] | None = None,
    worker: WorkerSweep | None = None,
) -> str:
    """Rename one candidate into trash while holding the exclusive lease; return its outcome."""
    problem = _precheck(item, hub, trash, current_id)
    if problem:
        return f"refused: {problem}"
    lease_path = item.lease_path
    if lease_path is None:  # unreachable: _precheck refuses an item without a lease object
        return "refused: the item has no lease object"
    checkpoints = hub / ".pipeline/checkpoints"
    workers_fd: int | None = None
    try:
        if item.kind == "worker-target":
            workers_fd = os.open(
                hub / ".pipeline/workers", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
            )
            descriptor = os.open(
                lease_path.name,
                os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW,
                dir_fd=workers_fd,
            )
        else:
            descriptor = os.open(lease_path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError as error:
        if workers_fd is not None:
            os.close(workers_fd)
        return f"refused: cannot open the lease object ({error.strerror})"
    try:
        named = (
            os.stat(lease_path.name, dir_fd=workers_fd, follow_symlinks=False)
            if workers_fd is not None
            else lease_path.lstat()
        )
        opened = os.fstat(descriptor)
        if (named.st_dev, named.st_ino) != (opened.st_dev, opened.st_ino):
            return "refused: the checkpoint was replaced while opening it"
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return "in use"
        with contextlib.ExitStack() as boundary:
            if item.kind == "worker-target":
                assert worker is not None
                target = os.stat("target", dir_fd=descriptor, follow_symlinks=False)
                if not stat.S_ISDIR(target.st_mode):
                    return "refused: target/ is not a real directory"
                launcher = lease_path / "tools/ck"
                launcher_stamp = _stamp(launcher)
                reason = _worker_recheck(item, hub, worker.records)
                if reason:
                    return f"kept: {reason}"
                if not worker.enter_boundary(boundary):
                    return "kept: gate locks busy at rename boundary"
                if _stamp(launcher) != launcher_stamp:
                    return "kept: Cargo lease capability changed before rename"
                assert workers_fd is not None
                if not os.path.samestat(
                    opened, os.stat(lease_path.name, dir_fd=workers_fd, follow_symlinks=False)
                ) or not os.path.samestat(
                    target, os.stat("target", dir_fd=descriptor, follow_symlinks=False)
                ):
                    return "refused: the worker or target was replaced before rename"
            label = "checkpoint" if item.kind == "checkpoint" else "target"
            destination = f"{_now()}-{label}-{lease_path.name}"
            trash_fd = os.open(trash, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            try:
                if item.kind in ("target", "worker-target"):
                    lease.rename_exclusive_at(descriptor, "target", trash_fd, destination)
                else:
                    parent_fd = os.open(checkpoints, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
                    try:
                        lease.rename_exclusive_at(parent_fd, lease_path.name, trash_fd, destination)
                    finally:
                        os.close(parent_fd)
            finally:
                os.close(trash_fd)
            if moved is not None:
                moved.add(destination)
            return f"moved to trash/{destination}"
    except FileNotFoundError:
        return "gone already"
    except OSError as error:
        return f"refused: {error.strerror}"
    finally:
        os.close(descriptor)  # closing the descriptor releases the lease
        if workers_fd is not None:
            os.close(workers_fd)


def _worker_recheck(  # noqa: PLR0911  # distinct refusals preserve the reason for keeping a target
    item: Item, hub: Path, records: WorkerRecords | None
) -> str | None:
    """Recheck current capability, eligibility and finally activity under the worker lease."""
    copy = item.lease_path
    if copy is None or item.path != copy / "target":
        return "worker target identity changed"
    capable = _cargo_capable(copy)
    if item.finished:
        if (
            not capable
            or records is None
            or not records.finished(copy, hub / ".pipeline/checkpoints")
        ):
            return "finished-copy eligibility changed"
    else:
        idle_ns, window = _idle_rule(capable)
        try:
            modified = latest_mtime(item.path)
        except OSError as error:
            return f"cannot read target mtimes; kept: {error}"
        if _now() - modified < idle_ns:
            return f"target/ was modified within the {window}"
    try:
        observed, parents = procscan.open_paths_with_parents()
        users = procscan.users_of(copy, observed, ignore_pid=os.getpid(), parents=parents)
    except (OSError, RuntimeError, ValueError) as error:
        return f"process path scan failed; kept: {error}"
    if users:
        pid, path = users[0]
        return f"pid {pid} has cwd/open file {path} inside the copy"
    return None


def delete_trash(trash: Path, *, only: set[str] | None = None) -> list[str]:
    """Remove every trash entry, fd-relative; an entry still being written is retried, not failed."""
    results: list[str] = []
    if not trash.is_dir():
        return results
    if not shutil.rmtree.avoids_symlink_attacks:
        return ["refused: this platform's rmtree cannot avoid symlink attacks; trash is kept"]
    try:
        directory = os.open(trash, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError as error:
        return [f"refused: cannot open trash ({error.strerror})"]
    try:
        names = os.listdir(directory) if only is None else only  # noqa: PTH208  # open descriptor
        for name in sorted(names):
            try:
                info = os.stat(name, dir_fd=directory, follow_symlinks=False)
            except FileNotFoundError:
                continue  # another cleanup finished it
            if not stat.S_ISDIR(info.st_mode) or not TRASH_NAME.fullmatch(name):
                results.append(f"refused: trash/{name} is not a trash directory; kept")
                continue
            try:
                owned.remove_tree(directory, name, missing_ok=True)
                results.append(f"removed trash/{name}")
            except OSError as error:
                if error.errno in (errno.ENOTEMPTY, errno.EBUSY, errno.EEXIST):
                    results.append(f"retry later: trash/{name} is still being written")
                else:
                    results.append(f"retry later: trash/{name}: {error.strerror}")
    finally:
        os.close(directory)
    return results


def command(hub: Path, *, apply: bool) -> int:
    """`ck gc` (a dry run: gc deletes and writes nothing) or `ck gc --apply`."""
    hub = hub.resolve()
    store = meta.Store(hub)
    if not apply:
        return _dry_run(hub, store)
    return _apply(hub, store)


def automatic(hub: Path, tools: Path, *, scope: Scope = "all") -> int:
    """Run best-effort post-publication GC once at a time, logging every outcome in maintenance/."""
    hub = hub.resolve()
    maintenance = hub / ".pipeline/maintenance"
    maintenance.mkdir(mode=0o700, parents=True, exist_ok=True)
    if maintenance.is_symlink() or not _is_real_directory(maintenance):
        raise RuntimeError(
            f"automatic gc refused: maintenance is not a real directory: {maintenance}"
        )
    lock_path = maintenance / "gc.lock"
    descriptor = os.open(lock_path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    try:
        if not stat.S_ISREG(os.fstat(descriptor).st_mode):
            raise RuntimeError(f"automatic gc refused: lock is not a regular file: {lock_path}")
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return 0
        try:
            lease.enroll_controller(tools)
            return _apply(hub, meta.Store(hub), scope=scope)
        except Exception as error:  # best-effort child: preserve publication, retain diagnostics
            print(f"automatic gc failed: {type(error).__name__}: {error}", file=sys.stderr)
            return 1
    finally:
        os.close(descriptor)


def _measure(hub: Path, plan: Plan, records: WorkerRecords | None, scope: Scope) -> None:
    if scope == "all":
        for item in plan.items:
            if (
                item.kind in ("checkpoint", "target")
                and item.status != "refused"
                and _is_real_directory(item.path)
            ):
                item.size = tree_size(item.path)
        _other_items(hub, plan)
    _worker_targets(hub, plan, _now(), records)


def _dry_run(hub: Path, store: meta.Store) -> int:
    worker_snapshot = WorkerSnapshot.read(hub, store)
    with locks.state(hub, quiet=True), locks.meta(store.repo, quiet=True):
        _point("locked")
        plan, state, open_batches, known_batches = _snapshot(hub)
        _checkpoint_targets(hub, plan, open_batches, known_batches)
        records = worker_snapshot.confirm(state)
        _point("planned")
    _measure(hub, plan, records, "all")
    for line in render(plan, DRY_RUN_TITLE):
        print(line)
    return 0


def _ensure_trash(trash: Path) -> None:
    trash.mkdir(mode=0o700, exist_ok=True)
    if not _is_real_directory(trash):
        raise RuntimeError("trash is not a real directory")


def _remove_authorized(trash: Path, names: set[str]) -> None:
    for line in delete_trash(trash, only=names):
        print(line)


def _move_checkpoints(hub: Path, trash: Path, sweep: WorkerSweep, moved: set[str]) -> None:
    outcomes: list[tuple[Item, str]] = []
    with locks.state(hub), locks.meta(sweep.store.repo):
        plan, _, open_batches, known_batches = _snapshot(hub)
        if plan.recovery:
            raise RuntimeError("gc --apply stopped; resolve first: " + "; ".join(plan.recovery))
        sweep.boundary.require_unchanged()
        _checkpoint_targets(hub, plan, open_batches, known_batches)
        _point("planned")
        for item in plan.candidates():
            _ensure_trash(trash)
            outcome = _to_trash(item, hub, trash, plan.current_id, moved=moved)
            outcomes.append((item, outcome))
    for item, outcome in outcomes:
        print(f"{item.kind} {item.path}: {outcome}")


def _apply(hub: Path, store: meta.Store, *, scope: Scope = "all") -> int:
    try:
        return _apply_once(hub, store, scope)
    except QueueChanged as error:
        print(f"{error}; taking one fresh snapshot")
    return _apply_once(hub, store, scope)


def _apply_once(hub: Path, store: meta.Store, scope: Scope) -> int:
    trash = hub / ".pipeline/trash"
    if not shutil.rmtree.avoids_symlink_attacks:
        raise RuntimeError(
            "gc --apply refused: this platform's rmtree cannot avoid symlink attacks; "
            "nothing was renamed or removed"
        )
    worker_snapshot = WorkerSnapshot.read(hub, store)
    records = None
    sweep = None
    authorized: set[str] = set()
    with locks.state(hub), locks.meta(store.repo):
        _point("locked")
        plan, state, open_batches, known_batches = _snapshot(hub)
        if not plan.recovery:
            assert state is not None
            records = worker_snapshot.confirm(state)
            if _is_real_directory(trash):
                authorized = {path.name for path in trash.iterdir()}
            sweep = WorkerSweep(store, records, RenameBoundary.capture(hub, store, open_batches))
        if scope == "all":
            _checkpoint_targets(hub, plan, open_batches, known_batches)
    if sweep is not None:
        _remove_authorized(trash, authorized)
    _measure(hub, plan, records, scope)
    for line in render(plan, "gc --apply: plan measured outside the gate locks"):
        print(line)
    if sweep is None:
        # A refusal still reports the plan, but removes nothing, trash included.
        raise RuntimeError("gc --apply refused; resolve first: " + "; ".join(plan.recovery))
    moved: set[str] = set()
    try:
        if scope == "all":
            _move_checkpoints(hub, trash, sweep, moved)
        for item in plan.candidates():
            if item.kind != "worker-target":
                continue
            _point("worker-planned")
            _ensure_trash(trash)
            outcome = _to_trash(item, hub, trash, plan.current_id, moved=moved, worker=sweep)
            print(f"{item.kind} {item.path}: {outcome}")
    finally:
        _point("renamed")
        _remove_authorized(trash, moved)
    return 0
