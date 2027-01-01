"""Local Pijul batch acceptance. No server, mutable main branch, or polling loop."""

from __future__ import annotations

import argparse
import contextlib
import ctypes
import ctypes.util
import fcntl
import functools
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import time
import uuid
from collections.abc import Callable, Iterator, Mapping, Sequence
from pathlib import Path

from environment import lock
from gate import lease, owned
from gate.records import (
    AcceptedPointer,
    DocsRestoreReceipt,
    FileEntry,
    Fingerprint,
    LegacyCIReceipt,
    Manifest,
    ManifestLegacy,
    PointerRecord,
    PointerSchema1,
    is_accepted_pointer,
    load_manifest,
    load_pijul_pull,
    load_pijul_status,
    load_pointer,
    read_json,
)


def identifier() -> str:
    return f"{time.time_ns()}-{uuid.uuid4().hex[:8]}"


def read(path: Path) -> object:
    """The JSON in a file, untyped: a caller that needs a record uses a `gate.records` loader."""
    return json.loads(path.read_text())


def atomic(path: Path, value: Mapping[str, object]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}-{uuid.uuid4().hex}")
    with temporary.open("x") as stream:
        json.dump(value, stream, indent=2, sort_keys=True)
        stream.write("\n")
        stream.flush()
        os.fsync(stream.fileno())
    temporary.replace(path)
    directory = os.open(path.parent, os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def pijul(repo: Path, *arguments: str | Path) -> str:
    result = lease.run(
        ["pijul", *map(str, arguments)], check=False, cwd=repo, text=True, capture_output=True
    )
    if result.returncode:
        raise RuntimeError(f"pijul {' '.join(map(str, arguments))}: {result.stderr.strip()}")
    return result.stdout


def hashes(repo: Path) -> set[str]:
    return set(pijul(repo, "log", "--hash-only").splitlines())


def clean(repo: Path) -> None:
    status = load_pijul_status(
        json.loads(pijul(repo, "status", "--output-format", "json")), f"{repo}: pijul status"
    )
    if status["changes"] or status["untracked"]:
        raise RuntimeError(f"Record or remove pending changes in {repo}: {status}")


CHUNK = 1 << 20  # 1 MiB: hashing never holds a whole file in memory


def stream_digest(path: Path) -> str:
    """sha256 of the file's bytes, read in bounded chunks (the same digest as hashing read_bytes)."""
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(CHUNK):
            digest.update(chunk)
    return digest.hexdigest()


def files(repo: Path) -> dict[str, FileEntry]:
    result: dict[str, FileEntry] = {}
    for name in pijul(repo, "list").splitlines():
        path = repo / name
        if path.is_symlink():
            raise RuntimeError(f"Symlinks are not supported in accepted source yet: {name}")
        if path.is_dir():
            continue
        result[name] = {
            "sha256": stream_digest(path),
            "executable": bool(path.stat().st_mode & 0o111),
        }
    return result


def fingerprint(repo: Path) -> Fingerprint:
    return {"hashes": sorted(hashes(repo)), "files": files(repo)}


CLONE_NOFOLLOW = 0x1  # macOS clonefile(2): never follow a link


class _NoFastCopy(Exception):  # a reason for the ordinary clone, not a failure
    """This source cannot be copied file by file; Pijul's own clone may still work."""


@functools.cache
def _libc() -> ctypes.CDLL:
    return ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)


def _clonefile(source: Path, destination: Path) -> None:
    """Make `destination` a copy-on-write copy of a regular file, or raise: never copy its bytes."""
    if not stat.S_ISREG(source.lstat().st_mode):
        raise _NoFastCopy(f"{source} is not a regular file")
    if _libc().clonefile(os.fsencode(source), os.fsencode(destination), CLONE_NOFOLLOW) != 0:
        number = ctypes.get_errno()
        raise OSError(number, os.strerror(number), str(source))


DATABASE_WAIT = 300.0  # waiting minutes for a busy database beats a 20-minute ordinary clone


@contextlib.contextmanager
def _no_writer(pristine: Path) -> Iterator[None]:
    """Keep every Pijul write out of a repository's database, as a reader of Pijul's own does."""
    descriptors: list[int] = []
    deadline = time.monotonic() + DATABASE_WAIT
    announced = False
    try:
        for name in ("db.lock0", "db.lock1"):
            flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK  # opening a pipe would wait
            descriptors.append(os.open(pristine / name, flags))
            if not stat.S_ISREG(os.fstat(descriptors[-1]).st_mode):
                raise _NoFastCopy(f"{pristine / name} is not a regular file")
            while True:
                try:
                    fcntl.flock(descriptors[-1], fcntl.LOCK_SH | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    if not announced:
                        print(
                            f"ck: waiting up to {DATABASE_WAIT:g} s for a Pijul database lock on "
                            f"{pristine.parent.parent}",
                            file=sys.stderr,
                            flush=True,
                        )
                        announced = True
                    if time.monotonic() >= deadline:
                        raise _NoFastCopy(
                            f"its database stayed locked for {DATABASE_WAIT:g} s"
                        ) from None
                    time.sleep(lease.POLL)
        yield
    finally:
        for descriptor in descriptors:
            os.close(descriptor)


def _copy_database(source: Path, copy: Path) -> None:
    def identity() -> tuple[int, int, int]:
        info = (source / "db").lstat()
        return info.st_dev, info.st_ino, info.st_size

    with _no_writer(source):
        before = identity()
        _clonefile(source / "db", copy / "db")
        after = identity()
    if before != after:
        raise RuntimeError(f"{source / 'db'} changed while it was copied; rerun the command")


def _copy_store(source: Path, copy: Path, recorded: set[str]) -> None:
    """Copy what `.pijul` holds of the recorded changes. Its settings and approvals stay behind."""
    identities = source / "identities"
    needed = [source, source / "pristine", source / "changes"]
    if identities.exists() or identities.is_symlink():
        needed.append(identities)
    for directory in needed:
        if not stat.S_ISDIR(directory.lstat().st_mode):
            raise _NoFastCopy(f"{directory} is not a directory")
    for part in ("pristine", "changes", "identities"):
        (copy / part).mkdir(parents=True)
    _copy_database(source / "pristine", copy / "pristine")
    for prefix in sorted({change[:2] for change in recorded}):
        if not stat.S_ISDIR((source / "changes" / prefix).lstat().st_mode):
            raise _NoFastCopy(f"{source / 'changes' / prefix} is not a directory")
        (copy / "changes" / prefix).mkdir()
    for change in sorted(recorded):
        name = Path("changes", change[:2], f"{change[2:]}.change")
        _clonefile(source / name, copy / name)
    for identity in sorted(identities.iterdir()) if identities in needed else []:
        _clonefile(identity, copy / "identities" / identity.name)


def _toml_string(text: str) -> str:
    return json.dumps(text, ensure_ascii=False).replace("\x7f", "\\u007f")


def _fast_copy(source: Path, copy: Path, recorded: set[str]) -> None:
    """Build in `copy` what a local `pijul clone` of `source` gives, out of copies of its files.

    Pijul tells the repositories that it pulls from apart by the identity of their channel, so the
    copy forks `main` for one of its own. `pijul reset` then writes the recorded files."""
    if pijul(source, "channel").splitlines() != ["* main"]:
        raise _NoFastCopy("it has another channel than main")
    try:
        _copy_store(source / ".pijul", copy / ".pijul", recorded)
        (copy / ".pijul/config.toml").write_text(
            f"default_remote = {_toml_string(str(source.resolve()))}\n"
        )
    except OSError as error:
        raise _NoFastCopy(str(error)) from error
    try:
        pijul(copy, "fork", "ck-copy", "--channel", "main")
        pijul(copy, "channel", "rename", "main", "ck-source")
        pijul(copy, "channel", "rename", "ck-copy", "main")
        pijul(copy, "channel", "delete", "ck-source")
        pijul(copy, "reset")
    except RuntimeError as error:
        raise _NoFastCopy(str(error)) from error


def _names(path: Path, descriptor: int) -> bool:
    """Whether the path still names the directory that is open."""
    try:
        return os.path.samestat(path.stat(), os.fstat(descriptor))
    except OSError:
        return False


def _recorded(repo: Path) -> set[str]:
    return set(pijul(repo, "log", "--channel", "main", "--hash-only").splitlines())


def clone(source: Path, destination: Path, hub: Path) -> None:
    """Make `destination` a new repository with what is recorded in `source`, and nothing else of it.

    It is built and checked in a private container and gets its name last, so the name never shows
    an unfinished copy. Where files cannot be cloned, Pijul's own clone does the work (CK-841)."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    with lease.share(source) as descriptor:
        before = _recorded(source)
        container = owned.Container(destination.parent, f".{destination.name}-copy-")
        try:
            copy = container.path / "fast"
            try:
                _fast_copy(source, copy, before)
            except _NoFastCopy as reason:
                print(f"ck: ordinary Pijul clone of {source}: {reason}", file=sys.stderr)
                copy = container.path / "clone"
                pijul(source, "clone", source, copy)
            with (copy / ".ck-hub").open("x") as marker:
                marker.write(f"{hub}\n")
            if pijul(copy, "channel").splitlines() != ["* main"]:
                raise RuntimeError(f"the copy of {source} is not on its one channel main")
            clean(copy)
            if _recorded(copy) != before:
                raise RuntimeError(f"the copy of {source} has not the changes recorded there")
            # Last of all, so that nothing runs between this look at the source and the name.
            if _recorded(source) != before or not _names(source, descriptor):
                raise RuntimeError(f"{source} changed while it was copied; rerun the command")
            try:
                container.promote(copy.name, destination.name)
            except FileExistsError as error:
                raise RuntimeError(f"{destination} exists already") from error
        finally:
            try:
                container.discard()
            finally:
                container.close()


def pull(repo: Path, source: Path, changes: Sequence[str]) -> list[object]:
    if not changes:
        return []
    result = pijul(repo, "pull", "--json", "--no-notify", "--complete", source, "--", *changes)
    return load_pijul_pull(json.loads(result), f"{repo}: pijul pull")["conflicts"]


def doc_path(name: str) -> bool:
    path = Path(name)
    return path.name not in {"AGENTS.md", "CLAUDE.md", "SKILL.md"} and (
        name == "README.md"
        or (len(path.parts) > 1 and path.parts[0] == "docs" and path.suffix == ".md")
    )


class Pipeline:
    def __init__(self, hub: Path, validator: Callable[[Path, Path], bool] | None = None) -> None:
        self.hub = hub.resolve()
        self.directory = self.hub / ".pipeline"
        self.pointer = self.directory / "accepted.json"
        self.validator = validator or self.validate
        self.lock_fd: int | None = None

    def state(self) -> PointerRecord:
        if not self.pointer.exists():
            raise RuntimeError("No accepted checkpoint. Run tools/ck init first.")
        return load_pointer(read_json(self.pointer), str(self.pointer))

    def verified_state(self) -> PointerRecord:
        state = self.state()
        repo = Path(state["repo"])
        clean(repo)
        if fingerprint(repo) != state["fingerprint"]:
            raise RuntimeError(
                "Accepted checkpoint was edited. Restore it from backup; do not sync."
            )
        return state

    def accepted_state(self) -> AcceptedPointer:
        """The verified state when it names an accepted checkpoint (not a bootstrap hold)."""
        state = self.verified_state()
        if not is_accepted_pointer(state):
            raise RuntimeError(
                "accepted.json is a bootstrap hold or tombstone; recover the bootstrap first"
            )
        return state

    def validate(self, repo: Path, log: Path) -> bool:
        if self.lock_fd is None:
            raise RuntimeError("Checks run under the CI lock, which this call does not hold.")
        environment = os.environ.copy()
        environment["CK_CI_LOCK_FD"] = str(self.lock_fd)
        environment["CARGO_TARGET_DIR"] = str(self.directory / "target")
        with log.open("w") as stream:
            result = lease.run(
                [sys.executable, "tools/check.py"],
                check=False,
                cwd=repo,
                env=environment,
                stdout=stream,
                stderr=subprocess.STDOUT,
                pass_fds=(self.lock_fd,),
            )
        return result.returncode == 0

    def publish(
        self,
        candidate: Path,
        before: Fingerprint,
        submissions: Sequence[str],
        receipt: Path,
        previous: AcceptedPointer | None = None,
    ) -> PointerSchema1:
        # The single publication point. No working-copy reset follows this operation.
        state: PointerSchema1 = {
            "repo": str(candidate),
            "fingerprint": before,
            "submissions": sorted(
                set(previous["submissions"] if previous else []) | set(submissions)
            ),
            "receipt": str(receipt),
            "previous": previous.get("receipt") if previous else None,
        }
        atomic(self.pointer, state)
        return state

    def run_checks(
        self,
        candidate: Path,
        submissions: Sequence[str],
        previous: AcceptedPointer | None = None,
        conflicts: Sequence[object] | None = None,
    ) -> PointerSchema1 | None:
        receipt = candidate.parent / f"{candidate.name}.json"
        log = candidate.parent / f"{candidate.name}.log"
        started = time.time()
        before: Fingerprint | None = None
        try:
            if conflicts:
                raise RuntimeError(f"Unresolved Pijul conflicts: {conflicts}")
            clean(candidate)
            before = fingerprint(candidate)
            if previous and not set(previous["fingerprint"]["hashes"]) <= set(before["hashes"]):
                raise RuntimeError(
                    "A patch removes accepted history (amend/squash is unsupported)."
                )
            print(f"Checking {len(submissions)} submission(s): {candidate.name}", flush=True)
            if not self.validator(candidate, log):
                raise RuntimeError(f"Checks failed; see {log}")
            clean(candidate)
            if fingerprint(candidate) != before:
                raise RuntimeError("Validation changed the candidate source or patch set.")
        except RuntimeError as error:
            failed: LegacyCIReceipt = {
                "submissions": list(submissions),
                "repo": str(candidate),
                "started": started,
                "passed": False,
                "error": str(error),
                "finished": time.time(),
            }
            if before is not None:
                failed["fingerprint"] = before
            atomic(receipt, failed)
            print(str(error), flush=True)
            return None
        if before is None:  # unreachable: the checks above assigned it
            raise RuntimeError("the candidate was checked without a fingerprint")
        passed: LegacyCIReceipt = {
            "submissions": list(submissions),
            "repo": str(candidate),
            "started": started,
            "fingerprint": before,
            "passed": True,
            "finished": time.time(),
            "kind": "ci",
        }
        atomic(receipt, passed)
        return self.publish(candidate, before, submissions, receipt, previous)

    def initialize(self, source: Path) -> None:
        with lock(self.directory / "ci.lock") as self.lock_fd:
            if self.pointer.exists():
                raise RuntimeError("Already initialized.")
            clean(source)
            candidate = self.directory / "checkpoints" / identifier()
            clone(source, candidate, self.hub)
            if not self.run_checks(candidate, []):
                raise RuntimeError("Bootstrap has not passed; nothing was accepted.")

    def manifests(self) -> list[Manifest]:
        return [
            load_manifest(read_json(p), str(p))
            for p in sorted((self.directory / "queue").glob("*.json"))
        ]

    def blocked(self) -> set[str]:
        return {p.stem for p in (self.directory / "blocked").glob("*.json")}

    def submit(self, source: Path, spec: str) -> str:
        if not spec.strip():
            raise RuntimeError("Describe the acceptance intent and relevant tests in --spec.")
        clean(source)
        base = self.accepted_state()
        patch_set = hashes(source) - set(base["fingerprint"]["hashes"])
        if not patch_set:
            raise RuntimeError("No new recorded changes to submit.")
        for queued in self.manifests():
            if queued["id"] in self.blocked() and patch_set & set(queued["hashes"]):
                raise RuntimeError(
                    f"Includes quarantined patches from {queued['id']}; retry it first."
                )
        submission = identifier()
        capture = self.directory / "submissions" / submission
        before = fingerprint(source)
        clone(source, capture, self.hub)
        clean(capture)
        if fingerprint(capture) != before or fingerprint(source) != before:
            raise RuntimeError("Source changed during submission; retry after recording.")
        manifest: ManifestLegacy = {
            "id": submission,
            "repo": str(capture),
            "hashes": sorted(patch_set),
            "fingerprint": before,
            "spec": spec,
        }
        atomic(self.directory / "queue" / f"{submission}.json", manifest)
        return submission

    @staticmethod
    def groups(manifests: Sequence[Manifest]) -> list[list[Manifest]]:
        # Each submission includes its entire unaccepted closure. Shared patches
        # mean dependency-coupled work, so these submissions may not be bisected apart.
        groups: list[list[Manifest]] = []
        for manifest in manifests:
            merged = [manifest]
            patches = set(manifest["hashes"])
            remaining: list[list[Manifest]] = []
            for group in groups:
                if patches & {h for item in group for h in item["hashes"]}:
                    merged.extend(group)
                    patches.update(h for item in group for h in item["hashes"])
                else:
                    remaining.append(group)
            groups = [*remaining, merged]
        return groups

    def attempt(self, manifests: Sequence[Manifest]) -> PointerSchema1 | None:
        previous = self.accepted_state()
        candidate = self.directory / "checkpoints" / identifier()
        clone(Path(previous["repo"]), candidate, self.hub)
        conflicts: list[object] = []
        for manifest in manifests:
            source = Path(manifest["repo"])
            clean(source)
            if fingerprint(source) != manifest["fingerprint"]:
                raise RuntimeError(f"Submission capture was edited: {manifest['id']}")
            missing = set(manifest["hashes"]) - hashes(candidate)
            if missing:
                # Each pull reports conflicts for the resulting working copy, including
                # resolutions in this batch. Do not fail on an intermediate conflict.
                conflicts = pull(candidate, source, sorted(missing))
        expected = set(previous["fingerprint"]["hashes"]) | {
            h for manifest in manifests for h in manifest["hashes"]
        }
        if hashes(candidate) != expected:
            raise RuntimeError(
                "Unexpected dependency or removed patch; candidate was not accepted."
            )
        return self.run_checks(candidate, [m["id"] for m in manifests], previous, conflicts)

    def accept(self, split: bool = True) -> list[str]:
        with lock(self.directory / "ci.lock") as self.lock_fd:
            accepted = set(self.accepted_state()["submissions"])
            blocked = self.blocked()
            # Freeze once. Later submissions remain queued for another invocation.
            inventory = self.manifests()
            blocked_hashes = {h for m in inventory if m["id"] in blocked for h in m["hashes"]}
            frozen: list[Manifest] = []
            for manifest in inventory:
                if manifest["id"] in accepted | blocked:
                    continue
                if blocked_hashes & set(manifest["hashes"]):
                    # A dependent submission may have arrived during the failing run,
                    # before its prerequisite acquired the quarantine marker.
                    atomic(self.directory / "blocked" / f"{manifest['id']}.json", manifest)
                else:
                    frozen.append(manifest)
            if not frozen:
                print("No ready submissions.")
                return []
            promoted: list[str] = []

            def process(groups: list[list[Manifest]]) -> None:
                manifests = [m for group in groups for m in group]
                result = self.attempt(manifests)
                if result:
                    promoted.extend(m["id"] for m in manifests)
                elif split and len(groups) > 1:
                    middle = len(groups) // 2
                    process(groups[:middle])
                    # Test this half on the checkpoint just accepted above. Two
                    # separately passing halves are never blindly combined.
                    process(groups[middle:])
                else:
                    for manifest in manifests:
                        atomic(self.directory / "blocked" / f"{manifest['id']}.json", manifest)

            process(self.groups(frozen))
            return promoted

    def worker(self, name: str) -> Path:
        if not name or any(c not in "abcdefghijklmnopqrstuvwxyz0123456789-_" for c in name):
            raise RuntimeError("Worker name must contain lowercase letters, digits, '-' or '_'.")
        state = self.accepted_state()
        destination = self.directory / "workers" / name
        clone(Path(state["repo"]), destination, self.hub)
        pijul(destination, "hooks", "approve")
        return destination

    def sync(self, root: Path) -> None:
        clean(root)
        state = self.accepted_state()
        current = hashes(root)
        accepted = set(state["fingerprint"]["hashes"])
        if not current <= accepted:
            raise RuntimeError(
                "This copy has unaccepted patches. Use a fresh worker to avoid conflicts."
            )
        conflicts = pull(root, Path(state["repo"]), sorted(accepted - current))
        if conflicts:
            raise RuntimeError(f"Unexpected sync conflict: {conflicts}")
        if fingerprint(root) != state["fingerprint"]:
            raise RuntimeError("Sync did not reproduce the accepted checkpoint.")

    def docs(self, root: Path, names: Sequence[str], message: str) -> PointerSchema1:  # noqa: PLR0912  # linear workflow kept whole so failure ordering stays visible
        root = root.resolve()
        for name in names:
            path = root / name
            if not doc_path(name) or path.resolve() != path.absolute() or not path.is_file():
                raise RuntimeError(f"Not an ordinary documentation file: {name}")
        with lock(self.directory / "ci.lock"):
            previous = self.accepted_state()
            if not set(previous["fingerprint"]["hashes"]) <= hashes(root):
                raise RuntimeError("Sync before publishing docs to avoid overwriting newer edits.")
            tracked = set(pijul(root, "list").splitlines())
            originals = {name: (root / name).read_bytes() for name in names}
            for name in names:
                accepted_file = previous["fingerprint"]["files"].get(name)
                if accepted_file:
                    recorded = pijul(root, "reset", "--dry-run", name).encode()
                    if hashlib.sha256(recorded).hexdigest() != accepted_file["sha256"]:
                        raise RuntimeError(
                            "Publish docs from a copy without unaccepted docs patches."
                        )
                elif name in tracked:
                    raise RuntimeError(
                        "Leave new docs untracked; tools/ck docs records them for you."
                    )
            candidate = self.directory / "checkpoints" / identifier()
            clone(Path(previous["repo"]), candidate, self.hub)
            for name in names:
                target = candidate / name
                source = root / name
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, target)
            pijul(candidate, "add", "--recursive", *names)
            # Internal clones have no hook approval: ordinary docs run no CI.
            pijul(candidate, "record", "-am", message, "--author", os.environ.get("USER", "local"))
            clean(candidate)
            before = fingerprint(candidate)
            old_code = {
                k: v for k, v in previous["fingerprint"]["files"].items() if not doc_path(k)
            }
            new_code = {k: v for k, v in before["files"].items() if not doc_path(k)}
            if old_code != new_code:
                raise RuntimeError("Docs publication changed executable source.")
            receipt = candidate.parent / f"{candidate.name}.json"
            docs_receipt: DocsRestoreReceipt = {
                "kind": "docs",
                "passed": True,
                "inherits": previous["receipt"],
            }
            atomic(receipt, docs_receipt)
            published = self.publish(candidate, before, [], receipt, previous)
            # Reconcile just the published docs. Pulling over their identical pending
            # edits otherwise makes Pijul preserve both versions as a conflict.
            if any((root / name).read_bytes() != original for name, original in originals.items()):
                raise RuntimeError(
                    f"Docs published at {candidate}, but local edits changed; left untouched."
                )
            for name in names:
                old = Path(previous["repo"]) / name
                if name in previous["fingerprint"]["files"]:
                    shutil.copyfile(old, root / name)
                else:
                    (root / name).unlink()
            conflicts = pull(root, candidate, sorted(set(before["hashes"]) - hashes(root)))
            if conflicts:
                raise RuntimeError(
                    f"Docs published at {candidate}; local sync conflicts: {conflicts}"
                )
            return published


def main(root: Path, hub: Path) -> None:  # noqa: PLR0912,PLR0915  # linear workflow kept whole so failure ordering stays visible
    if (hub / ".pipeline/accepted-v2.json").exists():
        from gate.cli import main as gate_main  # noqa: PLC0415  # import cycle

        gate_main(root, hub)
        return
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("init", "status", "sync", "doctor"):
        commands.add_parser(name)
    worker = commands.add_parser("worker")
    worker.add_argument("name")
    submit = commands.add_parser("submit")
    submit.add_argument(
        "--spec", required=True, help="Acceptance intent, including relevant spec tests"
    )
    accept = commands.add_parser("accept")
    accept.add_argument("--no-split", action="store_true")
    retry = commands.add_parser("retry")
    retry.add_argument("id")
    docs = commands.add_parser("docs")
    docs.add_argument("-m", "--message", default="Update documentation")
    docs.add_argument("paths", nargs="+")
    for name in ("pijul", "cargo", "check"):
        commands.add_parser(name).add_argument("arguments", nargs=argparse.REMAINDER)
    if len(sys.argv) > 1 and sys.argv[1] in {"pijul", "cargo", "check"}:
        args = argparse.Namespace(command=sys.argv[1], arguments=sys.argv[2:])
    else:
        args = parser.parse_args()
    pipeline = Pipeline(hub)
    if args.command == "init":
        pipeline.initialize(root)
    elif args.command == "submit":
        print(pipeline.submit(root, args.spec))
    elif args.command == "accept":
        print(f"Accepted: {pipeline.accept(not args.no_split)}")
    elif args.command == "worker":
        print(pipeline.worker(args.name))
    elif args.command == "sync":
        pipeline.sync(root)
    elif args.command == "docs":
        print(pipeline.docs(root, args.paths, args.message)["repo"])
    elif args.command == "retry":
        with lock(pipeline.directory / "ci.lock"):
            path = pipeline.directory / "blocked" / f"{args.id}.json"
            if path.parent != pipeline.directory / "blocked" or not path.exists():
                raise RuntimeError("Unknown quarantined submission.")
            path.unlink()
    elif args.command == "status":
        state = pipeline.verified_state()
        print(f"Accepted checkpoint: {state['repo']}\nReceipt: {state['receipt']}")
        for manifest in pipeline.manifests():
            status = "accepted" if manifest["id"] in state["submissions"] else "queued"
            if manifest["id"] in pipeline.blocked():
                status = "quarantined"
            print(f"{status}: {manifest['id']} — {manifest['spec']}")
    elif args.command == "doctor":
        from check import doctor  # noqa: PLC0415  # command-local import

        doctor()
    else:
        command = [args.command, *args.arguments]
        if args.command == "check":
            command = [sys.executable, "tools/check.py", *args.arguments]
        result = lease.run(command, check=False, cwd=root, group=False)  # interactive passthrough
        if result.returncode:
            raise RuntimeError(f"{args.command} exited {result.returncode}")
